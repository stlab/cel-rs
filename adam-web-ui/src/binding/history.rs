//! Keeps editable sheet checkpoints for undo and redo on one fixed graph.
//!
//! Create a history from the initial sheet, record each accepted state, and
//! navigate without propagating. Only recording discards a redo suffix.

use adam_rs::{Sheet, SheetCheckpoint};

/// An undo/redo history for one sheet identity and fixed graph structure.
///
/// Every recorded state remains navigable until recording replaces its redo
/// suffix. Equal states remain distinct steps. Navigation runs no graph callbacks.
///
/// - Precondition: All sheet arguments refer to the sheet used at construction,
///   with unchanged structure and no mutating-operation error.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct SheetHistory {
    // The sequence is nonempty and cursor always indexes its current checkpoint.
    checkpoints: Vec<SheetCheckpoint>,
    cursor: usize,
}

// [knowledge] Remove these temporary dead-code allowances when SheetOwner adopts
// checkpoint history in the next ownership task.
#[cfg_attr(not(test), allow(dead_code))]
impl SheetHistory {
    /// Captures the initial sheet state without propagating.
    ///
    /// - Complexity: The time and storage cost of [`Sheet::checkpoint`].
    pub(super) fn new(sheet: &Sheet) -> Self {
        Self {
            checkpoints: vec![sheet.checkpoint()],
            cursor: 0,
        }
    }

    /// Records the supplied current state and discards only the redo suffix.
    ///
    /// Does not propagate, compare states, or clone prior checkpoints.
    ///
    /// - Complexity: The cost of [`Sheet::checkpoint`] and destroying discarded
    ///   checkpoints, plus amortized O(1) sequence bookkeeping (O(H) checkpoint
    ///   moves on reallocation for H retained states). Stores one new checkpoint.
    pub(super) fn record(&mut self, sheet: &Sheet) {
        let checkpoint = sheet.checkpoint();
        self.checkpoints.truncate(self.cursor + 1);
        self.checkpoints.push(checkpoint);
        self.cursor = self.checkpoints.len() - 1;
    }

    /// Restores the preceding state, or returns false without changes at the start.
    ///
    /// - Complexity: The time and auxiliary storage cost of [`Sheet::restore`]
    ///   when a preceding state exists.
    pub(super) fn undo(&mut self, sheet: &mut Sheet) -> bool {
        if !self.can_undo() {
            return false;
        }
        sheet.restore(&self.checkpoints[self.cursor - 1]);
        self.cursor -= 1;
        true
    }

    /// Restores the following state, or returns false without changes at the end.
    ///
    /// - Complexity: The time and auxiliary storage cost of [`Sheet::restore`]
    ///   when a following state exists.
    pub(super) fn redo(&mut self, sheet: &mut Sheet) -> bool {
        if !self.can_redo() {
            return false;
        }
        sheet.restore(&self.checkpoints[self.cursor + 1]);
        self.cursor += 1;
        true
    }

    /// Returns whether a preceding checkpoint exists.
    pub(super) fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// Returns whether a following checkpoint exists.
    pub(super) fn can_redo(&self) -> bool {
        self.cursor + 1 < self.checkpoints.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adam_rs::{Method, Sheet};
    use std::{cell::Cell, rc::Rc};

    /// Keeps the initial checkpoint and leaves an empty sheet unchanged at both ends.
    #[test]
    fn history_initial_state_has_no_navigation() {
        let mut sheet = Sheet::new();
        let mut history = SheetHistory::new(&sheet);
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        assert!(!history.undo(&mut sheet));
        assert!(!history.redo(&mut sheet));
        assert_eq!(sheet.cells().count(), 0);
    }

    /// Preserves every redo step through repeated navigation and boundary attempts.
    #[test]
    fn history_keeps_redo_until_record() {
        let mut sheet = Sheet::new();
        let x = sheet.add_cell(1_i32);
        sheet.propagate().unwrap();
        let mut history = SheetHistory::new(&sheet);
        for value in [2, 3, 4] {
            sheet.write(x, value).unwrap();
            sheet.propagate().unwrap();
            history.record(&sheet);
        }
        assert!(!history.can_redo());
        assert!(!history.redo(&mut sheet));
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 4);
        for value in [3, 2, 1] {
            assert!(history.can_undo());
            assert!(history.undo(&mut sheet));
            assert_eq!(*sheet.read::<i32>(x).unwrap(), value);
            assert!(history.can_redo());
        }
        assert!(!history.can_undo());
        assert!(!history.undo(&mut sheet));
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 1);
        for value in [2, 3, 4] {
            assert!(history.can_redo());
            assert!(history.redo(&mut sheet));
            assert_eq!(*sheet.read::<i32>(x).unwrap(), value);
        }
        assert!(!history.redo(&mut sheet));
    }

    /// Replaces only the redo suffix when a new state is recorded after undo.
    #[test]
    fn history_record_after_undo_preserves_prefix() {
        let mut sheet = Sheet::new();
        let x = sheet.add_cell(1_i32);
        let mut history = SheetHistory::new(&sheet);
        for value in [2, 3, 4] {
            sheet.write(x, value).unwrap();
            sheet.propagate().unwrap();
            history.record(&sheet);
        }
        assert!(history.undo(&mut sheet));
        assert!(history.undo(&mut sheet));
        sheet.write(x, 9_i32).unwrap();
        sheet.propagate().unwrap();
        history.record(&sheet);
        assert!(!history.can_redo());
        assert!(!history.redo(&mut sheet));
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 9);
        for value in [2, 1] {
            assert!(history.undo(&mut sheet));
            assert_eq!(*sheet.read::<i32>(x).unwrap(), value);
        }
        assert!(!history.undo(&mut sheet));
        for value in [2, 9] {
            assert!(history.redo(&mut sheet));
            assert_eq!(*sheet.read::<i32>(x).unwrap(), value);
        }
        assert!(!history.redo(&mut sheet));
    }

    /// Keeps repeated equal states and captures pending edits without propagation.
    #[test]
    fn history_records_every_supplied_state() {
        let mut sheet = Sheet::new();
        let x = sheet.add_cell(1_i32);
        let mut history = SheetHistory::new(&sheet);
        history.record(&sheet);
        sheet.write(x, 2_i32).unwrap();
        history.record(&sheet);
        sheet.write(x, 3_i32).unwrap();
        assert!(history.undo(&mut sheet));
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 1);
        assert!(history.undo(&mut sheet));
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 1);
        assert!(!history.undo(&mut sheet));
        assert!(history.redo(&mut sheet));
        assert!(history.redo(&mut sheet));
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 2);
    }

    /// Restores priority-only steps without running relationship callbacks.
    #[test]
    fn history_restores_priority_without_callbacks() {
        let calls = Rc::new(Cell::new(0));
        let mut sheet = Sheet::new();
        let a = sheet.add_cell(1_i32);
        let b = sheet.add_cell(1_i32);
        let forward_calls = calls.clone();
        let reverse_calls = calls.clone();
        sheet
            .add_relationship(vec![
                Method::from_fn_1_1(a, b, move |value: &i32| {
                    forward_calls.set(forward_calls.get() + 1);
                    Ok(*value)
                }),
                Method::from_fn_1_1(b, a, move |value: &i32| {
                    reverse_calls.set(reverse_calls.get() + 1);
                    Ok(*value)
                }),
            ])
            .unwrap();
        sheet.write(a, 1_i32).unwrap();
        sheet.propagate().unwrap();
        assert!(sheet.is_source(a));
        let mut history = SheetHistory::new(&sheet);
        sheet.write(b, 1_i32).unwrap();
        sheet.propagate().unwrap();
        assert!(sheet.is_source(b));
        history.record(&sheet);
        let before_navigation = calls.get();
        assert!(history.undo(&mut sheet));
        assert!(sheet.is_source(a));
        assert!(!sheet.is_source(b));
        assert_eq!(*sheet.read::<i32>(a).unwrap(), 1);
        assert_eq!(*sheet.read::<i32>(b).unwrap(), 1);
        assert!(history.redo(&mut sheet));
        assert!(sheet.is_source(b));
        assert!(!sheet.is_source(a));
        assert_eq!(*sheet.read::<i32>(a).unwrap(), 1);
        assert_eq!(*sheet.read::<i32>(b).unwrap(), 1);
        assert_eq!(calls.get(), before_navigation);
    }
}
