# adam-lsp

`adam-lsp` gives editor and application authors callback-free Adam syntax,
type, and structural diagnostics over the Language Server Protocol (LSP).
It checks source text; it doesn't construct models or execute application code.

Structural checking reuses source-specialized component summaries instead of
expanding every transitive use. Each use retains independent private cells;
summaries preserve dependencies through nested private writes and distinguish
ordinary relationship cycles from invalid guard cycles. Repeated equivalent
failures produce a deterministic representative source/use explanation rather
than one diagnostic for every expanded occurrence. Work depends on distinct
source specializations and their compact boundary graphs, not expanded use count.

Build the server from the repository root:

```bash
cargo build -p adam-lsp
```

For VS Code installation and configuration, see the
[extension guide](../editors/vscode-adam-lang/README.md).

## Export your host's checking environment

Register your application's types and aliases in `adam_lang::TypeRegistry`,
and its operations, functions, and records in `cel_parser::OpLookup`. Install
every optional library your application uses before exporting. Use complete
persistent registrations, such as `register_function` and
`register_record`, rather than callback-only scopes.

Call `adam_lang::checking::metadata::export_checking_metadata` explicitly from
your host after registration. Supply an `EnvironmentIdentity` with your
application ID and checking-contract revision, then save the returned UTF-8
JSON using your application's file-replacement policy. Export doesn't invoke
defaults, constructors, emitters, methods, filters, requirements, or match keys.
It rejects opaque application scopes (`push_scope`/`push_library_scope`) and
legacy registrations without complete result metadata; migrate those
registrations and regenerate the artifact.

Artifacts require `schemaVersion: 2`, checker contract `cel-adam-checking/2`,
and `environment: { cel: ..., cellTypes: [...] }`. Both environment fields are
required. The CEL description contains explicit type-function signatures;
`cellTypes` records actual Adam leaf registrations as sorted catalog-local IDs.
An operation result or type-function descriptor does not register a storage type.
Register a range explicitly to store it, including inside arrays or tuples.
Temporary ranges, such as `cell n = 1 filter 0..=10`, need no storage registration.
Storage membership does not grant defaults or equality capabilities.

Library checking returns `AdamCheckingEnvironment`. Pass it to Adam checking
APIs and pass `environment.cel()` to CEL expression APIs or `HostTypeBinding`.
Bindings belong to that exact inner catalog; imported catalogs need fresh bindings.
Regenerate artifacts from earlier layouts and update your revision pin.

The [source exporter](../adam-lang/examples/export_environment.rs) and its
[shared host registrations](../adam-lang/examples/support/application_environment.rs)
demonstrate records, member operations, nominally distinct values, aliases,
concrete generic values, nested shapes, defaults, and range capabilities.
To export that host from the repository root:

```bash
mkdir -p .adam
cargo run -p adam-lang --example export_environment -- \
  --export .adam/environment.json
```

The command reports `Exported and checked example.application revision 1`.
The exporter is a host-owned tool, not an editor action. The editor never
launches it, initializes your application, or loads a native library.

## Pin the editor to the export

Before configuring metadata, open a single project folder and build the server.
In that folder's VS Code settings, pin both identity fields:

```json
{
  "adam-lang.environment": {
    "path": ".adam/environment.json",
    "application": "example.application",
    "revision": "1"
  }
}
```

Open [the example model](../adam-lang/examples/application_metadata.adm2).
Its application declarations check without unknown-type warnings. Change
`cell default_widget: Widget;` to `cell default_widget: MissingWidget;` to
confirm that the authoritative import reports an ordinary unknown-type error.
Restore the declaration to clear that error.

Saved metadata changes, creation, deletion, recreation, symlink-target changes,
source changes, and relevant configuration changes refresh one combined
source/environment snapshot. The loader rejects invalid UTF-8 and paths that
escape the workspace lexically or through symlinks. No parent-directory search
or metadata discovery occurs.

An application/revision mismatch blocks certification. Correct the settings
or explicitly regenerate the matching export; saving a valid replacement
rechecks every registered and open source and clears obsolete diagnostics.
Set `adam-lang.environment` to `null` to remove application metadata explicitly.

The host owns freshness: regenerate the artifact and update its contract
revision whenever registrations change. An offline editor cannot detect
unexported changes under an unchanged revision; timestamps and file hashes
don't prove correspondence to your executable.

## Supply snapshots from another LSP client

The server consumes text snapshots only. Initialize with optional
`initializationOptions` choices. Every
`workspace/didChangeConfiguration.settings` refresh must include both:

- `moduleSources: [{path, uri, text}]`, or a nonempty `moduleSourcesError` string.
- `checkingEnvironment: null` for bundled checking, the object shown next,
  or a nonempty `checkingEnvironmentError` string.

A successful environment snapshot has this shape:

```json
{
  "uri": "file:///PROJECT/.adam/environment.json",
  "text": "SAVED_JSON_TEXT",
  "expected": {
    "application": "example.application",
    "revision": "1"
  }
}
```

Replace `PROJECT` with the project path and `SAVED_JSON_TEXT` with the saved
artifact's complete JSON text, encoded as a JSON string. The URI identifies the
artifact; the server never opens it. Source module paths and absolute source
URIs must each be unique. Include imported definitions and importing roots.

For example, an explicit removal refresh is:

```json
{"moduleSources": [], "checkingEnvironment": null}
```

Supplying success and error channels together, malformed channels, or partial
refreshes produces visible configuration diagnostics without removing the last
valid source ownership map. A failed metadata import also retains that map.
It doesn't reuse the old environment: builtin-only checking preserves syntax
and independently decidable errors, while configuration errors and incomplete
warnings prevent a false clean result. A valid complete replacement clears the
failure. Saved source revisions for unchanged path/URI owners still refresh
during metadata failure; new or removed ownership waits for recovery or explicit
bundled removal. Registered sources and unregistered open documents always share the
same session environment. Open text overlays registered revisions by exact URI;
closing restores the supplied revision. Refresh republishes dependents and
clears removed URI diagnostics.

## Checking boundaries

Without application metadata, the bundled standard/Euclid environment remains
available. Unknown application facts produce incomplete warnings, not guessed
`Any` types or definitive application errors. An imported artifact replaces
the whole environment; the server never adds omitted optional libraries.
Authoritative unknown names, types, records, and overloads are ordinary errors.

There is one effective environment per session. Application metadata in a
multi-root workspace is explicitly unsupported; separate project windows are
the supported alternative. Per-folder sessions are tracked in
[issue #308](https://github.com/stlab/cel-rs/issues/308).

Native host binding maps aren't serialized. An imported catalog doesn't
implicitly bind executable native templates. Source checking doesn't prove
model solvability or runtime value-dependent checks, host callback success,
or every possible construction-time failure.
