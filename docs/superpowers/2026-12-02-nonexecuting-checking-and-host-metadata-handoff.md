# Nonexecuting checking and host metadata handoff

This handoff records the #239/#274 implementation for the coordinating reviewer.
The [approved design](specs/2026-12-02-nonexecuting-checking-and-host-metadata-design.md)
defines its acceptance boundaries. Implementation work continues on
`issues/239-274`; no issue closure, pull request publication, or merge is implied.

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

The coordinating controller owns independent scoped review and the final broad
branch review. Both remain pending; this implementation does not substitute a
second reviewer, Talos run, or integration decision.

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
