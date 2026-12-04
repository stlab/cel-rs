# Nonexecuting checking and host metadata implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give Adam's source-only and module-aware editor paths structural
diagnostic parity and host-exported application metadata without executing host
code, closing #239 and #274.

**Architecture:** Factor data-only checking metadata out of executable type and
operation registrations. Reuse the existing static expression checker and
extract the runtime's guard graph analysis for symbolic checking. Export one
versioned effective environment and load it through explicit editor snapshots.

**Tech stack:** Rust 2024, the existing CEL/Adam parsers and registries,
`serde`/`serde_json`, `lsp-server`/`lsp-types`, TypeScript, and VS Code's existing
configuration, watcher, and language-client APIs.

**Spec:** [Approved design](../specs/2026-12-02-nonexecuting-checking-and-host-metadata-design.md).

## Global constraints

- The application explicitly invokes the export API from its registration setup.
- The editor never runs that setup, launches an export command, or loads a native library.
- It does not add a second, LSP-specific type system.
- The artifact describes the host's whole checking environment, including its installed libraries.
- Export assigns catalog-local nominal IDs, not serialized `TypeId`s.
- Existing callback-only runtime scope APIs retain their executing semantics.
- There is one effective checking environment per server session, not a merge order across manifests.
- With no application metadata configured, retain the bundled environment and report unavailable metadata explicitly.
- Configured application metadata in a multi-root workspace is an explicit error.
- The application owns the revision policy and regenerates the artifact whenever its checking contract changes.
- Preserve strict Wirth LL(1), singleton-tuple comma rules, and one-token parser cursors.
- Use contract-derived tests, adjacent declaration contracts, and checked signed arithmetic.
- Do not add or run installed-package consumption tests.
- Work only in `.claude/worktrees/issue-239-274`, branch `issues/239-274`.

## Review focus

- Two unrelated leaves or environment revisions must not unify because catalog-local IDs coincide; Task 1 tests identity isolation.
- A closure parameter, field label, or requirement label must not create a false graph dependency; Task 3 tests lexical ownership.
- A failed refresh must not certify sources using stale metadata or lose URI ownership; Task 5 tests failure and recovery.
- A host that omits an otherwise bundled library must not acquire it through editor fallback; Tasks 4 and 5 test authoritative replacement.
- A metadata file created after a failed canonical-path read must trigger recovery without executing an exporter; Task 5 tests watcher dependencies and startup/disposal races.

## File responsibilities and interfaces

New paths in this plan are intended deliverables, not claims about existing code.

| Area | Files | Responsibility |
| --- | --- | --- |
| CEL checking | `cel-parser/src/checking.rs`, `cel-parser/src/ty.rs`, `cel-parser/src/type_expr.rs`, `cel-parser/src/registered_ops.rs`, `cel-parser/src/op_table.rs`, `cel-parser/src/lib.rs` | Data-only type/signature environment, runtime projection, and the existing static checker |
| Guard graph | `adam-rs/src/dependency.rs`, `adam-rs/src/sheet/dependency.rs`, `adam-rs/src/lib.rs` | Shared owning graph, SCC/path/depth analysis, and Sheet adaptation |
| Adam checking | `adam-lang/src/checking.rs`, `adam-lang/src/typecheck.rs`, `adam-lang/src/module/analysis.rs`, `adam-lang/src/module/checking.rs`, `adam-lang/src/module.rs`, `adam-lang/src/type_registry.rs`, `adam-lang/src/lib.rs` | Metadata projection, callback-free checking, symbolic component expansion, and structural diagnostics |
| Artifact | `adam-lang/src/checking/metadata.rs`, relevant `Cargo.toml` files, `Cargo.lock` | Versioned JSON envelope and validated import/export |
| LSP | `adam-lsp/src/environment.rs`, `adam-lsp/src/diagnostics.rs`, `adam-lsp/src/modules.rs`, `adam-lsp/src/dispatch.rs`, `adam-lsp/src/lib.rs` | Session environment, complete wire snapshots, diagnostics and republishing |
| Extension | `editors/vscode-adam-lang/src/environment.ts`, `src/extension.ts`, `src/moduleSources.ts`, `package.json` under the same extension | Explicit path loading, identity settings, refresh ownership, and event dependencies |
| Example and documentation | `adam-lang/examples/export_environment.rs`, `adam-lang/examples/support/application_environment.rs`, `adam-lang/examples/application_metadata.adm2`, `adam-lsp/README.md`, `editors/vscode-adam-lang/README.md`, dated handoff | Reusable host fixture, explicit export workflow, boundaries and delivery evidence |

Use the existing test files where they already cover the changed public contract.
Create the named focused test files below for new integration boundaries.
Do not restructure unrelated modules.

### Task 1: Share data-only CEL checking metadata

**Depends on:** none.

**Files:** CEL checking files above; `cel-parser/tests/checking_environment.rs`;
existing registered-operation, record, range, closure, and container tests.

**Interfaces produced:**

- `cel_parser::checking::CheckingEnvironment`: owns validated nominal identities,
  aliases, capabilities, record/function/operation descriptions, and indexes.
  Imported instances contain no executable descriptors or callbacks.
- `CheckingDescription`: an owned serializable description of that environment.
  Its nominal IDs are local wire references, not cross-environment equality.
- `CheckingEnvironment::from_description(description: CheckingDescription) -> Result<Self, MetadataError>`.
- `CheckingEnvironment::description(&self) -> &CheckingDescription`.
- `CheckingBuilder::new() -> Self`, seeded with language builtins.
- `CheckingBuilder::register_type(&mut self, name: &str, leaf: &ResolvedLeafType, default_available: bool) -> Result<(), MetadataError>`.
- `CheckingBuilder::register_range(&mut self, range: &ResolvedLeafType, element: &ResolvedLeafType) -> Result<(), MetadataError>`.
- `CheckingBuilder::register_lookup(&mut self, lookup: &OpLookup) -> Result<(), MetadataError>`.
- `CheckingBuilder::finish(self) -> Result<CheckingEnvironment, MetadataError>`.
- `MetadataAvailability::{Complete, Unavailable}`.
- `CheckingReport<T> { value: T, diagnostics: Vec<ParseError>, incomplete: Vec<ParseError> }`.
- `check_expr_with_environment(expr: &Expr, resolve_ident: &dyn Fn(&str) -> Option<Ty>, environment: &CheckingEnvironment, availability: MetadataAvailability) -> CheckingReport<Ty>`.

`Ty` remains the single static type algebra. Refactor its registered-leaf
representation to retain data-only nominal identity, diagnostic names, and
capabilities. Environment ownership distinguishes identities across catalogs.
Keep executable descriptors in the host-side projection/binding layer.
Existing runtime-oriented checking entry points adapt to this implementation;
do not preserve a copied implementation or invent runtime placeholder types.
Project an environment once at a public checking boundary; recursive expression
visits borrow it rather than rebuilding registry snapshots.

- [ ] **Step 1: Add contract tests.** In `checking_environment.rs`, add:
  `nominal_aliases_unify_but_distinct_leaves_and_catalogs_do_not`,
  `registered_records_members_and_function_aliases_keep_complete_shapes`,
  `unknown_metadata_is_incomplete_but_authoritative_unknowns_are_errors`, and
  `projection_does_not_invoke_emitters_and_rejects_callback_only_scopes`.
  Assert alias equality within one environment, inequality for unrelated leaves
  and independently owned catalogs, receiver-first dispatch, nested
  arrays/tuples/callables, and untouched callback counters.
- [ ] **Step 2: Run `cargo test -p cel-parser --test checking_environment`.**
  Record the missing-API or behavioral RED result.
- [ ] **Step 3: Implement the interfaces and refactor `ty.rs` to use them.**
  Derive metadata from retained registration descriptors. Preserve builtin,
  cast, range, closure, and overload semantics. `Some(Ty::Any)` represents a
  declared but unresolved value; `None` means no lexical declaration, allowing
  the environment to resolve a function or report missing metadata. Validate
  descriptions before constructing an environment.
- [ ] **Step 4: Run `cargo test -p cel-parser` and
  `cargo clippy -p cel-parser --all-targets -- -D warnings`.** Require existing
  expression regressions and the new tests to pass. Check public checker
  callers against the changed type representation.
- [ ] **Step 5: Format, inspect the diff, and commit the Task 1 deliverable.**

### Task 2: Share value-free guard dependency analysis

**Depends on:** none; it can be reviewed independently of Task 1.

**Files:** guard graph files above; focused unit tests in
`adam-rs/src/dependency.rs`; existing Sheet dependency tests.

**Interfaces produced in `adam_rs::dependency`:**

- `DependencyGraph<C, R>::new(cells: impl IntoIterator<Item = C>) -> Self`.
- `DependencyGraph::add_method(&mut self, relationship: R, inputs: &[C], outputs: &[C])`.
- `DependencyGraph::add_guard(&mut self, input: C, governed: C)`.
- `DependencyGraph::analyze(&self) -> Result<DependencyOrder<C>, DependencyPath<C, R>>`.
- `DependencyOrder::guard_depth(&self, cell: C) -> usize`.
- `DependencyPath<C, R>` exposes ordered `cells` and `hops`;
  `DependencyHop<R>::Method(R)` and `DependencyHop::Guard` retain provenance.

Use copied, hashable/equatable cell and relationship keys; graph insertion
requires keys owned by that graph. Document and debug-assert the trusted-code
preconditions. Validate untrusted imported references before reaching this API.
Retain the existing expected O(V + E) SCC/path analysis and deterministic guard
insertion order. The Sheet adapter still owns conditional batches, constant
frontiers, cache invalidation, and runtime `ErrorSite` conversion.

- [ ] **Step 1: Add `value_free_guard_graph_preserves_cycle_rules_and_paths`.**
  Assert an ordinary bidirectional method cycle is legal; adding a guard that
  closes a cycle returns its ordered governed-to-guard path; self-guards fail;
  empty and independent graphs pass. Include read/write-overlap exclusion,
  disconnected nodes, repeated edges, and constant producers.
- [ ] **Step 2: Run `cargo test -p adam-rs value_free_guard_graph` for RED.**
- [ ] **Step 3: Extract the existing graph/SCC/path/depth implementation and adapt
  `Sheet` to it.** Do not reimplement Tarjan or change guard selection order.
  Keep `check_relationship_edges` authoritative for relationship structure.
- [ ] **Step 4: Run `cargo test -p adam-rs` and
  `cargo clippy -p adam-rs --all-targets -- -D warnings`.**
  Existing guard schedules, conditional chains, runtime errors, and propagation
  tests must retain their results.
- [ ] **Step 5: Format, inspect the diff, and commit the Task 2 deliverable.**

### Task 3: Check Adam structure without executable lowering

**Depends on:** Tasks 1 and 2.

**Files:** Adam checking files above; `adam-lsp/src/diagnostics.rs`;
`adam-lang/tests/nonexecuting_checking.rs`,
`adam-lang/tests/module_analysis.rs`, `adam-lsp/tests/modules.rs`, existing
diagnostics and registered-checking tests.

**Interfaces consumed:** Task 1 environment/report types and checker; Task 2 graph.

**Interfaces produced in `adam_lang`:**

- `checking_environment(types: &TypeRegistry, lookup: &OpLookup) -> Result<CheckingEnvironment, MetadataError>`.
- `check_sheet_with_environment(sheet: &ast::Sheet, environment: &CheckingEnvironment, availability: MetadataAvailability) -> CheckingReport<()>`.
- `check_module_with_environment(module: &ModulePath, modules: &ModuleSet, environment: &CheckingEnvironment, availability: MetadataAvailability) -> ModuleCheckingReport`.
- `ModuleCheckingReport { diagnostics: Vec<ModuleDiagnostic>, incomplete: Vec<ModuleDiagnostic> }`.

Existing `check_sheet` and `check_module` project runtime registrations and call
this path without invoking user callbacks. Projection failures become explicit
diagnostics. Runtime compilation retains its executable backend, callback-only
scope behavior, canonical frames, and shared structural predicates. Separate
static analysis from `compile_expr`; do not implement static checking by
compiling a segment and declining to call it.

- [ ] **Step 1: Add `guard_cycles_are_reported_without_execution` for the
  reproduced conditional and a dependent filter.** Assert runtime rejection,
  nonempty static diagnostics, authored governed-cell ranges, and related cycle
  sites. Repeat through configured imported components in `adam-lsp/tests/modules.rs`.
- [ ] **Step 2: Add `symbolic_component_aliases_and_lexical_dependencies_are_exact`.**
  Assert source-specialized methods use runtime pruning rules; repeated component
  uses have disjoint private cells; labels, record keys, and shadowed closure
  parameters do not create dependencies. Cover inactive/default branches,
  valid independent guards, and ordinary legal relationship cycles.
- [ ] **Step 3: Add `checking_never_invokes_application_callbacks`.**
  Use fixture counters for defaults, initializers, operation/record emitters,
  methods, filters, requirements, match keys, and native factories. After both
  checking paths, assert every counter is zero. Retain independent errors when
  an earlier prerequisite prevents checking another body.
- [ ] **Step 4: Run `cargo test -p adam-lang --test nonexecuting_checking` and
  the new LSP regressions for RED.**
- [ ] **Step 5: Implement data-only Adam analysis and symbolic component
  expansion using existing resolution and source-specialization contracts.**
  Retain owning source/use-site labels. Connect simple-sheet and module-aware
  LSP paths, projecting incomplete findings visibly rather than discarding them.
  Do not perform whole-graph solvability planning or evaluate match keys.
- [ ] **Step 6: Run `cargo test -p adam-lang -p adam-lsp`, build `adam-lsp`, and
  repeat the protocol reproduction.** Require the same formerly silent source
  to publish a cycle diagnostic. Run Clippy on both crates with `--all-targets
  -- -D warnings`.
- [ ] **Step 7: Format, inspect the diff, and commit the Task 3 deliverable.**

### Task 4: Export and validate application checking artifacts

**Depends on:** Tasks 1 and 3.

**Files:** artifact files above; `adam-lang/tests/checking_metadata.rs`;
example files from the responsibility table; `adam-lsp/tests/application_metadata.rs`.

**Interfaces produced in `adam_lang::checking::metadata`:**

- `EnvironmentIdentity { application: String, revision: String }`.
- `export_checking_metadata(types: &TypeRegistry, lookup: &OpLookup, identity: &EnvironmentIdentity) -> Result<String, MetadataError>`.
- `import_checking_metadata(text: &str, expected: &EnvironmentIdentity) -> Result<CheckingEnvironment, MetadataError>`.

Use JSON fields `schemaVersion: 1`,
`checkerContract: "cel-adam-checking/1"`, `application: { id, revision }`,
and `environment` holding the Task 1 description. Serialize its shapes with an
explicit `kind` tag, never Rust debug strings. The description includes ordered
leaf IDs, source aliases, capability facts, function identities, records, and
operation signatures. `Any` is not a valid complete exported shape.
The artifact header's `application.id` corresponds to
`EnvironmentIdentity.application`; the LSP's `expected` object uses the public
identity field names. Project effective alias/default capabilities according to
the registry's selected entry, not by combining the capabilities of all aliases.

- [ ] **Step 1: Add `runtime_export_and_import_preserve_host_contracts`.**
  Share real host registration fixtures with the example. Exercise records,
  members, two representation-identical nominal leaves, aliases, a concrete
  generic leaf, nested arrays/tuples/callables, and default/range facts.
  Compare runtime accepted/rejected sources with imported-environment checking;
  compare unchanged exports byte-for-byte; verify counters remain untouched.
- [ ] **Step 2: Add `metadata_validation_rejects_unusable_artifacts`.**
  Assert errors for malformed/overdeep JSON, structural type cycles, missing
  IDs, invalid generic aliases, duplicate operands differing only in result,
  incompatible schema/checker contract, empty/wrong application identity,
  stale revision, impossible capability combinations, and callback-only scopes.
  Assert the error identifies the field/category and corrective action.
- [ ] **Step 3: Add `application_environment_does_not_gain_bundled_libraries`.**
  Export a host without Euclid or `cel-std`; assert imported checking cannot use
  their constructors or operations, while a host that installs them can.
- [ ] **Step 4: Run `cargo test -p adam-lang --test checking_metadata` for RED.**
- [ ] **Step 5: Add serialization dependencies through Cargo, implement the
  versioned envelope, and reuse Task 1 validation and Task 3 projection.**
  Add the example's explicit export command and model. Keep file replacement
  policy application-owned; document saved artifacts and revision updates.
- [ ] **Step 6: Run `cargo test -p adam-lang -p adam-lsp` and the example from
  source.** Verify its output imports with its pinned identity and checks its
  model. Do not install a package or add a downstream consumption project.
- [ ] **Step 7: Format, inspect the diff, and commit the Task 4 deliverable.**

### Task 5: Load and refresh metadata through the editor

**Depends on:** Tasks 3 and 4.

**Files:** LSP, extension, example, and documentation files above;
`editors/vscode-adam-lang/test/environment.test.ts`,
existing extension/module-source tests, `adam-lsp/tests/application_metadata.rs`,
and `docs/superpowers/2026-12-02-nonexecuting-checking-and-host-metadata-handoff.md`.

**Configuration and wire interfaces:**

- `adam-lang.environment` is `null` by default, or
  `{ "path": ".adam/environment.json", "application": "example-app", "revision": "1" }`.
- The complete client snapshot contains existing `moduleSources` or
  `moduleSourcesError`, plus `checkingEnvironment`.
- `checkingEnvironment` is `null` for bundled checking, or
  `{ "uri": "file:///PROJECT/.adam/environment.json", "text": "...", "expected": { "application": "example-app", "revision": "1" } }`.
- An environment loading failure uses `checkingEnvironmentError: "actionable message"`
  instead of `checkingEnvironment`. Supplying both is invalid.
- Only initialization permits absent choices. Refreshes must specify both source
  and environment choices. Preserve last valid ownership on rejected snapshots.
- `adam_lsp::environment::CheckingEnvironmentState` owns the session's imported
  environment or visible failure. Existing module grouping and URI publication
  use it for registered modules and unregistered open documents alike.
- `EnvironmentLoader` in `src/environment.ts` exposes `load()` and
  `isDependencyUri(uri: string): boolean`. Reuse the existing serialized refresh
  mechanism to send one source/environment snapshot; do not create two racing
  configuration senders.

- [ ] **Step 1: Add server tests for initialize/change/fail/recover/remove.**
  Assert custom host models check cleanly with matching metadata; missing metadata
  is explicitly incomplete; wrong revisions block certification; syntax and
  independent errors remain visible; every dependent/removed URI is republished.
  Assert application mode does not merge bundled libraries and unrelated or
  partial refreshes cannot silently remove source or environment state.
- [ ] **Step 2: Add extension loader/lifecycle tests.** Cover configuration
  precedence, UTF-8 failure, absolute/escaping paths, symlink containment,
  missing/deleted/recreated artifacts, canonical-target changes, saved metadata
  changes, metadata-independent source refresh, and multi-root rejection.
  Verify no command/process API is invoked and disposed or superseded refreshes
  cannot publish an obsolete snapshot.
- [ ] **Step 3: Run `cargo test -p adam-lsp --test application_metadata` and
  extension `npm test` for RED.** Restore Node dependencies with `npm ci` only
  after a missing-dependency failure.
- [ ] **Step 4: Implement explicit metadata configuration, the server state,
  pure loader decisions, and watcher integration.** Follow the existing
  containment and error-channel patterns. Missing metadata is incomplete, not
  an invented application type error; authoritative metadata uses normal unknown
  name/type/overload diagnostics.
- [ ] **Step 5: Document and test the complete host workflow and boundaries.**
  Include registration, explicit export, pinned configuration, reload, identity
  mismatch recovery, unsupported scopes, single-project sessions, runtime-only
  checks, and the host-owned freshness obligation. Update public contracts and
  the dated handoff. Track separately deferred multi-root application sessions
  with a linked issue rather than leaving only a handoff note.
- [ ] **Step 6: Run the full repository gate below and extension compile/tests.**
  Retain command exits, complete logs, warning review, and exact-head evidence.
  Fix task-related failures; report unrelated blockers instead of certifying them.
- [ ] **Step 7: Format, review the final diff, and commit the Task 5 deliverable.**
  Update the handoff with actual results and issue boundaries.

## Full validation gate

Run from the worktree root unless a different directory is shown:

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
cargo build -p adam-lsp
```

From `editors/vscode-adam-lang`, run:

```bash
npm run compile
npm test
```

Require zero compiler warnings except Cargo's documented macOS
`block v0.1.6` future-incompatibility notice. Check actual test counts and failures.
Run `cargo fmt --all` before each commit and include the required Copilot trailer.
Before any PR publication, follow `pr-open`, including its exact-head local
Talos review and verified GitHub publication. Do not merge without a separate
user request.

## PR #310 repair plan

The approved design's "PR #310 repair addendum" governs this extension.
The initial Talos review of `d69630a` accepted five findings. This plan repairs
them without a resource-limit acceptance boundary.

### Repair constraints and review focus

Keep callback-free checking, source-specialization predicates, nominal identity,
private-cell isolation, and runtime-only solvability unchanged. Do not change
syntax, metadata schema, or extension configuration. Use the existing isolated
`issues/239-274` worktree and harness-default subagent model settings.

Pin these failure classes with contract-derived tests:

- Shared nonempty DAGs must not multiply work by expanded occurrence count.
- Outer conditionals must retain dependencies on deeply nested private writes.
- Formal aliases and source flags must not share incompatible specializations.
- Registered ordinary `()` calls must match executable dispatch precedence.
- Unresolved annotation leaves must not erase known sibling/consumer errors.

### Task 6: Repair composition with reusable structural summaries

**Files:**
- Modify: `adam-lang/src/module/checking.rs`.
- Create: `adam-lang/src/module/checking/structure.rs`.
- Modify if projection support is needed: `adam-rs/src/dependency.rs`.
- Test: `adam-lang/tests/nonexecuting_checking.rs`,
  `adam-lang/tests/module_analysis.rs`, and `adam-lsp/tests/modules.rs`.

**Interfaces:**
- Consume the existing private `Plan`, `Body`, `Kind`, and `Method` facts.
- Preserve `validate_plans(plans: &mut [Plan<'_>], report: &mut ModuleCheckingReport)`
  at existing call sites.
- Preserve the unresolved-source local-check path's
  `validate_graph(id: usize, plans: &[Plan<'_>], report: &mut ModuleCheckingReport)`
  behavior by routing it through the same summary builder.
- Keep summary/cache/witness representation private. The implementer chooses its
  exact types; public `check_module*` and report interfaces do not change.

- [ ] Add failing public-contract regressions for a depth-30 doubling DAG with
  a nonempty private-cell leaf and a formal-only method leaf. Assert complete
  acceptance, then add a definite invalid guard case to prevent a skipped-check
  implementation from passing.
- [ ] Run the new focused tests with `cargo test -p adam-lang --test
  nonexecuting_checking <test_name>` against the old implementation. For a stall,
  use a bounded subprocess, terminate only its exact PID, and retain the timeout
  evidence; do not hang the test runner indefinitely.
- [ ] Replace occurrence expansion with iterative cached specialization
  summaries. Preserve ordinary and guard-bearing boundary reachability, internal
  failures, synthetic write entries, source pruning, and compact provenance as
  the approved design specifies. Put graph-composition code in `structure.rs`.
- [ ] Add focused cases for cross-use/private identity, nested private writes
  under outer conditionals, specialization changes, read/write overlap, legal
  ordinary cycles, illegal guard cycles, native includes, and deterministic
  representative source/use labels. Reuse existing cases where they already
  assert these contracts.
- [ ] Run `cargo test -p adam-rs -p adam-lang -p adam-lsp`, inspect all exits and
  warnings, and run focused Clippy on changed crates. Record RED/GREEN evidence.
- [ ] Format, self-review the scoped diff, and commit. Run a fresh scoped review
  against the approved addendum before advancing; repair in-scope findings.

### Task 7: Restore call and partial-annotation semantics

**Files:**
- Modify: `cel-parser/src/ty.rs`, `cel-parser/src/checking.rs`.
- Test: `cel-parser/tests/checking_environment.rs`,
  `adam-lang/tests/nonexecuting_checking.rs`,
  `adam-lang/tests/checking_metadata.rs`,
  `adam-lsp/tests/application_metadata.rs`.

**Interfaces:**
- Keep the existing public environment/checking APIs. Add partial annotation
  resolution inside checking, without weakening strict concrete-type resolution.
- Consult retained operation signatures with `"()"` and callee-first operands,
  following executable registered/function-marker/closure dispatch precedence.
- Return partially known tuple/array/callable types with leaf-local findings;
  preserve availability/error classification through existing reports.

- [ ] Add a host `Functor` regression registering `functor: () -> Functor` and
  `(): (Functor, i32) -> i32`. Assert runtime acceptance and matching sheet,
  module, and exported/imported-environment results. Add wrong-operand rejection
  and existing function-marker/closure precedence cases.
- [ ] Add tuple, nested array, and callable annotations with unresolved leaves.
  Assert definite sibling/consumer errors survive in authoritative and
  unavailable modes, with unresolved leaves classified appropriately.
- [ ] Run the selected new tests for RED using the repository's Cargo selectors;
  verify behavioral assertion failures rather than compilation failures.
- [ ] Implement registered-call dispatch and partial annotation shape retention,
  keeping one static checker and accumulating independent diagnostics.
- [ ] Rerun the same tests for GREEN, then run `cargo test -p cel-parser -p
  adam-lang -p adam-lsp` and focused Clippy. Record actual test counts and exits.
- [ ] Format, self-review, commit, and obtain a fresh scoped review. Fix findings
  in the same scope before advancing.

### Task 8: Correct documentation and publish the repaired snapshot

**Files:**
- Modify: `adam-lsp/README.md`.
- Modify: the tracked `.scout/memory/` page named
  `module-checking-selects-registered-source-identity-and-checks-the-whole-collection.md`.
- Update: this plan, the approved design if implementation details require
  clarification, and the dated handoff.

**Interfaces:**
- Document actual `OpLookup::register_record(RecordSchema)`.
- Describe callback-free expression/structural checking, summary complexity,
  representative diagnostics, and unchanged runtime solvability boundaries.

- [ ] Verify and correct the README API name and tracked knowledge claims and
  source anchors against the repaired implementation.
- [ ] Update the handoff with all five dispositions, design approval,
  specialization/work dimensions, diagnostic deduplication, and actual test
  evidence. Include any uncommitted Scout memory changes in the commit.
- [ ] Run every command in "Full validation gate" and both extension commands,
  preserving outputs and warning review. Format before committing.
- [ ] Commit and verify a clean unchanged head. Push under the existing
  authorization, reply to repaired findings, and resolve their review threads.
- [ ] Run the required complete local Talos persona/challenge review at the
  pushed head against actual `main`. Publish and fetch back its review and
  inline anchors. Repair any new verified in-scope findings; do not substitute
  previous reviews or hosted bots.
- [ ] Reconcile all Doing IDs. Keep the parent open until every repair,
  validation, handoff, and publication deliverable is verified.
