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

## Validation and remaining work

Focused RED/GREEN evidence and complete command logs live in the local plan
workspace, `.superpowers/sdd/2026-12-02-nonexecuting-checking-and-host-metadata/`.
The implementation commit is prepared after the focused server and extension
suites and strict server lint. The full workspace gate and its actual counts
are recorded in a subsequent documentation-only completion update.

The coordinating controller owns independent scoped review and the final broad
branch review. Both remain pending; this implementation does not substitute a
second reviewer, Talos run, or integration decision.
