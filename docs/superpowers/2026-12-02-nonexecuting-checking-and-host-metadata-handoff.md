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

## Validation and blocker

Implementation commit:
`3fe5ce5acc63c35d1cc99deec39c6e781bab5acb`.
The full gate ran against that exact, clean committed HEAD. This handoff's
validation update changes documentation only; the implementation remains
identical to the tested commit.

Focused RED/GREEN evidence and complete command logs live in the local plan
workspace, `.superpowers/sdd/2026-12-02-nonexecuting-checking-and-host-metadata/`.
The detailed `task-5-report.md` and `task-5-gate-results.json` retain commands,
exits, counts, and warning review.

The required gate produced these results:

| Command | Exit | Result |
| --- | --- | --- |
| `cargo fmt --all --check` | 0 | Formatted. |
| `cargo build --workspace` | 0 | Built. |
| `cargo test --workspace` | 101 | Unchanged-base compilation blocker described next; no workspace test count certified. |
| `cargo test --doc --workspace` | 0 | 624 passed; no failures or ignored tests. |
| `cargo clippy --workspace --exclude begin --all-targets -- -D warnings` | 101 | Same unchanged-base blocker. |
| `cargo clippy -p begin --no-default-features --all-targets -- -D warnings` | 0 | Passed. |
| `cargo clippy -p begin --all-targets -- -D warnings` | 0 | Passed. |
| `cargo clippy -p ez-adam --no-default-features --all-targets -- -D warnings` | 0 | Passed. |
| `cargo clippy -p ez-adam --all-targets -- -D warnings` | 0 | Passed. |
| `RUSTDOCFLAGS="-D warnings" cargo doc --lib --no-deps --workspace` | 0 | No rustdoc warnings. |
| `cargo build -p adam-lsp` | 0 | Built. |
| Extension `npm run compile` | 0 | Compiled. |
| Extension `npm test` | 0 | 49 passed; no failures or skipped tests. |

`cel-euclid/src/records.rs:180` contains
`assert_eq!(ordered([], []), [])`. Rust 1.100.1 cannot infer the empty expected
array element type when Serde JSON supplies an additional `f64: PartialEq<Value>`
implementation, producing E0282/E0283. Both the file and its entire dependency
subtree/manifests are unchanged from saved base
`6bed8024f978770edde0aa508c2e2ee1757fa84f`. The standalone command
`cargo test -p cel-euclid --features adam --lib` reproduces the failure without
depending on Task 5's server or extension code. No out-of-scope correction was made.

Additional, explicitly non-certifying coverage excludes that blocker:
`cargo test --workspace --exclude cel-euclid` passes 3,527 tests with one
intentionally ignored subprocess helper, and workspace clippy excluding both
`begin` and `cel-euclid` passes. These commands do not replace the required gate.
The focused `adam-lsp` suite passes 63 unit/integration/doc tests, including all
nine application-metadata tests.

Successful gate commands emit no compiler/rustdoc warnings apart from Cargo's
permitted macOS `block v0.1.6` future-incompatibility notice. The two failed
commands also emit Cargo's secondary “build failed” warning. Dependency restore
reported existing npm deprecation/audit notices; dependency manifests and lockfiles
were not changed to address them.

The task remains **blocked**, not complete. The controller must authorize or
supply the baseline test-only type annotation, then rerun the blocked workspace
test and clippy commands and resolve any further gate failures. Doing entry
`3fb73851def644b6b0fb18eba192b4c1` remains open; the parent entry remains open.

The coordinating controller owns independent scoped review and the final broad
branch review. Both remain pending; this implementation does not substitute a
second reviewer, Talos run, or integration decision.
