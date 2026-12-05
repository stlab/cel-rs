//! Captures editable sheet state independently of propagation.
//!
//! Use [`Sheet::checkpoint`] before temporary edits and [`Sheet::restore`] to undo
//! them without executing graph callbacks. The graph must remain unchanged.
//! See [`SheetCheckpoint`] for a reusable checkpoint example.

use std::{any::Any, collections::HashMap, rc::Rc};

use super::{PreparedPlan, Sheet};
use crate::{CellId, FilterViolation, RequirementId};

/// A reusable editable-state checkpoint for one unchanged sheet.
///
/// Captures pending and derived values, edit priorities, changed observations,
/// selected methods and diagnostics. Cloning copies cell values using their
/// registered `Clone` implementations; immutable plans and diagnostics are shared.
/// Checkpoints do not capture external callback state.
///
/// - Complexity: Creation and cloning take O(C + M) metadata work and storage,
///   plus every captured source and derived value's nested clone cost and storage.
///   C counts cells; M counts changed entries and diagnostic entries, including
///   requirement IDs. Destruction includes captured value destruction and, for
///   final shared owners, retained planning and diagnostic artifact destruction.
///
/// # Examples
///
/// ```
/// use adam_rs::{Sheet, SheetCheckpoint};
///
/// let mut sheet = Sheet::new();
/// let cell = sheet.add_cell(vec![1_i32]);
/// let saved: SheetCheckpoint = sheet.checkpoint();
/// sheet.write(cell, vec![2_i32])?;
/// sheet.restore(&saved);
/// assert_eq!(sheet.read::<Vec<i32>>(cell)?, &[1]);
/// sheet.write(cell, vec![3_i32])?;
/// sheet.restore(&saved.clone());
/// assert_eq!(sheet.read::<Vec<i32>>(cell)?, &[1]);
/// # Ok::<(), adam_rs::Error>(())
/// ```
#[derive(Clone)]
pub struct SheetCheckpoint {
    identity: Rc<()>,
    structure_revision: u64,
    cells: Vec<(CellId, CellCheckpoint)>,
    next_strength: u64,
    changed_cells: Vec<CellId>,
    last_plan: Option<Rc<PreparedPlan>>,
    remembered_strength_count: usize,
    last_requirement_violations: HashMap<CellId, Vec<RequirementId>>,
    last_filter_violations: HashMap<CellId, Rc<FilterViolation>>,
}

/// Owns the mutable value and priority state of one registered cell.
struct CellCheckpoint {
    source: Box<dyn Any>,
    derived: Option<Box<dyn Any>>,
    strength: u64,
    remembered_strength: Option<u64>,
    changed: bool,
    clone_fn: fn(&dyn Any) -> Box<dyn Any>,
}

impl Clone for CellCheckpoint {
    /// Copies stored values and priorities with their registered clone adapter.
    ///
    /// - Complexity: The source and derived values' nested clone costs and storage.
    fn clone(&self) -> Self {
        Self {
            source: (self.clone_fn)(self.source.as_ref()),
            derived: self.derived.as_deref().map(self.clone_fn),
            strength: self.strength,
            remembered_strength: self.remembered_strength,
            changed: self.changed,
            clone_fn: self.clone_fn,
        }
    }
}

impl Sheet {
    /// Captures the current editable state without propagating or invoking graph callbacks.
    ///
    /// Includes pending edits; no successful propagation is required. Value cloning
    /// follows [`Sheet`]'s independent-clone law. Clone panics are not intercepted.
    ///
    /// - Complexity: O(C + M) metadata work and storage, plus the nested clone costs
    ///   and storage of all source and derived values; C and M are defined by
    ///   [`SheetCheckpoint`].
    ///
    /// # Examples
    /// See [`SheetCheckpoint`].
    pub fn checkpoint(&self) -> SheetCheckpoint {
        SheetCheckpoint {
            identity: Rc::clone(&self.identity),
            structure_revision: self.structure_revision,
            cells: self
                .cells
                .iter()
                .map(|(id, cell)| {
                    (
                        id,
                        CellCheckpoint {
                            source: (cell.clone_fn)(cell.source.as_ref()),
                            derived: cell.derived.as_deref().map(cell.clone_fn),
                            strength: cell.strength,
                            remembered_strength: cell.remembered_strength,
                            changed: cell.changed,
                            clone_fn: cell.clone_fn,
                        },
                    )
                })
                .collect(),
            next_strength: self.next_strength,
            changed_cells: self.changed_cells.clone(),
            last_plan: self.last_plan.clone(),
            remembered_strength_count: self.remembered_strength_count,
            last_requirement_violations: self.last_requirement_violations.clone(),
            last_filter_violations: self.last_filter_violations.clone(),
        }
    }

    /// Restores editable state without propagating or invoking graph callbacks.
    ///
    /// Restores observations and subsequent edit behavior, including priorities,
    /// pending inputs, selected methods, and diagnostics. The checkpoint remains
    /// reusable. Only performance caches are discarded. Sheet identity and structure
    /// revision never move backwards. Clone panics are not intercepted.
    /// Adding cells, relationships, conditionals, filters, or requirements changes
    /// the structure, including registration through templates or `add_out`.
    ///
    /// - Precondition: `checkpoint` belongs to this sheet, whose structure has not
    ///   changed since capture. The sheet has not returned a mutating-operation error.
    /// - Complexity: O(C + M) metadata copying and the saved values' nested clone
    ///   costs and storage, plus destruction of replaced values and metadata and
    ///   any final-owner planning/diagnostic artifacts. C and M are defined by
    ///   [`SheetCheckpoint`].
    ///
    /// # Examples
    /// See [`SheetCheckpoint`].
    pub fn restore(&mut self, checkpoint: &SheetCheckpoint) {
        debug_assert!(Rc::ptr_eq(&self.identity, &checkpoint.identity));
        debug_assert_eq!(self.structure_revision, checkpoint.structure_revision);
        // Restore only mutable cell state; adjacency and attached policies stay intact.
        for (id, saved) in &checkpoint.cells {
            let cell = &mut self.cells[*id];
            cell.source = (saved.clone_fn)(saved.source.as_ref());
            cell.derived = saved.derived.as_deref().map(saved.clone_fn);
            cell.strength = saved.strength;
            cell.remembered_strength = saved.remembered_strength;
            cell.changed = saved.changed;
        }
        self.next_strength = checkpoint.next_strength;
        self.changed_cells.clone_from(&checkpoint.changed_cells);
        self.last_plan.clone_from(&checkpoint.last_plan);
        self.remembered_strength_count = checkpoint.remembered_strength_count;
        self.last_requirement_violations
            .clone_from(&checkpoint.last_requirement_violations);
        self.last_filter_violations
            .clone_from(&checkpoint.last_filter_violations);
        // [knowledge] This is cache eviction, not a structural mutation: do not
        // advance the revision or discard the restored display plan.
        self.pre_plan_caches.clear();
        self.main_plan_cache = None;
        self.seed_signatures = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Filter, MatchExpr, Method, Requirement};

    /// Advances generations for every structural entry point, but not value edits or restore.
    #[test]
    fn structure_revision_tracks_all_mutation_seams() {
        let mut sheet = Sheet::new();
        let mut revision = sheet.structure_revision;
        let a = sheet.add_cell(1_i32);
        assert!(sheet.structure_revision > revision);
        revision = sheet.structure_revision;
        let input = sheet.add_source(2_i32);
        assert!(sheet.structure_revision > revision);
        revision = sheet.structure_revision;
        let relationship = sheet
            .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
            .unwrap();
        assert!(sheet.structure_revision > revision);
        revision = sheet.structure_revision;
        sheet
            .add_conditional(
                MatchExpr::cell(input),
                vec![(vec![2_i32], vec![relationship])],
                vec![],
            )
            .unwrap();
        assert!(sheet.structure_revision > revision);
        revision = sheet.structure_revision;
        sheet
            .add_filter(a, Filter::from_fn_0(|v: &i32| Ok(*v)))
            .unwrap();
        assert!(sheet.structure_revision > revision);
        revision = sheet.structure_revision;
        sheet
            .add_requirement(a, Requirement::from_fn_1(a, |_: &i32| Ok(true)))
            .unwrap();
        assert!(sheet.structure_revision > revision);
        let output = sheet.add_cell(0_i32);
        revision = sheet.structure_revision;
        sheet
            .add_out(Method::from_fn_1_1(a, output, |v: &i32| Ok(*v)), vec![])
            .unwrap();
        assert!(sheet.structure_revision > revision);
        revision = sheet.structure_revision;
        let saved = sheet.checkpoint();
        sheet.write(input, 3_i32).unwrap();
        sheet.propagate().unwrap();
        sheet.clear_changed();
        sheet.restore(&saved);
        assert_eq!(sheet.structure_revision, revision);
        assert!(Rc::ptr_eq(&sheet.identity, &saved.identity));
        assert!(!Rc::ptr_eq(&sheet.identity, &Sheet::new().identity));
    }
}
