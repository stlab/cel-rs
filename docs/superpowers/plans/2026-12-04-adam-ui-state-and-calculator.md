# Adam UI state and calculator Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Supply Clone-backed sheet checkpoints, requirement-valid bound actions,
session undo/redo, and an inline loan-affordability example without UI recovery.

**Architecture:** Keep copying, state restoration, and dependency validity in
`adam-rs`; keep source origins in `adam-lang`; keep history and reactive bindings
in `adam-web-ui`. Document owners observe committed transactions but own their
recovery journals. Numeric editors retain their existing live-input default;
the calculator opts into commit-on-Enter/blur.

**Tech Stack:** Rust 2024, existing Adam/CEL libraries, Dioxus 0.7.10,
existing Dioxus VirtualDom/SSR and numeric-reducer test harnesses.

**Spec:** [Approved design](../specs/2026-12-04-adam-ui-simplification-design.md).

## Global Constraints

- Require Rust's `Clone` for all sheet values, without another copying trait.
- Leave panic recovery to the higher-level document model.
- Provide multi-step undo/redo through in-memory sheet checkpoints.
- Include requirements on cells read by contributing requirements transitively.
- Inline example sheets as Rust raw strings with source-line provenance.
- Use a loan-affordability estimator, with currency rounded only for display.
- Restore does not execute methods, filters, requirements, or conditional expressions.
- Checkpoints do not rebuild graphs or restore into another sheet.
- Do not add a package-consumption test framework or language grammar features.
- Add adjacent contracts and contract-derived tests; account for value clone
  and destruction costs. Do not promise recovery after mutation errors or panic.
- Follow repository warning, formatting, documentation, and five-mode Clippy
  gates before a PR. Do not install dependencies unless a manifest changed or
  validation reported a missing dependency.

## Review Focus

- Equal displayed values can carry different priorities: undo must restore the
  next edit's direction. Pin this in Task 2.
- A passing requirement can read a cell with failing requirements, including
  cycles and shared inputs. Pin this in Task 3.
- Enter followed by blur, composition events, and late formatting replies must
  not double-commit or resurrect an undone draft. Pin this in Task 8.
- A queued button event can outlive validity or model replacement; it must not
  invoke an action with an invalid/stale argument. Pin this in Task 7.
- Extreme rate/amount/term combinations must show unavailable estimates without
  retiring the calculator or inventing numeric defaults. Pin this in Task 9.

---

## Delivery and file map

This plan and the [graph extraction plan](2026-12-04-adam-graph-ui-extraction.md)
are separate deliverables. Prefer graph extraction first to settle shared
imports; this plan does not require its APIs. Do not run both plans concurrently
against the same worktree because they touch common manifests and consumers.

All **Create** paths and new interfaces below are **PROPOSED**. Test snippets
are bodies to place in the stated modules with their normal imports.

| Responsibility | Files |
| --- | --- |
| Erased cloning and sheet state | `adam-rs/src/cell.rs`, `adam-rs/src/sheet.rs`, proposed `adam-rs/src/sheet/checkpoint.rs` |
| Requirement dependency analysis | Proposed `adam-rs/src/sheet/validity.rs`, exports in `adam-rs/src/lib.rs` |
| Cell-producing adapters | `adam-rs/src/template/builder.rs`, `adam-lang/src/type_registry.rs`, `adam-lang/src/cell_value.rs` |
| Source-origin ownership and rendering | `adam-lang/src/source_map.rs`, `adam-lang/src/module.rs`, `adam-lang/src/parser.rs`, `adam-web-ui/src/labels.rs`, `adam-web-ui/src/build.rs` |
| History and reactive ownership | Proposed `adam-web-ui/src/binding/history.rs`, existing `owner.rs`, `types.rs`, `dioxus.rs`, `mod.rs` |
| Typed actions | Proposed `adam-web-ui/src/binding/action.rs` |
| Editor commitment and grouping | `adam-web-ui/src/components/number/draft.rs`, `number/tests.rs`, `numeric_editor/component.rs`, `binding/widgets.rs` |
| Host journal ownership | `begin/src/recovery.rs`, `begin/src/app.rs`, `adam-lang-book-live/src/lib.rs` |
| Calculator and guide | `adam-web-ui/examples/sheet_binding.rs`, proposed `adam-web-ui/examples/sheet_binding/loan.rs`, `docs/dioxus-integration.md` |

Task dependencies: 2 follows 1; 3 and 4 are independent of 1–2; 5 follows 2;
6 follows 3 and 5; 7 and 8 follow 6; 9 follows 4, 7, and 8. Separate implementation
agents must not edit overlapping files simultaneously.

### Task 1: Clone-backed cell storage

**Files:** Modify `adam-rs/src/cell.rs:36-91`, cell-creation entry points in
`adam-rs/src/sheet.rs`, `adam-rs/src/template/builder.rs`, and
`adam-lang/src/type_registry.rs:257-275`. Test in `cell.rs`, existing template
tests, and the `Sheet::add_cell` doctests.

**Interfaces:**
- Produces `CellData::clone_fn: fn(&dyn Any) -> Box<dyn Any>`.
- Produces private `clone_value<T: Any + Clone>(value: &dyn Any) -> Box<dyn Any>`
  in `cell.rs`, requiring that `value` contains `T`.
- Cell-producing generic entry points require `T: Any + Clone + PartialEq + 'static`.
  Existing writes need not add a redundant bound: their type must match a
  registered cell whose clone adapter already exists.

- [ ] **Step 1:** Add a clone-independence test and a compile-fail doctest that
  tries to add a `#[derive(PartialEq)] struct NonClone;` value. The adapter test is:

  ```rust
  let original = vec![vec![1_i32]];
  let mut copy = clone_value::<Vec<Vec<i32>>>(&original)
      .downcast::<Vec<Vec<i32>>>().unwrap();
  copy[0].push(2);
  assert_eq!(original, vec![vec![1]]);
  assert_eq!(*copy, vec![vec![1, 2]]);
  ```

- [ ] **Step 2:** Run `cargo test -p adam-rs --lib clone_value` and
  `cargo test -p adam-rs --doc`; confirm the missing adapter/incorrect
  compile-fail expectation exposes the old contract.
- [ ] **Step 3:** Store the ordinary `T::clone` adapter at creation. Propagate
  bounds through template initializers, conditional factories, and native
  language adapters. Keep `CellValue`'s existing validated canonical clone
  implementation; do not broaden CEL runtime requirements outside Adam.
  Update affected native fixtures to derive `Clone` where their values are
  independent. Document the independent-value semantic law.
- [ ] **Step 4:** Run `cargo test -p adam-rs -p adam-lang` and their doctests.
  Existing compound-cell capability tests must continue to reject missing
  cloning at the language boundary rather than panic inside `CellValue::clone`.
- [ ] **Step 5:** Format and commit as `feat(adam-rs): require Clone for sheet values`.

### Task 2: Reusable checkpoints

**Files:** Create `adam-rs/src/sheet/checkpoint.rs` and
`adam-rs/tests/checkpoints.rs`. Modify `adam-rs/src/sheet.rs`,
`adam-rs/src/sheet/cached.rs`, and `adam-rs/src/lib.rs`.

**Interfaces:**
- Consumes Task 1's erased clone adapter.
- Produces public `SheetCheckpoint: Clone`,
  `Sheet::checkpoint(&self) -> SheetCheckpoint`, and
  `Sheet::restore(&mut self, checkpoint: &SheetCheckpoint)`.
- Checkpoints carry a sheet-identity token and structure revision; restore
  requires both to match. Neither identifier is restored backwards.

- [ ] **Step 1:** Add `checkpoint_copies_nested_pending_values`:

  ```rust
  let mut sheet = Sheet::new();
  let value = sheet.add_cell(vec![vec![1_i32]]);
  let saved = sheet.checkpoint();
  sheet.write(value, vec![vec![2_i32]]).unwrap();
  sheet.restore(&saved);
  assert_eq!(sheet.read::<Vec<Vec<i32>>>(value).unwrap(), &vec![vec![1]]);
  sheet.write(value, vec![vec![3_i32]]).unwrap();
  sheet.restore(&saved.clone());
  assert_eq!(sheet.read::<Vec<Vec<i32>>>(value).unwrap(), &vec![vec![1]]);
  ```

  Also add `checkpoint_restores_priority_only_edit`: build a reversible
  equality relationship, save it, write the same effective value to its other
  endpoint, restore, then compare the result of a common subsequent edit with
  an uninterrupted equivalent sheet. Assert values and selected methods match.
  Cover remembered-strength spring-back, conforming filters, selected
  conditionals, pending/changed observations, and requirement/filter diagnostics.
- [ ] **Step 2:** Run `cargo test -p adam-rs --test checkpoints`; confirm failure
  from the absent checkpoint interface.
- [ ] **Step 3:** Snapshot mutable per-cell values and priorities, next strength,
  changed state, last selected plan, and diagnostics. Share only immutable
  planning artifacts. Use the existing structural-invalidation seam to
  advance a checked structure revision for actual graph changes; audit every
  structural mutator, not just cell/relationship insertion. Invalidate
  performance-only reuse caches on restore if restoring them is unnecessary.
  Never propagate on restore or catch clone panics.
- [ ] **Step 4:** Add `restore_executes_no_callbacks` using the existing
  callback-counting convention, and assert counts stay unchanged across
  restore. Run `cargo test -p adam-rs --test checkpoints` and
  `cargo test -p adam-rs --lib sheet`; all pass. Do not test violated restore
  preconditions. Document clone/destruction and captured-metadata costs.
- [ ] **Step 5:** Format and commit as `feat(adam-rs): add sheet checkpoints`.

### Task 3: Transitive requirement validity

**Files:** Create `adam-rs/src/sheet/validity.rs` and
`adam-rs/tests/validity.rs`. Modify `adam-rs/src/sheet.rs` and
`adam-rs/src/lib.rs`.

**Interfaces:**
- Produces public `CellValidity { pub valid: bool, pub violations: Vec<RequirementId> }`.
- Produces `Sheet::cell_validity(&self) -> HashMap<CellId, CellValidity>` and
  `Sheet::cell_valid(&self, id: CellId) -> bool`.
- A map contains every live cell. Before a successful propagation, its entries
  are invalid with no evaluated violations. Violation IDs are distinct and
  follow requirement registration order.

- [ ] **Step 1:** Add `passing_requirement_reads_invalid_requirement_input`:

  ```rust
  let mut sheet = Sheet::new();
  let a = sheet.add_cell(1_i32);
  let b = sheet.add_cell(2_i32);
  sheet.add_requirement(a, Requirement::from_fn_1(b, |_: &i32| Ok(true))).unwrap();
  let failed = sheet.add_requirement(
      b, Requirement::from_fn_1(b, |_: &i32| Ok(false)),
  ).unwrap();
  sheet.propagate().unwrap();
  assert!(sheet.cell_requirements_valid(a));
  assert!(!sheet.cell_valid(a));
  assert_eq!(sheet.cell_validity()[&a].violations, vec![failed]);
  ```

  Add cycles/shared-input cases asserting termination and one diagnostic per
  failed requirement. Contrast selected versus unselected method inputs,
  inactive branch values, conditional selectors that govern producer absence,
  intermediate outputs, unrelated failures, and conforming versus
  diagnostic-only filter arguments.
- [ ] **Step 2:** Run `cargo test -p adam-rs --test validity`; confirm the missing
  validity interface fails.
- [ ] **Step 3:** Build a dependency graph from the selected value producers,
  governing selectors, conforming filter inputs, and every attached
  requirement's inputs, including passing requirements. Propagate failed
  requirement identities along reverse dependency edges with visited sets.
  Reuse one analysis for the map and single-cell query; do not reuse
  `contributing_cells`, which explores potential alternate directions.
  Build adjacency once per batch. If propagating each failed requirement
  separately, document the resulting failed-requirement factor rather than
  claiming linear total work. Do not evaluate user callbacks here.
- [ ] **Step 4:** Run `cargo test -p adam-rs --test validity --test checkpoints`.
  Restore must reproduce validity and witness IDs; add that round-trip case.
- [ ] **Step 5:** Format and commit as `feat(adam-rs): expose transitive cell validity`.

### Task 4: Embedded-source line origins

**Files:** Modify `adam-lang/src/source_map.rs`, `adam-lang/src/module.rs`,
`adam-lang/src/parser.rs`, `adam-web-ui/src/labels.rs`,
`adam-web-ui/src/build.rs`, and `adam-web-ui/src/lib.rs`. Test in the existing
source-map/module/parser tests and `labels.rs`/build tests.

**Interfaces:**
- `SourceMap::insert_at(&mut self, file_name: &str, text: &str, start_line: u32) -> SourceId`.
- `SourceId::start_line(&self) -> u32`.
- `ModuleSet::insert_source_at(&mut self, path: ModulePath, file_name: &str, source: &str, start_line: u32) -> Result<(), ModuleDiagnostic>`.
- `AdamParser::parse_str_at(&mut self, source: &str, file_name: &str, start_line: u32) -> anyhow::Result<ParsedSheet>`.
- `build_sheet_at(source: &str, file_name: &str, start_line: u32) -> Result<BuiltSheet, BuildError>`.
- `format_parse_error_at(error: &cel_parser::ParseError, source: &str, file_name: &str, start_line: u32, renderer: &Renderer) -> String`.
- Existing convenience entry points delegate with line one. Start lines are
  one-based programmatic inputs; spans remain relative to their own text.

- [ ] **Step 1:** Extend `labels_render_owned_files_and_native_context`:
  use `insert_at("loan.rs", "a / b", 100)` and a separately owned caller at
  line 200. Assert rendered labels identify `loan.rs:100` and the caller's
  own line, retain native context, and do not offset either file twice.
  Add rejected-module syntax, type-check, runtime, leading-newline, later-line,
  secondary-label, and unchanged line-one file cases.
- [ ] **Step 2:** Run `cargo test -p adam-web-ui --lib labels_render` and
  `cargo test -p adam-lang --lib`; confirm missing origin APIs fail.
- [ ] **Step 3:** Add immutable start-line metadata to each source owner.
  Carry it into the temporary owner used for rejected source insertion as
  well as accepted sources. Refactor the anonymous frontend through the same
  origin-aware module path. Pass each source's line to
  `cel_parser::format_multi_span` in `format_source_labels`; retain a start line
  in source-free parse-error fallback data. Do not pad text or rewrite spans.
- [ ] **Step 4:** Run `cargo test -p adam-lang -p adam-web-ui` and their
  doctests. Add a raw-literal fixture with adjacent `line!() + 1`; after
  formatting, assert a deliberate source diagnostic names the actual Rust
  content line.
- [ ] **Step 5:** Format and commit as `feat(adam-lang): retain embedded source line origins`.

### Task 5: Sheet checkpoint history

**Files:** Create `adam-web-ui/src/binding/history.rs`; declare the private
module in `adam-web-ui/src/binding/mod.rs`. Keep its unit tests in that module.

**Interfaces:**
- Consumes Task 2.
- Produces private `SheetHistory::new(sheet: &Sheet) -> Self`,
  `record(&mut self, sheet: &Sheet)`, `undo(&mut self, sheet: &mut Sheet) -> bool`,
  `redo(&mut self, sheet: &mut Sheet) -> bool`, `can_undo(&self) -> bool`,
  and `can_redo(&self) -> bool`.
- One history belongs to one sheet identity and fixed structure. The owner
  never exposes the history for use against another sheet.

- [ ] **Step 1:** Add `history_keeps_redo_until_record`:

  ```rust
  let mut sheet = Sheet::new();
  let x = sheet.add_cell(1_i32);
  sheet.propagate().unwrap();
  let mut history = SheetHistory::new(&sheet);
  sheet.write(x, 2_i32).unwrap();
  sheet.propagate().unwrap();
  history.record(&sheet);
  assert!(history.undo(&mut sheet));
  assert_eq!(*sheet.read::<i32>(x).unwrap(), 1);
  assert!(history.can_redo());
  assert!(history.redo(&mut sheet));
  assert_eq!(*sheet.read::<i32>(x).unwrap(), 2);
  ```

  Add several steps, end-boundary false returns, a priority-only step, and
  recording after undo, which must remove only the redo suffix.
- [ ] **Step 2:** Run `cargo test -p adam-web-ui --lib binding::history`;
  confirm the missing implementation fails.
- [ ] **Step 3:** Use a `Vec<SheetCheckpoint>` and cursor. Record only the
  supplied current state; do not clone prior entries or replay edits.
  No count cap, deduplication by display text, or serialization.
- [ ] **Step 4:** Run the same focused command; assert all history cases pass.
- [ ] **Step 5:** Format and commit as `feat(adam-web-ui): add checkpoint history`.

### Task 6: Model ownership, publication, and host migration

**Files:** Modify `adam-web-ui/src/binding/{owner,types,dioxus,recording,mod}.rs`,
`adam-web-ui/src/build.rs`, `adam-web-ui/src/inspector/tests.rs`,
`begin/src/{app,recovery,app_tests}.rs`,
`adam-lang-book-live/src/lib.rs`, `adam-web-ui/examples/sheet_binding.rs`,
and existing binding tests and callers.
Update corresponding API examples as part of this migration.

**Interfaces:**
- Consumes Tasks 3 and 5.
- Produces `SheetOptions { pub history: bool }`, defaulting to false.
- `SheetOwner::new(built: BuiltSheet, options: SheetOptions) -> Result<Self, BuildError>`.
- `use_sheet(factory: ModelFactory, options: SheetOptions, on_event: EventHandler<SheetEvent>) -> Result<SheetHandle, Rc<BuildError>>`;
  `SheetHandle::new` takes the same arguments and returns `Result<Self, BuildError>`.
- Owner and handle expose `can_undo(&self) -> Result<bool, BindingError>` and
  `can_redo(&self) -> Result<bool, BindingError>`. Owner `undo`/`redo` take
  `&mut self`; handle variants take `&self`; all return
  `Result<bool, BindingError>`. No-history/end cases return `Ok(false)`;
  unavailable-model cases report an error.
- `SheetEvent` gains `change: Option<ModelChange>`. Define
  `ModelChange::Committed { transactions: Vec<Vec<CellEdit>>, origin: UpdateOrigin }`,
  `Navigated(HistoryDirection)`, `Installed`, `Preview`, and `GestureCancelled`;
  `HistoryDirection` has `Undo` and `Redo`. Ordinary commits contain one
  ordered transaction. Task 8 uses multiple transactions for one gesture.
- `CellFlags` gains `requirements_valid: bool`, independent of writability
  and filter diagnostic styling.
- `replace(factory: ModelFactory, options: SheetOptions)` constructs once;
  `install(candidate: SheetOwner)` keeps instance invalidation semantics.
- Recording takes schema identity explicitly:
  `capture(&self, schema_key: &str, result_keys: &[&str])`,
  `start_recording(&mut self, schema_key: String, result_keys: &[&str])`,
  and `SheetOwner::playback(factory: ModelFactory, schema_key: String, recording: &Recording, options: SheetOptions)`.
  Preserve their existing result/error types. Handle capture/start wrappers
  mirror those arguments; its
  `playback(&self, factory: ModelFactory, schema_key: String, recording: &Recording, options: SheetOptions) -> Result<(), PlaybackError>`
  constructs and installs a separate owner, never resurrecting a failed one.

- [ ] **Step 1:** In existing binding and inspector tests, replace
  output-requirement rejection expectations with:
  `apply` is accepted, the edited value is published, requirements are
  invalid, diagnostics contain the authored label, undo restores validity,
  and redo restores the invalid state. Assert the same invalid state can
  initialize an owner. Add a rejected-conversion case with unchanged views,
  usable inspection, and preserved redo.
- [ ] **Step 2:** Run `cargo test -p adam-web-ui --lib binding` and confirm
  existing rejection behavior fails those assertions.
- [ ] **Step 3:** Remove reconstruction/factory/journal ownership and
  `restore_accepted`/`with_accepted_state` from the binding owner.
  Parse all edits before mutation. Publish false requirements and filter
  diagnostics without rejecting a successful propagation, including initial
  construction. Use one batched validity analysis for publication.
  Wire optional history and return explicit navigation results.
  Remove recovery-specific validation/error variants; rename publication
  binding errors rather than retaining `BuildError::Recovery` terminology.
  Any actual mutating error discards/retires the model; checkpoint restore is
  not a failure fallback.
- [ ] **Step 4:** Deliver changes through the existing post-borrow event
  queue. Empty applies and rejections have no committed change;
  `RecordingFailed` still carries its already-committed change.
  Undo/redo emit navigation, never committed writes or recordings.
  Installation starts a new history and retires old bindings.
- [ ] **Step 5:** Move the serializable journal data into the existing Begin
  and book host modules, with their existing schema/source fields and
  `Vec<Vec<CellEdit>>` transaction representation. Move committed groups from
  events into those journals; do not reread a failed model. Preserve each
  host's explicit persistence/shutdown behavior. Recording remains opt-in,
  receives schema keys only when used, and cannot reconstruct a failed owner.
  Migrate the existing standalone example and its tests to the new signatures
  and non-recovery behavior so the package remains buildable;
  Task 9 replaces its area/recording presentation with the calculator.
- [ ] **Step 6:** Run `cargo test -p adam-web-ui -p begin -p adam-lang-book-live`.
  Assert post-borrow callbacks can inspect/reenter, host journals include
  invalid-requirement commits and committed recorder failures exactly once,
  navigation adds no writes, and mutation failure forbids live inspection.
  Existing independent-root and stale-binding tests must still pass.
- [ ] **Step 7:** Format and commit as
  `refactor(adam-web-ui): separate UI state from document recovery`.

### Task 7: Typed, requirement-bound actions

**Files:** Create `adam-web-ui/src/binding/action.rs`. Modify `binding/mod.rs`,
`binding/dioxus.rs`, `binding/types.rs`, and `binding/dioxus_tests.rs`.
Reuse the styled button in `components/button/component.rs`.

**Interfaces:**
- `SheetHandle::typed_cell<T: Any + Clone + 'static>(&self, key: &str) -> Result<TypedCellBinding<T>, BindingError>`.
- `TypedCellBinding<T>::is_valid(&self) -> Result<bool, BindingError>`.
- `TypedCellBinding<T>::clone_argument(&self) -> Result<Option<T>, BindingError>`.
  `None` intentionally means the live bound cell has unsatisfied contributing
  requirements; unavailable/stale/type/key failures are errors.
- `binding::Button<T: Any + Clone + 'static>` takes `bind`,
  `onaction: EventHandler<T>`, and `children: Element`.
  Props equality compares binding/handler identity; do not require `T: Eq`
  or add an unnecessary `PartialEq` bound to the action argument.
- Add `BindingError::TypeMismatch { key: String, expected: TypeId, actual: TypeId }`.

- [ ] **Step 1:** Add `typed_action_rechecks_validity_and_releases_borrow`:
  bind a derived `String` cell, invalidate a contributing requirement after
  rendering, then dispatch the old event. Assert zero action calls. Restore
  validity and change the value; activation receives the latest string.
  Its callback performs another edit without reentrancy failure.
  Assert a binding retained across installation reports `RetiredInstance`.
- [ ] **Step 2:** Run `cargo test -p adam-web-ui --lib binding::dioxus_tests`;
  confirm the missing typed action API fails.
- [ ] **Step 3:** Check the registered type and instance, recheck core
  requirement validity, and clone the argument under one owner borrow.
  Drop the borrow before the event handler. Render binding errors explicitly
  and use `requirements_valid` for disabled state, not editor `disabled` or
  `readonly`. Do not suppress a valid action on a forced or output cell.
- [ ] **Step 4:** Run the focused tests plus missing-key/type-mismatch,
  unrelated-requirement, output-cell, and compound-argument independence
  cases. Assert an invalid cell returns `Ok(None)` and an unavailable owner
  returns an error, never a made-up argument.
- [ ] **Step 5:** Format and commit as `feat(adam-web-ui): bind typed actions to valid cells`.

### Task 8: Committed drafts and grouped gestures

**Files:** Modify `components/number/{draft,tests}.rs`,
`components/numeric_editor/component.rs`, `binding/widgets.rs`,
`binding/{owner,dioxus,types}.rs`, and existing component/binding tests.

**Interfaces:**
- Produces `CommitPolicy::{OnInput, OnCommit}`, defaulting to `OnInput`.
  Add `commit_policy` to numeric-editor props and `EditNumber`/`EditSlider`.
- Add `fraction_digits: Option<u8>`, defaulting to `None`, to the same props.
  When present, pass equal minimum/maximum fraction digits through the existing
  `format_number_script` options. Keep its explicit formatting/support errors.
- Add `NumberDraft::set_commit_policy(&mut self, policy: CommitPolicy)`,
  configured on mount, and `DraftEvent::Commit`, `DraftEvent::Cancel`, and
  `DraftEvent::Reset`. Reset discards the local draft in favor of the latest
  synchronized model and invalidates outstanding formatting replies.
- Produce model-independent `GesturePhase::{Begin, Commit, Cancel}` and
  `on_gesture: Option<EventHandler<GesturePhase>>` numeric-editor callback.
- Add `reset_revision: u64`, defaulting to zero, to numeric-editor props.
  The binding handle maintains a checked draft-reset revision separate from
  its installation identity. Navigation/cancellation advances this revision;
  widgets synchronize the model and then deliver Reset.
- `CellBinding::{begin_gesture, commit_gesture, cancel_gesture}` return
  `Result<(), BindingError>`, `Result<bool, BindingError>`, and
  `Result<bool, BindingError>` respectively. Owner counterparts take the
  originating key. A gesture belongs to one binding instance/key.

- [ ] **Step 1:** In the existing reducer harness, add
  `commit_policy_submits_once_on_enter_then_blur`: after focus, input `"123"`
  emits no submission under `OnCommit`; Commit emits `Submit("123")`; Blur
  emits none. Add invalid-draft, Escape, composition, and external-reset
  cases, including a late formatting reply after undo.
  Assert `OnInput` retains the established complete-input submission behavior.
  Also supply rounded display text `"386.66"` over a full-precision model,
  focus and commit without any input event, and assert no write occurs.
- [ ] **Step 2:** Run `cargo test -p adam-web-ui --lib components::number`
  and confirm the missing policy/commit behavior fails.
- [ ] **Step 3:** Extend the reducer and thread policy/events through the
  existing numeric component; do not create a second parser or formatter.
  On-commit blur submits a valid dirty draft once; invalid drafts report an
  error and revert to the model. Navigation resets the draft and invalidates
  old formatter replies without causing blur to submit that draft later.
- [ ] **Step 4:** Implement gesture ownership: capture one starting
  checkpoint, publish preview updates without history/recording/committed
  notifications, then record one final checkpoint on commit. Preserve the
  actual ordered preview transaction groups in the single committed event,
  so document replay does not collapse several propagations into one.
  Cancellation restores the starting state without removing redo.
  Undo/redo first cancel a pending gesture. Reject an overlapping gesture
  or unrelated edit during it explicitly rather than silently merging it.
  Pointer release/key release commits; pointer cancellation/Escape cancels.
  Add `BindingError::GestureInProgress` for overlapping gestures or unrelated
  edits. A pre-mutation rejection leaves the gesture/model usable.
- [ ] **Step 5:** Add `gesture_has_one_history_step_and_preserves_host_groups`:
  preview 2, 3, 4 from initial 1; commit; one undo restores 1, one redo
  restores 4, and the host receives the three actual transaction groups
  once. A cancelled gesture preserves the preexisting redo branch.
  Run `cargo test -p adam-web-ui --lib` and verify Enter/blur behavior through
  the mounted numeric-control harness, not only the pure reducer.
- [ ] **Step 6:** Format and commit as `feat(adam-web-ui): group committed editor interactions`.

### Task 9: Inline loan-affordability calculator and guide

**Files:** Replace `adam-web-ui/examples/sheet_binding.rs`; create
`adam-web-ui/examples/sheet_binding/loan.rs`. Remove its no-longer-used
`sheet_binding.adm2` fixture after updating its consumers. Update
`adam-web-ui/Cargo.toml` only as required for clipboard bindings, existing
example tests, and `docs/dioxus-integration.md`.

**Interfaces:**
- `loan::payment_factor(annual_percent: f64, months: u32) -> f64`, requiring
  finite nonnegative rate and positive months, returns payment per unit principal.
- `loan::estimate(principal: f64, annual_percent: f64, months: u32, payment: f64) -> LoanEstimate`.
- `LoanEstimate` is an example-local `Clone + PartialEq + Debug` value with
  explicit `Valid` data or `Invalid` diagnostics; no guessed numeric defaults.
- `loan::summary(estimate: &LoanEstimate) -> String`.
- Calculator-local `decode_finite(text: &str) -> Result<f64, InputError>`
  rejects non-finite user input through a `ScalarCodec<f64>` without changing
  the generic numeric editor's supported floating values.
- Example-local `async fn copy_summary(summary: String) -> Result<(), String>`
  and `fn copy_status(result: Result<(), String>) -> String`.
- Keep `demo_factory() -> anyhow::Result<ModelFactory>` as the example
  construction seam; its factory selects one inline root and builds once.

- [ ] **Step 1:** Add `loan_initial_estimate_and_inverse` in the example's
  existing test suite:

  ```rust
  let factor = loan::payment_factor(6.0, 60);
  let payment = 20_000.0 * factor;
  assert!((payment - 386.6560305885584).abs() < 1e-10);
  assert!((payment / factor - 20_000.0).abs() < 1e-9);
  assert_eq!(format!("{payment:.2}"), "386.66");
  assert_eq!(format!("{:.2}", payment * 60.0), "23199.36");
  ```

  Test zero interest with factor `1.0 / 60.0`, near-zero interest, both
  relationship directions, unchanged full-precision values after formatting,
  invalid rate/term, extreme finite input overflow, and finite parsing rejection
  for NaN/infinity in this calculator.
- [ ] **Step 2:** Run
  `cargo test -p adam-web-ui --example sheet-binding --features example`;
  confirm tests fail against the old example.
- [ ] **Step 3:** Implement the stable factor with monthly
  `r = annual_percent / 1200.0`: use `1.0 / months` for `r == 0`, otherwise
  `r / -(-f64::from(months) * r.ln_1p()).exp_m1()`.
  Wire the example helper with `#[path = "sheet_binding/loan.rs"] mod loan;`.
  The sheet guards factor evaluation using rate/term-only dependencies, avoiding
  a guard cycle through amount/payment. Its two methods compute amount times
  factor or payment divided by factor. The estimate constructor checks
  validity and overflow before totals/subtraction; expose invalid results as
  unavailable. Normalize rounded signed zero only in human-readable output.
- [ ] **Step 4:** Register the example's pure factor, estimate, validity, and
  summary operations using existing `OperationSignature` adapters. Store the
  sheet as a raw string with adjacent `file!()`/`line!()` origin capture.
  Use the exact source-origin APIs from Task 4. Set initial priorities for
  principal 20,000, annual nominal rate 6 percent, and term 60 months.
  Use stable sheet keys `principal: f64`, `annual_rate: f64`, `months: u32`,
  `payment: f64`, `terms_valid: bool`, `factor: f64`,
  `estimate: LoanEstimate`, and `summary: String`. The summary is a computed
  output; its dependency cone includes estimate validity and the input
  requirements.
  Requirements protect finite positive amount/payment, nonnegative finite
  rate, positive term, and representable estimates; invalid requirements
  remain editable and disable the summary action.
- [ ] **Step 5:** Bind numeric controls with `CommitPolicy::OnCommit`, enable
  session history, and set `fraction_digits: Some(2)` for monetary controls.
  Render the approved fields, totals, qualification, undo/redo, and typed
  summary button. Use the existing document JavaScript channel on both
  desktop and web to call `navigator.clipboard.writeText`; JSON-encode the
  string and report transport errors, absent support, and permission failure.
  Test `copy_status(Ok(())) == "Summary copied."` and a permission error
  producing `"Could not copy summary: permission denied"`. Do not introduce a
  clipboard library or backend solely for this action. Copying neither writes
  a cell nor creates history.
- [ ] **Step 6:** Extend the existing VirtualDom/event harness to assert
  changed amount/payment drive each other, rate/term edits preserve the
  most-recent direction, invalid inputs stay editable, summary availability
  follows requirements, copy failure keeps the model/history usable, and
  multiple undo/redo steps restore subsequent editing behavior.
  Run the example test command and `cargo test -p adam-web-ui`.
- [ ] **Step 7:** Rewrite the integration guide around this example and the
  UI/document boundary. Preserve separate recording API guidance without
  presenting recording as undo. Render and exercise native and web calculator
  builds; verify clipboard success and visible failure through real interaction.
  For affected Begin integration, use `verifying-begin-ui`.
- [ ] **Step 8:** Run the final gate below. Update the proposed dated
  `docs/superpowers/2026-12-04-adam-ui-simplification-handoff.md` before a phase PR,
  recording this plan's completed work and the graph plan's actual status.
  Format and commit as `feat(adam-web-ui): demonstrate loan affordability`.

## Final validation and self-review

Execute from the workspace root unless a directory is specified:

```bash
cargo fmt --all
cargo build --workspace
cargo test --workspace
cargo test --doc --workspace
cargo clippy --workspace --exclude begin --all-targets -- -D warnings
cargo clippy -p begin --no-default-features --all-targets -- -D warnings
cargo clippy -p begin --all-targets -- -D warnings
cargo clippy -p ez-adam --no-default-features --all-targets -- -D warnings
cargo clippy -p ez-adam --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --lib --no-deps --workspace
```

Run `npm test` from `begin/`; restore dependencies with `npm ci` only if
needed. Also run extracted graph tests if that plan is integrated. Preserve
the repository's sanitizer CI coverage for changed core storage; use its
documented nightly/explicit-target commands on supported hosts rather than
claiming a sanitizer result from ordinary tests.

Every implementation commit includes the required Copilot co-author trailer.
Include uncommitted Scout memory files with repository commits as requested,
without staging unrelated user changes. Do not push or open a PR without the
requested workflow and applicable full validation.

Self-review coverage: Clone/checkpoints → Tasks 1–2; requirement closure →
Task 3; all source-origin/error paths → Task 4; history and host ownership →
Tasks 5–6; typed actions → Task 7; drafts/gestures → Task 8; useful calculator,
copy status, rendering, and integration guide → Task 9. Graph/asset migration
is covered by the companion plan. No implementation starts before plan review.
