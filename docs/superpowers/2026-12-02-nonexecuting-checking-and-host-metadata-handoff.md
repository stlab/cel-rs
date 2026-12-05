# Nonexecuting checking and host metadata handoff

This handoff records the #239/#274 implementation for the coordinating reviewer.
The [approved design](specs/2026-12-02-nonexecuting-checking-and-host-metadata-design.md)
defines its acceptance boundaries. The implementation and approved repair
extension live on `issues/239-274` in
[PR #310](https://github.com/stlab/cel-rs/pull/310). The PR records the latest
pushed SHA, full-gate results, and published review status. Nothing here
authorizes a merge or implies issue closure.

## Recovery diagnostic classification checkpoint

The full-diff Talos review of `ceef33f` accepted one HIGH finding after
independent protocol probes: syntax recovery promoted unavailable application
facts from incomplete-checking warnings to definite errors in loose and
registered sources. Repair `b8239e8` shares the existing normalization across
clean and recovered module reports. Definite syntax and semantic errors retain
their severity; authoritative metadata still rejects unknown types.

Two regression tests fail before the repair and pass afterward. Their controls
cover complete and unavailable metadata, clean and recovered sources, unresolved
imports, independent errors, and existing incomplete-checking prefixes. The
affected-package gate passes 73 tests, Clippy, strict docs, and formatting.
The controller's complete two-file scoped review approves the repair with no
findings. PR #310 records the subsequent full gate, thread disposition, and
fresh whole-PR review; these scoped results do not replace those checks.

## Identity and storage parity checkpoint

The full-diff Talos review of `4998db7` accepted two HIGH checker/compiler
parity findings. The maintainer approved identity-based type functions and a
separate Adam storage-registration boundary, then approved Tasks 9–11:

| Finding | Repair and scoped evidence |
| --- | --- |
| Aliased generic arguments check successfully but fail compilation | `164a753` introduces finite declarative type functions keyed by constructor and ordered recursive identities. `a4f8bb9` unifies executable descriptor facts, preserves repeated-registration facts, and rejects alias/zero-operand conflicts. Actual argument-consuming runtime, projected, and imported checks agree; the final affected-package gate passes 2,655 tests, Clippy, and strict docs. Independent task review and scoped repair re-review approve the result. |
| CEL range capabilities incorrectly authorize Adam storage | `5c6d990` projects actual registered leaves into `AdamCheckingEnvironment`, separate from the inner CEL catalog. Scalar, array, tuple, callable, partial-native, and unavailable-metadata cases preserve storage rules and independent errors. Explicit range registration and temporary-range controls remain legal. The affected-package gate passes 1,749 tests, build, Clippy, and strict docs; independent task review approves the result with no findings. |

These are scoped results, not a substitute for the complete clean-head gate or
the fresh published whole-PR review. PR #310 records their exact pushed-head
results and thread dispositions. Saved RED/GREEN logs and task/review reports
live in the plan workspace until the coordinator archives them.

The identity repair intentionally expands executable generic resolution:
after `register::<i32>("Integer")`, `RangeInclusive(Integer)` resolves to the
same nominal type as `RangeInclusive(i32)`. Explicit registered applications
replace display-name dispatch; this is not arbitrary Rust monomorphization.
Effective descriptors retain the registered clone/equality/debug adapters for
that identity. Native aliases and zero-operand functions cannot select different
results for the same source-resolvable name. `TypeRegistry::register`,
`register_no_default`, and `cel_euclid::register_adam_types` return errors for
conflicting registrations; callers must handle those results.

Hosts must regenerate artifacts with `schemaVersion: 2` and checker contract
`"cel-adam-checking/2"`. The required `environment` object contains `cel`
(including explicit `typeFunctions`) and sorted `cellTypes` references.
Older and intermediate layouts are rejected without a compatibility loader.
Application/revision pins and whole-snapshot replacement remain unchanged.

Adam checking APIs now take `AdamCheckingEnvironment`; CEL expression APIs
and native bindings explicitly use its inner `.cel()` catalog. Membership
comes from actual Adam registrations, not operation signatures, type-function
facts, or CEL capabilities. Missing authoritative membership is an error;
unavailable application membership remains incomplete. Membership does not
grant defaults or replace capability checks. No parser syntax, UI rendering,
exporter execution, or native-binding serialization was added.

## Repair checkpoint

The initial published Talos review of `d69630a` accepted five findings. The
maintainer approved reusable structural summaries instead of a checking-work
cap, then approved the detailed design addendum and repair plan:

| Finding | Repair and evidence |
| --- | --- |
| Exponential component expansion | `4922186` caches source-specialized structural summaries. Independent scoped review passes with no findings; 1,409 covering tests, Clippy, and strict docs pass. Separate private-cell and formal-only baseline probes time out; repaired depth-30 fixtures pass, including invalid guard cases. |
| Missing registered call operators | `5820077` follows runtime marker, ordinary `()`, then structural-callable precedence. Runtime/sheet/module/import parity and nonexecution regressions pass. |
| Lost partial annotation diagnostics | `5820077` retains compound shapes and known siblings, replacing only unresolved leaves with `Any`. Nested tuple/array/callable and consumer regressions preserve independent errors in complete and unavailable-metadata modes. |
| Invalid README API | The host guide names the actual `OpLookup::register_record` API. |
| Stale tracked checking knowledge | The module-checking knowledge page describes callback-free checking, static guard independence, summary composition, and current source anchors. |

Task 7's independent scoped review passes with no findings; its final covering
run passes 1,712 tests plus focused Clippy, strict docs, and formatting. These
are scoped repair results, not a claim that the full pre-push gate ran at those
commits. Require the complete documented gate and a published Talos review at
the repaired pushed head before treating publication as complete; consult
PR #310 for those exact-head results.

The fresh full-diff Talos review of `11f97a9` accepted four additional findings:
two independent guard-diagnostic omissions and two stale public contracts.
The following repair retains each recovered sheet's local structural plan and
known filter dependencies even when result typing is incomplete. Recovery
still does not compose unresolved component uses. Regression tests fail before
the repair and pass afterward: two Adam tests and one LSP test cover local
cycles, incomplete metadata, source ownership, and unresolved-composition
boundaries. The covering Adam/LSP run passes 816 tests, Clippy, and strict
Adam rustdoc. The Adam reference documents authoritative `check_sheet` metadata
and explicit unavailable mode; `Ty::Registered` documents ordinary call
operators and marker precedence. These scoped results do not replace the
required final exact-head full gate and published review recorded on PR #310.

Summaries preserve ordinary and guard-bearing reachability, private-cell
isolation, source pruning, and nested conditional write frontiers. Their costs
depend on distinct specializations, boundary size, and compact local graphs,
not the number of expanded occurrences. Supported binding APIs reject aliased
actuals. Shared witness structure gives deterministic representative authored
and invocation labels without expanding repeated paths or diagnostic copies.
The shared runtime graph keeps its deterministic shortest-path behavior;
composed diagnostics need not reproduce the expanded graph's shortest path or
diagnostic multiplicity.

The remaining sections preserve the original implementation and validation
history; their earlier completion statements describe their named snapshots.

## Original implementation review

The whole-branch review covered all 61 changed paths through `e3346b5` and
identified I1, I2, and M1, described in the final repair section. Commit
`788d044018c87d71dd83dfc396c3d532d16df8d9` repairs all three. The scoped
re-review inspected all 11 repair paths and verified every finding addressed,
with no new findings. No review finding remains open.

Final validation records 3,625 passing workspace tests, one intentional
subprocess-helper ignore, and 625 passing doctests included in that run.
Workspace build, changed-crate/workspace Clippy, strict docs, and formatting
pass. The unchanged specialized desktop checks and extension compile/53-test
results retain the applicability described in the final repair section.
Indexed transitive impact and affected-test certification remain unknown;
source/diff review and executed repository checks support this result.

The maintainer subsequently chose PR publication. The repair checkpoint above
supersedes this snapshot's integration status and its statement that no finding
remained open.

## Completed scope

Tasks 1–4 supply the shared callback-free semantic catalog, structural checking,
explicit native catalog bindings, validated metadata import/export, and host
example. Their final scoped reviews have no open findings.

Task 5 connects that substrate to the server and editor:

- `CheckingEnvironmentState` owns one effective environment for registered
  modules and unregistered open documents.
- Imported metadata replaces bundled optional libraries. Without configured
  metadata, bundled checking marks unavailable application facts incomplete.
- Failed imports discard stale certification, retain source ownership, and
  preserve syntax and independently decidable diagnostics. Their fallback uses
  builtin facts only, not guessed optional-library registrations. Saved revisions
  for unchanged path/URI owners continue refreshing while metadata is unavailable;
  ownership additions/removals await a valid environment choice.
- Initialization permits absent choices. Refreshes require exclusive, fully
  specified source and environment channels, including explicit removal.
  Rejected/partial snapshots cannot remove the last valid source owners.
- The extension uses effective folder-scoped configuration, strict UTF-8,
  workspace-contained lexical/canonical paths, and the existing path recovery
  mechanism. Missing files, deletion/recreation, retargeting, saved content,
  configuration, and source events share one serialized snapshot sender.
- Disposal and supersession suppress obsolete load results/errors. Startup
  rechecks saved state after client startup before relying on event delivery.
- Server transport, callback-counted host parity, loader, event, and lifecycle
  tests cover these contracts. The [server guide](../../adam-lsp/README.md)
  documents explicit registration/export, pinned configuration, recovery, wire
  snapshots, and trust boundaries.

The editor never launches an exporter, initializes an application, or loads a
native library. The server consumes text snapshots only. No grammar, executing
compiler, native host binding serialization, or UI rendering changes occur.

## Deliberately deferred

Application metadata requires a single project folder. Per-folder application
sessions in multi-root workspaces are tracked in
[issue #308](https://github.com/stlab/cel-rs/issues/308), created after searching
existing open and closed issues. Bundled source-only multi-root behavior remains
unchanged; configured application metadata reports an explicit unsupported error.

Static success doesn't prove model solvability, runtime value-dependent checks,
application callback success, or every construction-time failure. Native
bindings remain explicit and host-owned. The host must regenerate metadata and
update its contract revision when registrations change; an offline editor
cannot detect an unexported change under an unchanged revision.

## Validation results

Implementation commit:
`3fe5ce5acc63c35d1cc99deec39c6e781bab5acb`.
The initial full gate ran against that exact, clean committed HEAD. The final
compatibility cleanup adds only an expected-empty-array type annotation in
`cel-euclid`'s existing test. That checkpoint preserves editor/server inputs and
reruns the previously blocked checks with the annotation. The subsequent
editor-only I1 repair and its validation are recorded next; Rust inputs remain
unchanged.

Focused RED/GREEN evidence and complete command logs live in the local plan
workspace, `.superpowers/sdd/2026-12-02-nonexecuting-checking-and-host-metadata/`.
The detailed `task-5-report.md`, `task-5-gate-results.json`, and
`task-5-resumed-results.json` retain commands, exits, counts, and warning review.

The combined required gate evidence records these final results:

| Command | Exit | Result |
| --- | --- | --- |
| `cargo fmt --all --check` | 0 | Formatted. |
| `cargo build --workspace` | 0 | Built. |
| `cargo test --workspace` | 0 | Final rerun: 3,615 passed, zero failed, one intentionally ignored subprocess helper. |
| `cargo test --doc --workspace` | 0 | 624 passed; no failures or ignored tests. |
| `cargo clippy --workspace --exclude begin --all-targets -- -D warnings` | 0 | Final rerun passed. |
| `cargo clippy -p begin --no-default-features --all-targets -- -D warnings` | 0 | Passed. |
| `cargo clippy -p begin --all-targets -- -D warnings` | 0 | Passed. |
| `cargo clippy -p ez-adam --no-default-features --all-targets -- -D warnings` | 0 | Passed. |
| `cargo clippy -p ez-adam --all-targets -- -D warnings` | 0 | Passed. |
| `RUSTDOCFLAGS="-D warnings" cargo doc --lib --no-deps --workspace` | 0 | No rustdoc warnings. |
| `cargo build -p adam-lsp` | 0 | Built. |
| Extension `npm run compile` | 0 | Compiled. |
| Extension `npm test` | 0 | I1 repair rerun: 53 passed; no failures or skipped tests. |

The initial workspace test and clippy runs failed with E0282/E0283 in
`cel-euclid/src/records.rs:180`. The existing assertion's empty expected array
was ambiguous after Serde JSON supplied an additional
`f64: PartialEq<Value>` implementation. The first handoff classified the failure
as unrelated because the file and dependency manifests were unchanged from the
Task 5 base. That causality claim was incorrect for the whole branch.

History against fork base `349193704dcb0b4bd56a8b16a46ac44b0fc28499`
shows that Task 4 commit `6bed8024f978770edde0aa508c2e2ee1757fa84f`
adds the production `adam-lang -> serde_json` dependency. The optional Adam
integration exposes that dependency through `cel-euclid -> adam-lang`.
`task-5-dependency-history.log` retains the exact manifest diff, introducing
commit, and dependency tree. An unchanged test source did not establish that the
failure was unrelated.

The authorized compatibility cleanup annotates only the expected empty array
as `[f64; 0]`; it preserves the empty-case assertion and all other tests.
The retained RED reproduction, `cargo test -p cel-euclid --features adam --lib`,
exits 101 before the fix. Its final GREEN rerun passes all eight tests, and the
full workspace test and all-target clippy reruns both exit 0.

Earlier, explicitly non-certifying diagnostic coverage excluded the failure:
`cargo test --workspace --exclude cel-euclid` passes 3,527 tests with one
intentionally ignored subprocess helper, and workspace clippy excluding both
`begin` and `cel-euclid` passes. These commands did not replace the required gate;
the final reruns use no exclusions beyond the required clippy command's existing
`--exclude begin`.
The focused `adam-lsp` suite passes 63 unit/integration/doc tests, including all
nine application-metadata tests.

Successful gate commands emit no compiler/rustdoc warnings apart from Cargo's
permitted macOS `block v0.1.6` future-incompatibility notice. The retained initial
failures also emit Cargo's secondary “build failed” warning. Dependency restore
reported existing npm deprecation/install notices and 11 audit vulnerabilities
(four moderate, seven high). Dependency manifests and lockfiles were not changed
to address them; successful validation is not dependency-security certification.

Task 5 implementation and the required validation are complete using the retained
and final rerun evidence. Doing entry `3fb73851def644b6b0fb18eba192b4c1`
is reconciled after committing the final cleanup and checking the clean tree.
The parent task remains open.

At this implementation checkpoint, independent scoped review and the final broad
branch review remained pending. The final status section records their completed
results; no Talos run or integration decision is implied.

## Task 5 scoped repair round 1

Important finding I1 identified that a bundled first folder concealed an
application configured only in another folder. The adapter now reads every
folder's effective environment choice, preserving explicit folder null overrides.
The shared configuration decision rejects a multi-root session if any effective
choice selects application metadata, before selecting or reading an artifact.
All-null bundled sessions remain supported; per-folder application sessions
remain deferred to [issue #308](https://github.com/stlab/cel-rs/issues/308).

Regressions exercise genuinely distinct folder settings in both orders at
startup and refresh, including first-folder null, transitions to/from all-null,
and lower-scope application settings overridden by every folder. The actual
adapter regression fails before the repair: 51 passed, one failed. After the
repair, extension `npm run compile` and `npm test` exit 0; all 53 tests pass with
no failures, skipped tests, or warnings. `cargo fmt --all --check` and
`git diff --check` also exit 0.

The local `task-5-fix-1-red.log`, `task-5-fix-1-green.log`, and
`task-5-fix-1-results.json` retain complete outputs and command exits. This
TypeScript-only repair changes no Rust/full-gate inputs, so prior Rust validation
remains evidence rather than being rerun. The controller owns exact-diff scoped
re-review and final branch review.

## Consolidated final-review repair: I1, I2, and M1

The final review of `e3346b52a2062698fb95a5679aec07111c67911a`
identified two diagnostic-retention failures and one complexity-contract error.
One implementer addressed all three in this repair wave.

- Adam now uses the shared CEL checker's inferred partial result independently
  of expression validity and metadata completeness. Unknown logical operands and
  cast sources no longer erase their known Boolean result. Invalid operations
  still infer `Any`, so they do not invent contextual errors. Tuple, conditional,
  and requirement regressions retain independent errors and authored ranges.
- The public `check_recovered_source_with_environment` API checks recovered
  bodies with their genuine immutable source owner. It shares the existing
  unresolved-definition checker, leaves imports and component uses unresolved,
  and always reports incomplete composition. Source-only module diagnostics and
  rejected registered-source revisions use this fallback. They retain syntax
  errors, independent initializer errors, and surrounding document diagnostics
  without installing dummy modules or certifying composed structure.
- `CheckingBuilder::register_type` and `register_range` now account for retained
  type metadata, including alias entries and name bytes, plus incoming names.
  Their algorithms are unchanged.

The same partial-shape rule also retains the independently decidable array-versus-
scalar initializer mismatch when an array has an invalid element annotation.
The existing assertion now checks both errors; CEL's established array inference
semantics are unchanged. Existing recovery assertions now also check the required
incomplete warning.

The exact logical/cast and module-recovery regressions fail before the repairs.
Final validation records these results:

| Command | Exit | Result |
| --- | --- | --- |
| `cargo test -p cel-parser -p adam-lang -p adam-lsp` | 0 | 1,698 passed; zero failed or ignored. |
| `cargo clippy -p cel-parser -p adam-lang -p adam-lsp --all-targets -- -D warnings` | 0 | No warnings. |
| `RUSTDOCFLAGS="-D warnings" cargo doc --lib --no-deps --workspace` | 0 | No rustdoc warnings. |
| `cargo test --workspace` | 0 | 3,625 passed; zero failed; one intentional subprocess-helper ignore. Includes 625 passing doctests. |
| `cargo clippy --workspace --exclude begin --all-targets -- -D warnings` | 0 | Passed. |
| `cargo build --workspace` | 0 | Built. |
| `cargo fmt --all -- --check` and `git diff --check` | 0 | Passed. |

Only Cargo's previously permitted macOS `block v0.1.6` future-incompatibility
notice appears in workspace commands. No compiler or rustdoc warning remains.
The workspace test and workspace Clippy commands each ran once after the final
Rust changes stabilized.

The earlier full-gate and extension results remain history, not rerun claims.
The desktop application sources, feature/build configuration, manifests,
lockfiles, and extension files have no repair diff. Retain the four specialized
`begin`/`ez-adam` Clippy results from `task-5-gate-results.json`, and the extension
compile/53-test results from `task-5-fix-1-results.json`. Fresh workspace
build/test/Clippy cover the changed Rust dependency path; the workspace test also
executes all current doctests, so a separate doc-test-only rerun is unnecessary.
The in-memory LSP transport regression covers both bundled and authoritative
imported metadata, registered-source rejection, dependents, and loose documents.

The local plan workspace contains `final-fix-report.md`, complete RED/GREEN and
validation logs, exact tested input identities, and the self-reviewed repair
diff. Scout discovery verified the initial baseline; final repair review uses
native source/diff evidence. Final indexed impact and affected-test analyses
remain unknown.

Repair Doing ID: `ca1616764f8044ddac3cf196d78f5207`, linked to coordinating
session `39ba0da8-5339-49e3-b02b-2101775f4e22`. The report records its final
commit and completion checkpoint. The controller's single scoped final-fix
re-review subsequently verified I1, I2, and M1 addressed, with no new findings.
Publication and integration remain separate decisions.
