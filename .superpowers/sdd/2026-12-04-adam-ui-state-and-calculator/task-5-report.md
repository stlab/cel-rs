# Task 5 report: Private sheet checkpoint history

This report gives the ownership-task implementer the completed history interface,
verification evidence, and integration obligations. It covers Task 5 only.

## Result

Implemented against base `46a08dda1c2a1f33e5bf030b1ba793e8e5abca62`:

- Added `adam-web-ui/src/binding/history.rs` and private `mod history`.
- Added `SheetHistory::{new, record, undo, redo, can_undo, can_redo}` with
  binding-module visibility.
- Stored the initial checkpoint and subsequent supplied states in a
  `Vec<SheetCheckpoint>` with a cursor.
- Preserved redo during navigation and removed only the redo suffix on record.
- Returned `false` without changing the sheet or cursor at navigation boundaries.
- Preserved equal states as separate steps, including priority-only changes.
- Restored checkpoints directly, without replay or graph callbacks.
- Added no equality comparison, history cap, serialization, or dependencies.

The local commit containing this report uses
`feat(adam-web-ui): add checkpoint history` and the required Copilot coauthor.
No push or pull request is part of this task.

## Algorithm research

The standard library supplies the required owned sequence: `Vec::truncate`
discards the redo suffix, `Vec::push` appends one captured checkpoint, and direct
indexing selects a navigation target. No additional algorithm or package is
necessary. Navigation bookkeeping is constant-time; checkpoint capture, restore,
and destruction retain their documented costs. Recording can move O(H)
checkpoint carriers during reallocation, with amortized constant-time sequence
bookkeeping for H retained states. It never clones earlier entries.

## RED/GREEN evidence

Added five contract-derived tests before the implementation:

- `history_initial_state_has_no_navigation`
- `history_keeps_redo_until_record`
- `history_record_after_undo_preserves_prefix`
- `history_records_every_supplied_state`
- `history_restores_priority_without_callbacks`

RED: `cargo test -p adam-web-ui --lib binding::history` exited 101 with five
`E0433` errors for the missing `SheetHistory`. The incomplete test module also
produced an unused `super::*` import warning. This was the expected
missing-implementation failure, not a dependency or environment failure.

GREEN: The identical command passed all five tests after implementation:
5 passed, 0 failed, 167 filtered out; no compiler warnings.

The tests catch missing initial state, incorrect cursor movement, off-by-one
boundaries, destructive navigation, incorrect suffix truncation, deduplication,
capture of the wrong state, loss of a priority-only step, and callback execution
during navigation. Pending writes and an empty sheet are included.

## Validation commands

All commands ran from the target worktree:

| Command | Result |
| --- | --- |
| `cargo test -p adam-web-ui --lib binding::history` before implementation | Expected RED, exit 101 |
| `cargo test -p adam-web-ui --lib binding::history` after implementation | GREEN, 5 passed |
| `cargo fmt --all` | Passed |
| `cargo test -p adam-web-ui --lib` | Passed, 172 tests |
| `cargo check -p adam-web-ui` | Passed without warnings |
| `cargo clippy -p adam-web-ui --all-targets -- -D warnings` | Passed |
| `cargo test -p adam-web-ui` | Passed |
| `cargo test -p adam-web-ui --quiet` | Passed: 172 unit tests, 3 integration tests, 91 doctests |
| `cargo fmt --all -- --check` | Passed |
| `git diff --check` | Passed |

Final workspace builds/tests, the five workspace/feature-mode clippy invocations,
workspace rustdoc, and rendered verification remain controller-owned, as
requested. This task changes no rendered UI.

## Self-review

Re-read the completed source through Scout and checked the implementation against
every interface and behavior in the brief. No blocking findings remain.

The sequence starts nonempty and every successful navigation keeps its cursor in
range. Boundary paths return before mutation. Recording captures the supplied
sheet once, retains the prefix including the current checkpoint, and appends the
new checkpoint without cloning older entries. Direct restore preserves checkpoint
state and avoids propagation. All six methods are exercised by the tests.

Source discovery and source reads used Scout with the exact absolute worktree
path. Scout reported unverified index freshness; no blocking freshness or indexed
impact-analysis claim is made. Scout review, impact, and affected-test analyses
were not run, so their results are unknown. Native reads covered the brief,
instructions, and skill artifacts only. The whole plan was not read.

## Concerns and integration seam

`SheetHistory` and its implementation each carry a narrow
`#[cfg_attr(not(test), allow(dead_code))]`, using the repository's existing
`allow(dead_code)` lint pattern. Remove both attributes when the next ownership
task adopts `binding::history::SheetHistory`; the adjacent knowledge comment marks
that seam. The allowances are disabled in test builds.

The owner must keep one history attached to one sheet identity and an unchanged
graph. It must not restore after a mutating-operation error. These are documented
preconditions inherited from Task 2; `Sheet::restore` performs its existing
identity/structure debug assertions. The history does not duplicate identity or
graph metadata.

The working tree was clean at task start. No uncommitted Scout memory files were
present at the final scope check, so there were none to include. No unrelated
project files changed.

## Doing evidence

- Doing ID: `c417922587cd43e58f65954d32a74e86`.
- Parent session: `d406b356-9c41-42f0-9aec-3c04334dbb0d`.
- Deliverables: implementation, tests, this report, and the local commit.
- Completion evidence: the passing commands listed here and the commit containing
  this report. The final handoff reports the ledger completion result.
