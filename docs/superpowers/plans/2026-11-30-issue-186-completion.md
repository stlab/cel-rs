# Dependency-ordered conditionals implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete #186 by making downstream conditionals observe upstream
forced effective values without losing aspirations, priorities, or plan reuse.

**Architecture:** Derive conditional batches from the existing static
guard-dependency graph. Evaluate each batch after staging its prerequisites
under previously resolved branches, then retain the existing final-plan
provenance check and commit boundary. Cache immutable preparation per batch,
never evaluated branch values across propagations.

**Tech stack:** Rust 2024; existing Adam graph, planner, staged executor, and
authored-language test infrastructure. No additional dependencies.

**Spec:** [Approved #186 completion design](../specs/2026-11-30-issue-186-completion-design.md).

## Global constraints

- Method selection remains strength-based and value-blind.
- Preserve source aspirations and the first remembered forcing priority.
- Preserve guard-cycle and seed-cycle errors, error sites, and the existing
  pre-commit/post-commit error distinction. Do not add rollback.
- Structural changes invalidate schedule/preparation eligibility; ordinary
  writes retain structurally valid schedules.
- Keep crop simplification in v1 issue #298. Preserve center-preserving fitting;
  do not implement a nearest-position policy.
- Preserve the unrelated edits in `Cargo.lock`, `adam-web-ui/Cargo.toml`, and
  `begin/Cargo.toml`. Stage only task-owned files.
- Add adjacent contracts and contract-derived tests; do not test precondition
  violations or introduce speculative parser lookahead.

## Review focus

- Same-value forcing changes producers even when numeric values do not change:
  the guard still succeeds; Task 2 pins this.
- Conditional registration order differs from dependency order:
  batch order, effective values, and diagnostics remain deterministic; Tasks 1/2.
- Shared branch relationships have multiple possible activating owners:
  active-set union semantics and prerequisite reuse survive; Task 2.
- Unsettled unrelated components contain failing seeds or filters:
  ready upstream guards do not prematurely evaluate those components; Task 2.
- A propagation fails after a successful display snapshot:
  eligibility is discarded, display/commit semantics remain unchanged, and
  cached/fresh outcomes agree; Tasks 2/3.

## File responsibilities and execution order

`adam-rs/src/sheet/dependency.rs` owns graph analysis and the conditional
schedule. `adam-rs/src/sheet/prerequisites.rs` selects a requested guard-input
cone. `adam-rs/src/sheet/cached.rs` owns phase preparation, reuse, and scheduled
propagation. `adam-rs/src/sheet.rs` owns their state and public contracts.

Task 1 supplies the schedule to Task 2. Task 2 changes the tightly coupled
staging/cache path. Task 3 verifies the authored-language consumer and completes
release-quality checks. Do not implement these tasks concurrently against the
same worktree.

---

### Task 1: Validated conditional batches

**Files:** Modify `adam-rs/src/sheet/dependency.rs` and
`adam-rs/src/sheet.rs` (`Sheet`, initialization, structural invalidation,
`validate`). Add tests to the existing dependency module.

**Interfaces:**

- Produce `pub(super) struct GuardBatch { conditionals: Vec<ConditionalId>,
  inputs: Vec<CellId> }` and `pub(super) struct GuardSchedule {
  batches: Vec<GuardBatch> }`, with fields visible to the parent sheet module.
- Produce `Sheet::analyze_guard_dependencies(&self) ->
  Result<GuardSchedule, DependencyPath>` in the dependency module.
- Replace `guard_independent: bool` with
  `guard_schedule: Option<Rc<GuardSchedule>>`. `validate(&mut self) ->
  Result<(), Error>` retains its public signature and caches successful analysis.
- Task 2 consumes the immutable schedule through `Rc::clone`; no cell values
  belong in this structure.

- [x] **Step 1: Add failing schedule-contract tests.**

  Add `guard_batches_follow_dependencies_not_registration`,
  `computed_guard_waits_for_all_upstream_decisions`,
  `empty_output_conditionals_are_still_scheduled`, and
  `filter_argument_dependencies_order_guard_batches`.
  Assert that each conditional appears once; a dependent batch follows every
  producer-controlling batch; independent entries retain insertion order; the
  batch input list deduplicates all declared match inputs.
  Keep the existing guard-cycle path assertions when replacing the private
  `guard_violation()` helper.

- [x] **Step 2: Run the tests and confirm missing-interface failures.**

  Run `cargo test --locked -p adam-rs --lib sheet::dependency`.

- [x] **Step 3: Implement graph analysis and validation caching.**

  Reuse `static_dependency_graph()`, its SCC analysis, and its deterministic
  guard-cycle path reconstruction. Condense SCCs and use Kahn topological
  traversal. Propagate a dependency depth across the DAG, advancing it across
  guard edges; place a conditional after the maximum depth of all its inputs.
  Bucket by depth and preserve conditional insertion order within each bucket.
  Empty-input subjects belong to the first batch. Ignore empty depth buckets.

  Return the same `DependencyPath` for invalid graphs. Cache the schedule only
  after successful validation. Update every former `guard_independent`
  invalidation site, including successful relationship/conditional/filter
  mutations; preserve behavior for rejected mutations. Keep the existing
  `last_plan` display snapshot independent of this cache.

- [x] **Step 4: Verify the new schedule and existing graph diagnostics.**

  Run `cargo test --locked -p adam-rs --lib sheet::dependency`, then
  `cargo test --locked -p adam-rs --test dependency_guards`.
  Both commands must pass without warnings. Check that ordinary reversible
  method cycles remain allowed and guard-edge cycles remain rejected.

- [x] **Step 5: Format and commit only Task 1 files.**

  Run `cargo fmt --all`. Commit the task-owned changes with the required
  `Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>` trailer.

### Task 2: Scheduled prerequisites, forcing transitions, and cache parity

**Files:** Modify `adam-rs/src/sheet/prerequisites.rs`,
`adam-rs/src/sheet/cached.rs`, and `adam-rs/src/sheet.rs`.
Add public-contract regressions to `adam-rs/tests/integration.rs`.

**Interfaces:**

- Consume Task 1's `GuardSchedule` and `GuardBatch`.
- Replace `guard_prerequisite_steps(&self, order: &[PlanStep])` with
  `guard_prerequisite_steps(&self, order: &[PlanStep], inputs: &[CellId]) ->
  Result<Vec<PlanStep>, Error>`. Retain transitive producer/filter closure,
  self-reference handling, deduplication, and selected execution order.
- Replace the all-conditionals `build_active_set_staged()` helper with
  `activate_conditional_batch(&self, conditionals: &[ConditionalId],
  stage: &PropagationStage, active: &mut HashSet<RelationshipId>) ->
  Result<(), Error>`. Preserve keyed/default branch matching and active-set union.
- Use `pre_plan_caches: Vec<Option<CachedPlan>>` and the existing
  `main_plan_cache: Option<CachedPlan>` in `Sheet`.
- Extend `PlanPhase` with `Conditional`. Retain `Unconditional` for the
  initial baseline and `Main` for the final plan.
- Extend `acquire_prepared_plan(&mut self, cache: &mut Option<CachedPlan>,
  active: &HashSet<RelationshipId>, phase: PlanPhase,
  inputs: Option<&[CellId]>) ->
  Result<(Rc<PreparedPlan>, PriorityPolicy), Error>`.
  Prerequisite phases use `Some(inputs)`; final preparation uses `None`.
- Change `propagate_with_caches(&mut self,
  pre: &mut Vec<Option<CachedPlan>>, main: &mut Option<CachedPlan>) ->
  Result<(), Error>` to own the ordered phase loop. Keep public `propagate()`
  unchanged.

- [x] **Step 1: Add the consistent forcing regressions before changing staging.**

  Add an affine guard fixture using the approved sheet's values, not the
  older deliberately non-inverse guard fixture. Register every conditional
  upfront. Test both registration orders and forced values 11 and 13.

  For `upfront_guard_observes_forced_effective_value`, assert this lifecycle:

  ```rust
  // After writes guard=22, a=11 and initial propagation:
  assert_eq!(snapshot(&fixture), (11.0, 111.0, 1.0));
  // After mode=1 and propagation:
  assert_eq!(snapshot(&fixture), (13.0, 113.0, 2.0));
  assert_eq!(*fixture.sheet.source::<f64>(fixture.a).unwrap(), 11.0);
  // After mode=0 and propagation:
  assert_eq!(snapshot(&fixture), (11.0, 111.0, 1.0));
  ```

  Here `snapshot(&AffineGuardFixture) -> (f64, f64, f64)` reads `(a, guard,
  result)`; the local fixture contains `sheet`, `mode`, `a`, `guard`, and
  `result`. Repeat activation/release twice. Add
  `same_value_forcing_preserves_downstream_guard` with forced value 11.

- [x] **Step 2: Confirm the existing activation conflict.**

  Run `cargo test --locked -p adam-rs --test integration upfront_guard` and
  `cargo test --locked -p adam-rs --test integration same_value_forcing`.
  Expect the new propagation-success assertions to fail with `Conflict`.

- [x] **Step 3: Implement batch-specific prerequisite preparation and execution.**

  Generalize the existing guard-cone helper to the supplied input slice.
  Add its focused test `requested_guard_cone_omits_other_guard_prerequisites`.
  Include a multi-output producer and transitive filter arguments so deduplication
  and atomic output binding retain their existing contract.

  Start one `PropagationStage`, one `SeedEvaluationCache`, and one
  source-filter diagnostic collection per propagation. Start the active set
  with unconditional relationships. For each scheduled batch, prepare its
  input cone under already selected branches, evaluate only its required seeds
  and steps, then activate the batch's selected relationships. Do not execute
  unrelated future components or repeatedly evaluate guards to convergence.

  Use the initial unconditional phase's `PriorityPolicy::Remembered` behavior.
  Intermediate conditional phases use the final phase's
  `RememberedUnlessForced` policy, including its currently active forced outputs.
  Reuse `priority_for_cell()` rather than duplicating priority rules.

  Retain the initial unconditional plan's forced-output baseline through the
  entire loop. Pass that baseline, not the last intermediate plan's forced
  outputs, to `update_remembered_strengths()` after final execution. Otherwise
  forcing introduced by an earlier batch can lose its first remembered priority.

  Verify every used prerequisite phase against the final provenance before
  committing. Reuse the existing final execution, reclassification, requirement,
  filter-diagnostic, post-processing, and display-publication path.

- [x] **Step 4: Preserve phase eligibility and invalidation.**

  Store the owned prerequisite input frontier in `PreparedPlan`; compare
  borrowed slices on hits. Reuse requires matching active relationships,
  frontier, and the existing priority/source certificate. `Main` has no frontier.
  Extend write invalidation, structural invalidation, post-processing certificate
  marking, and the test-only forced-replan path to every prerequisite entry.
  Successful propagation restores eligibility; errors restore none.
  Keep signatures shared across all stages of unchanged structure.

- [x] **Step 5: Add and run generalization and differential regressions.**

  Add direct-subject, computed-subject, multi-input, and three-conditional-chain
  variants of the effective-value contract. Add a shared-branch-relationship
  case: the relationship is active when either or both owners select it and
  inactive only when neither selects it.

  Add `filtered_guard_waits_for_forced_bound`: a subject with aspiration 20
  clamps between 0 and `a`; its conditional selects results 1 and 2 for
  subjects 11 and 13. Assert the subject/result pairs `(11, 1)`, `(13, 2)`,
  and `(11, 1)` across activation/release.

  Add `unselected_future_branch_does_not_evaluate_failing_method`: propagation
  succeeds while that branch is inactive and reports `Error::MethodFailed`
  when it becomes required. Preserve the different filter-failure contract:
  recorded `FilterViolation::Failed` must not become an aborting method error.

  Extend the existing cached/fresh snapshot helpers to exercise the consistent
  upfront guard through writes, unchanged values, forcing, release, reactivation,
  and prerequisite errors. After successful steps, compare values, sources,
  priorities as exposed by existing snapshot helpers, selected methods, forcing
  state, changed cells, and diagnostics. After an error, compare error sites
  and only the documented display/commit observations; then discard both
  failed sheets.

  Extend existing reuse-stat tests to demonstrate plan reuse on unchanged
  writes, phase-local invalidation, shared signatures, and correct structural
  rebuilds. Change count expectations only for work the approved staged
  architecture actually introduces; do not remove reuse protection.

  Run `cargo test --locked -p adam-rs`. All existing tests and the added
  regressions must pass without warnings.

- [x] **Step 6: Format and commit Task 2.**

  Run `cargo fmt --all`. Commit only task-owned files with the required trailer.

### Task 3: Authored-sheet contract and completion evidence

**Files:** Modify `adam-lang/src/parser.rs` tests and the relevant contract/module
documentation in the changed Adam runtime files. Update the approved design's
implementation status and add `docs/superpowers/2026-11-30-issue-186-handoff.md`.

**Interfaces:** Consume unchanged `AdamParser::parse_str()`, `ParsedSheet` writes,
`source()`, and `propagate()`. No new public runtime or language API.

- [x] **Step 1: Add the authored-sheet regression.**

  Add `conditional_chain_observes_forced_effective_values` using the complete
  approved sheet verbatim. Write `guard=22`, then `a=11`; check initial
  `(a, guard, result) = (11, 111, 1)`. Toggle mode through `1, 0, 1, 0`;
  require `(13, 113, 2)` and `(11, 111, 1)` respectively and retained aspiration
  11. The native differential regressions in Task 2 own callback-error and
  display/commit assertions; do not duplicate them through parser setup.

- [x] **Step 2: Verify the authored integration and geometry scope.**

  Run `cargo test --locked -p adam-lang conditional_chain_observes_forced_effective_values`.
  The new regression must pass with Task 2.
  Run `cargo test --locked -p cel-euclid --features adam --test crop_straighten_math --test composition`.
  Preserve the 12 existing crop/composition tests without changing their fitting
  math or claiming they prove arbitrary containment.

- [ ] **Step 3: Update contracts and the issue handoff.**

  Document dependency-ordered guard evaluation, schedule/cache invalidation,
  and actual non-constant costs. Retain the provenance safeguard and documented
  error boundaries. Record verified commands, deliberately separate #298 work,
  and any remaining release work in the dated handoff.
  Do not mark the entire v1 milestone complete.

- [ ] **Step 4: Run the repository's complete pre-PR gates.**

  Verify the task's actual PR snapshot, not an accidental mixture with the
  unrelated dependency edits. If those edits remain, obtain approval for a
  clean validation worktree; do not stash, overwrite, or commit them.

  Run:

  ```bash
  cargo fmt --all --check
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

  Require zero failures and no warnings other than the documented macOS
  `block v0.1.6` future-incompatibility warning. Do not modify the user's
  dependency work to hide a failure. No UI, extension, or JavaScript files
  change in this plan; if that scope changes, add their required checks.

- [ ] **Step 5: Review, commit, and open the focused PR.**

  Use the completion-verification and code-review workflows. Fix in-scope
  findings; create issues for genuinely out-of-scope findings. Review the
  task-owned diff independently of the pre-existing dependency changes.
  Run `cargo fmt --all` before the final commit and include the required
  co-author trailer. Include any uncommitted Scout memories with the commit
  and push them with the branch.
  Use `pr-open`; link the handoff and #298 and state the agreed geometry scope.
  Use `Fixes #186` only when the agreed acceptance is verified. Do not merge
  without a separate user request.
