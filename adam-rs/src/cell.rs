//! Value cells in the property model bipartite graph.
//!
//! Cells are accessed exclusively through [`crate::sheet::Sheet`].
//! See the [graph example](crate::sheet) for registration, kinds and borrowed values.

use std::any::{Any, TypeId};

use slotmap::new_key_type;

use crate::filter::FilterData;
use crate::relationship::RelationshipId;
use crate::requirement::RequirementId;

new_key_type! {
    /// A stable handle to a cell in a [`crate::sheet::Sheet`].
    ///
    /// # Examples
    /// See the [graph example](crate::sheet).
    pub struct CellId;
}

/// A cell's fixed role in the planner's per-round source/derived assignment.
///
/// # Examples
/// See the [graph example](crate::sheet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    /// May be a source or derived, chosen per round by the planner. Default kind.
    Cell,
    /// Always a source: never claimable as any method's output.
    Source,
    /// Always derived by exactly one fixed writer method; never `write()`-able.
    Out,
}

/// Internal storage for a single value cell.
///
/// Both stored values have `type_id`; derived storage overrides source storage.
/// The owning sheet maintains adjacency and policy identities for this cell.
pub(crate) struct CellData {
    /// The value from the most recent `write()`/`add_cell`. Also written directly by
    /// `Sheet::propagate` for outputs that aren't shadowed (the common case: an ordinary
    /// derived cell behaves exactly as it did before `derived` existed). Left untouched by
    /// `propagate()` only for outputs that *are* shadowed — self-referencing methods and
    /// conditionally forced relationships write those into `derived` instead, which is what
    /// keeps this field holding the original value for exactly those cells.
    pub(crate) source: Box<dyn Any>,
    /// The value most recently produced by a method this round, if this cell was
    /// shadowed (a self-referencing output, or a pure output of a conditionally
    /// registered relationship). Successful staging replaces old overrides at commit;
    /// a precommit failure preserves the previously published values.
    pub(crate) derived: Option<Box<dyn Any>>,
    /// The `TypeId` of the value, fixed at cell creation.
    pub(crate) type_id: TypeId,
    /// Write-recency strength. High-order bit (bit 63) is set for cells that have been
    /// written or created via `add_cell`. Derived cells (outputs of selected methods)
    /// receive strengths with bit 63 clear, assigned during the post-processing pass --
    /// except a cell claimed *self-referencingly*, whose own written value is still the
    /// authority behind the result and so keeps its explicit strength (see
    /// `Sheet::post_process_strengths`).
    pub(crate) strength: u64,
    /// Priority to restore when conditional forcing ends, if this cell was forced.
    pub(crate) remembered_strength: Option<u64>,
    /// Set during `Sheet::propagate`; cleared by `Sheet::clear_changed`.
    pub(crate) changed: bool,
    /// Relationships that include this cell.
    pub(crate) adj: Vec<RelationshipId>,
    /// Type-erased equality: returns `true` iff both arguments hold equal values of the
    /// cell's registered type. Captured at `add_cell` time from the concrete `T: PartialEq`.
    pub(crate) eq_fn: fn(&dyn Any, &dyn Any) -> bool,
    /// Clones a value of the cell's registered type into independent owned storage.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "retained for upcoming sheet checkpoints")
    )]
    pub(crate) clone_fn: fn(&dyn Any) -> Box<dyn Any>,
    /// This cell's filter, if one is attached via `Sheet::add_filter`. At most one per
    /// cell.
    pub(crate) filter: Option<FilterData>,
    /// This cell's fixed role in the planner's per-round source/derived assignment.
    pub(crate) kind: CellKind,
    /// This cell's requirements, in attachment order. Empty for most cells.
    pub(crate) requirements: Vec<RequirementId>,
}

impl CellData {
    /// Returns the effective current value: `derived` if present, else `source`.
    pub(crate) fn effective(&self) -> &dyn Any {
        self.derived.as_deref().unwrap_or(self.source.as_ref())
    }

    /// Returns whether the active or remembered priority reflects an explicit
    /// `write()`/`add_cell` (bit 63 set) rather than a derived strength.
    pub(crate) fn has_explicit_strength(&self) -> bool {
        self.remembered_strength.unwrap_or(self.strength) & (1u64 << 63) != 0
    }
}

/// Clones the contained value into independent type-erased storage.
///
/// - Precondition: `value` contains `T`, whose clone preserves equality and
///   shares no mutable represented state with its source.
/// - Complexity: The concrete value's clone cost and result storage.
pub(crate) fn clone_value<T: Any + Clone>(value: &dyn Any) -> Box<dyn Any> {
    debug_assert!(value.is::<T>());
    Box::new(
        value
            .downcast_ref::<T>()
            .expect("clone_value: type matches registration")
            .clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps nested mutable values independent when cloning through type erasure.
    #[test]
    fn clone_value_is_independent() {
        let original = vec![vec![1_i32]];
        let mut copy = clone_value::<Vec<Vec<i32>>>(&original)
            .downcast::<Vec<Vec<i32>>>()
            .unwrap();
        copy[0].push(2);
        assert_eq!(original, vec![vec![1]]);
        assert_eq!(*copy, vec![vec![1, 2]]);
        let mut original = original;
        original[0].push(3);
        assert_eq!(*copy, vec![vec![1, 2]]);
        assert_eq!(original, vec![vec![1, 3]]);
    }

    /// Registers clone adapters for both ordinary and source cells.
    #[test]
    fn registered_clone_values_are_independent() {
        let mut sheet = crate::Sheet::new();
        let ordinary = sheet.add_cell(vec![vec![1_i32]]);
        let source = sheet.add_source(vec![vec![1_i32]]);
        for id in [ordinary, source] {
            let data = &sheet.cells[id];
            let mut copy = (data.clone_fn)(data.source.as_ref())
                .downcast::<Vec<Vec<i32>>>()
                .unwrap();
            copy[0].push(2);
            assert_eq!(sheet.read::<Vec<Vec<i32>>>(id).unwrap(), &vec![vec![1]]);
            assert_eq!(*copy, vec![vec![1, 2]]);
        }
    }

    #[test]
    /// Checks source/derived precedence and the explicit-strength bit boundary.
    fn cell_data_initial_state() {
        let mut data = CellData {
            source: Box::new(42_i32),
            derived: None,
            type_id: TypeId::of::<i32>(),
            strength: 0,
            remembered_strength: None,
            changed: false,
            adj: vec![],
            eq_fn: |a, b| a.downcast_ref::<i32>() == b.downcast_ref::<i32>(),
            clone_fn: clone_value::<i32>,
            filter: None,
            kind: CellKind::Cell,
            requirements: Vec::new(),
        };
        assert_eq!(data.type_id, TypeId::of::<i32>());
        assert_eq!(data.strength, 0);
        assert!(!data.changed);
        assert!(data.adj.is_empty());
        assert!(data.derived.is_none());
        assert_eq!(*data.source.downcast_ref::<i32>().unwrap(), 42);
        assert_eq!(*data.effective().downcast_ref::<i32>().unwrap(), 42);
        assert_eq!(data.kind, CellKind::Cell);
        assert!(data.requirements.is_empty());
        let x: i32 = 42;
        let y: i32 = 99;
        assert!((data.eq_fn)(&x, &x));
        assert!(!(data.eq_fn)(&x, &y));
        assert_eq!(
            (data.clone_fn)(data.source.as_ref()).downcast_ref::<i32>(),
            Some(&42)
        );
        data.derived = Some(Box::new(99_i32));
        assert_eq!(data.effective().downcast_ref::<i32>(), Some(&99));
        assert_eq!(data.source.downcast_ref::<i32>(), Some(&42));
        assert!(!data.has_explicit_strength());
        data.strength = 1u64 << 63;
        assert!(data.has_explicit_strength());
        data.strength = (1u64 << 63) - 1;
        assert!(!data.has_explicit_strength());
    }

    #[test]
    /// Checks that cell identities satisfy the Copy bound.
    fn cell_id_is_copy() {
        /// Accepts only carriers that implement Copy.
        fn takes_copy<T: Copy>(_: T) {}
        takes_copy(CellId::default());
    }
}
