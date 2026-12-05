# Nonexecuting checking and host metadata

Status: approved by the maintainer on 2026-12-02.

This design gives library maintainers and embedding-application authors one
callback-free checking path for Adam sources. It addresses structural diagnostic
parity in [#239](https://github.com/stlab/cel-rs/issues/239) and application-provided
checking metadata in [#274](https://github.com/stlab/cel-rs/issues/274). It does not
instantiate models, prove that a constraint graph is solvable, or implement editor
completion.

## Decisions and approaches

The maintainer selected host export from runtime registrations rather than a
separately maintained handwritten manifest. The application explicitly invokes
the export API from its registration setup. The editor never runs that setup,
launches an export command, or loads a native library.

The implementation uses a shared data-only semantic model. Runtime registration
and exported metadata feed the same expression checker and structural validators.
It does not add a second, LSP-specific type system.

The alternatives are:

| Approach | Benefit | Reason not selected |
| --- | --- | --- |
| Export existing registrations into shared checking metadata | Keeps signatures and executable registration together; supports offline editors | Selected; requires separating checking metadata from executable descriptors |
| Maintain a handwritten declaration file | Does not require an application export step | Duplicates runtime declarations and makes drift easier |
| Construct a live sheet or invoke the application's registration code in the editor | Reuses executable setup directly | Runs host code and violates both issues' nonexecution boundary |

The following details are implementation proposals, not prior maintainer
decisions. Approval of this document accepts them together.

## Verified starting point

The implementation starts from `origin/main` at
`349193704dcb0b4bd56a8b16a46ac44b0fc28499`.

- `diagnostics_for_source` uses `check_sheet` for simple sheets and `check_module`
  for module syntax. Both use a bundled builtin, standard-library, and Euclid
  environment (`adam-lsp/src/diagnostics.rs:42-77,119-134`).
- The module analyzer already checks relationship edges through
  `adam_rs::template::check_relationship_edges`. It explicitly leaves guard
  independence to construction
  (`adam-lang/src/module/analysis.rs:17-34,865-936`).
- Module expression analysis invokes `compile_expr`, which can invoke operation
  emitters. Not executing the resulting segment is a weaker boundary than
  having no application callbacks available
  (`adam-lang/src/module/analysis.rs:551-631`).
- `Sheet::validate` checks guard independence with the dependency analyzer.
  That analyzer builds method and guard edges and uses strongly connected
  components (`adam-rs/src/sheet.rs:1497-1553`,
  `adam-rs/src/sheet/dependency.rs:118-179,184-237`).
- `Ty::Registered`, `ResolvedLeafType`, and `TypeShape::Named` retain executable
  Rust identities. Operation and record registrations also own emitters.
  Export cannot serialize those objects or reconstruct them with dummy Rust
  types (`cel-parser/src/ty.rs:19-67`,
  `cel-parser/src/type_expr.rs:250-276`,
  `cel-parser/src/registered_ops.rs:52-107`,
  `adam-lang/src/type_registry.rs:33-57`).
- Registered generic leaves use the registry's existing named-type resolution,
  including its concrete generic arguments. Arrays, tuples, and callables have
  recursive structural identities
  (`adam-lang/src/type_registry.rs:950-995`).
- The extension reads explicitly configured module files. The server receives
  text snapshots, retains URI ownership on failed refreshes, and rechecks
  dependents. Metadata loading follows that ownership split
  (`editors/vscode-adam-lang/src/extension.ts:59-101`,
  `adam-lsp/src/modules.rs:24-104`).

A protocol-level reproduction sent the conditional guard cycle from the runtime
regression to the built LSP. The runtime regression passed by asserting rejection;
the LSP published an empty diagnostic list for the same source. The clean LSP
baseline passed 45 ordinary tests and six doctests.

## Shared checking metadata

### Separate semantic facts from execution

Factor the existing type and signature contracts into data-only descriptions:

- Nominal leaf identity, source names and registered aliases.
- Recursive array, tuple, and callable shapes.
- Required record fields and their complete shapes.
- Function-value identity, callable names, ordered operands, and results.
- Operation overloads, including receiver-first member signatures.
- Capabilities the existing checker needs, including default availability,
  supported value capabilities, and registered inclusive-range filtering.

Execution registrations retain their concrete descriptors, adapters, and
emitters separately. Runtime type IDs remain authoritative for runtime storage.
The host-side projection maps them to nominal identities in the checking
environment; an imported checking environment has no route back to storage,
segment emission, or value construction.

Refactor the existing CEL checker and Adam semantic analysis to consume these
descriptions. Do not copy their typing rules into a metadata-specific checker.
Builtins, casts, ranges, closure capture rules, overload selection, and member
selection retain their established semantics.

Runtime compilation shares the type/signature contracts and structural
validators, then lowers expressions with executable registrations and canonical
frames. Compilation can still reject unavailable runtime capabilities or a
dishonest emitter. Static success does not promise that a host callback succeeds
when the application later executes it.

Existing callback-only runtime scope APIs retain their executing semantics.
They cannot supply complete offline checking metadata. Do not remove those
runtime APIs or invoke their callbacks from the static checking path to preserve
an appearance of parity. Preserve one static expression checker and the existing
executable compiler, not two competing static checkers.

### Preserve identity and shape

The export assigns catalog-local nominal IDs, not serialized `TypeId`s, memory
addresses, Rust layouts, or dummy runtime types. Different concrete leaves remain
distinct even when they have the same representation. Aliases of the same leaf
retain their common identity.

Resolve annotations with the existing named-type rules. Preserve concrete
generic registrations and their argument syntax; exporting `Handle(i32)` does
not invent a general `Handle(T)` type constructor. A generic registration is a
nominal leaf, not an array or tuple inferred from its spelling.

Compound shapes recursively refer to catalog identities. Record fields can
refer back to nominal leaves; the checker does not recursively expand record
definitions to compare nominal identity. Reject missing references, duplicate
identities, invalid aliases, and cycles in structural type descriptions.

The owning environment controls all IDs and references. No ID is valid outside
that environment. Export order is deterministic for unchanged effective
registrations; imported IDs never depend on registration hash-map iteration.

### Export the effective environment

The artifact describes the host's whole checking environment, including its
installed libraries. It replaces the editor's bundled environment rather than
merging with it. A host that omits Euclid must not silently acquire Euclid
constructors from the LSP.

The language's builtin rules remain supplied by the compatible checker. Export
records the builtin/checker contract it expects, and import verifies that
contract before checking application bodies.

Persistent operation, function, record, and concrete type registrations are
exportable. An arbitrary `push_scope` or `push_library_scope` callback cannot be
introspected into signatures. Export rejects environments containing such
application scopes or legacy tuple registrations without complete result
metadata, and identifies the unsupported registration category. Core-owned
builtin scopes have explicit known metadata and do not cause this rejection.
Hosts that need editor parity move those application operations to the existing
complete registration APIs; the exporter never probes a callback to guess its
behavior.

Export reads retained registration metadata. It does not construct defaults,
run record constructors or operation emitters, evaluate initializers, instantiate
native templates, or call registered methods.

## Structural validation

Extract the guard-dependency analysis into an owning, value-free graph facility
in `adam-rs`. `Sheet` adapts its existing structure to it and keeps its existing
schedule cache. Adam analysis adapts its checked symbolic structure to the same
facility. Preserve the existing iterative strongly connected component algorithm,
guard scheduling rules, and deterministic cycle-path selection.

The graph owns cell identities, method edges, guard edges, and provenance.
An edge adapter must not require constructing placeholder cells or executing a
factory. Reuse `check_relationship_edges` and the existing source-specialization
rules instead of copying their predicates.

Adam checking resolves names and complete expression shapes, records free-cell
dependencies, and builds symbolic structure:

- Ordinary relationships contribute every authored direction.
- Filters contribute dependencies from their argument cells to the governed
  cell, excluding the filter candidate placeholder.
- Conditionals contribute dependencies from match inputs to outputs governed
  by every branch, including the default branch.
- Component uses substitute actual cell identities for formal parameters.
  Each use has independent private identities. Imported ownership and use-site
  provenance survive this substitution.
- Source parameters specialize methods according to the existing runtime
  rules. Check component definitions under the existing source-mask policy and
  check composed roots after aliases and private cells are resolved.

Reference collection reuses the existing lexical binding rules. Record field
names, member names, requirement labels, and shadowed closure parameters are not
free-cell references.

Both simple-sheet and configured-module entry points run structural validation.
Keep recovered syntax diagnostics and independent body errors; do not make a
global structural failure erase them. A prerequisite failure can prevent later
checks, but the result must then report incomplete checking rather than publish
an apparently clean result.

Report source-reachable relationship/cell-kind/conditional violations and guard
cycles with authored ranges and related information. Preserve runtime error
behavior through the shared validators. Do not invent source fixtures for
runtime-only invalid states that the grammar cannot express.

The checker does not evaluate match keys or initializers. Checks requiring their
values, including equality of independently computed match keys, remain runtime
checks. State this boundary in the public checking contracts. Do not claim that
every possible `Sheet` construction failure is statically decidable.

### Native template metadata

The maintainer approved this extension on 2026-12-02. Native registrations
retain data-only structural facts alongside executable recipes, including
filter/requirement distinctions and conditional branch/default relationship
groups. Static checking reads those facts without invoking a factory.

Native signature types require an explicit binding to the checking catalog.
Host bindings remain outside serialized metadata. Checking native templates
against an independently imported catalog requires an explicit binding;
without one, checking reports the missing binding as incomplete rather than
guessing nominal identity from names or numeric IDs. An unsupported binding
must not suppress independent parsed-source diagnostics or certify the native
body as checked.

## Artifact and compatibility

Provide a library API that exports an environment from a `TypeRegistry` and
`OpLookup` after application registration. The application supplies a nonempty
application ID and contract revision. Serialization produces UTF-8 JSON.
Exact Rust API names remain an implementation choice.

The versioned document contains:

- A metadata schema version.
- A checker/builtin contract version, separate from the metadata schema.
- The application ID and application-supplied contract revision.
- The nominal type catalog, aliases, capabilities, record fields, function
  identities, and operation signatures.

The decoder validates the entire artifact before publishing an environment.
Reject unsupported versions, malformed fields, duplicate names or signatures,
inconsistent capabilities, and unresolved type references. Apply the same
signature validity and identity rules used by runtime registration.
Use bounded JSON decoding and explicit reference validation; malformed external
data must not panic or overflow recursive traversal.

The schema version is not a source-language level or a crate compatibility
promise. These issues do not implement `language 1;` or change the language-level
work tracked by #302 and #303.

### Freshness boundary

Editor configuration pins the expected application ID and contract revision.
A mismatch is a stale or wrong-application error, not a warning followed by
successful checking against the wrong environment.

The application owns the revision policy and regenerates the artifact whenever
its checking contract changes. The exporter cannot infer that an unexecuted
application changed. File modification times, Rust `TypeId`s, and file hashes
cannot establish that correspondence.

Tests compare fresh exports from runtime fixture registrations with the artifact
consumed by the LSP. Documentation states the remaining trust boundary: a host
that changes registrations without regenerating the export or changing its
contract revision can supply stale metadata that an offline editor cannot
independently detect.

## Editor and server configuration

Add one optional `adam-lang.environment` setting with a workspace-relative file
path, expected application ID, and expected contract revision. Exact property
names are fixed in the implementation plan and documented with runnable samples.
There is one effective checking environment per server session, not a merge
order across manifests.

The configuration rules are:

1. Use VS Code's effective `adam-lang` configuration precedence. Do not add a
   second discovery mechanism or automatically search parent directories.
2. Resolve a configured path relative to the project workspace folder. Reject
   absolute paths and lexical or canonical paths outside that folder, matching
   the module-source loader's containment policy.
3. Keep the extension's existing single-project session boundary. If application
   metadata is configured in a multi-root workspace, report an explicit
   unsupported-configuration error instead of choosing one application's
   environment for unrelated roots. Per-folder server sessions are not part of
   these issues.
4. With no application metadata configured, retain the bundled environment for
   ordinary builtin/standard/Euclid checking. Unknown custom types or operations
   produce an explicit unavailable-metadata/incomplete-check diagnostic rather
   than silently passing through `Any`. They are not falsely described as
   definitively invalid application declarations.
5. With application metadata configured, the imported environment is
   authoritative. Unknown declarations receive ordinary unknown-name/type or
   overload diagnostics, since the snapshot claims to describe the environment.

The extension reads saved metadata bytes, validates UTF-8, and sends the text,
owner URI, and expected identity in the configuration snapshot. The server
decodes and validates the artifact; it does no filesystem loading. Other LSP
clients can supply the same snapshot without VS Code.

Keep module source registration and checking metadata as separate typed fields.
Initialization can omit both. A configuration refresh supplies a complete
snapshot of both choices, including explicit removal. Reject malformed or
partial refreshes visibly without losing the last valid source ownership map.
Update existing extension and transport tests for this wire contract; do not
silently reinterpret an incomplete refresh as removal.

Reuse the extension's serialized refresh/lifetime mechanism. Refresh after
metadata creation, saved-content changes, deletion, recreation, symlink-target
changes, relevant configuration changes, and module-source changes. Watch the
configured path and canonical recovery dependencies, including after a read
failure. Do not launch an exporter on any event.

A failed metadata refresh retains ownership for diagnostic publication but does
not certify bodies using stale metadata. Continue syntax and independently
sound checks; publish an actionable configuration error and incomplete-check
status for affected documents. A valid replacement or explicit removal clears
obsolete diagnostics and rechecks all registered and open sources.

Error messages identify the file, the failing field or expected version/identity,
and the action: regenerate, correct the setting, or use a compatible server.

## Validation and delivery

Derive tests from the contracts, using existing Rust, LSP-transport, and extension
test suites. Do not add installed-package consumption tests.

Required coverage includes:

- The reproduced conditional cycle and a filter whose argument depends on its
  governed cell, through both source-only and configured imported-module paths.
- Valid independent guards and ordinary relationship cycles, which remain legal.
- Source-reachable structural errors, source-specialized methods, component
  aliasing, repeated independent uses, inactive branches, and cross-file labels.
- Runtime/export/LSP parity for registered records, members, distinct nominal
  leaves, aliases, concrete generic leaves, nested arrays/tuples/callables, and
  default/range capabilities.
- Known bad signatures and expressions, including overload collisions and
  receiver-first member lookup, without losing child diagnostics.
- Unavailable metadata, unsupported export scopes, malformed JSON, unsupported
  versions, missing references, stale revisions, wrong applications, and invalid
  capability declarations.
- Configuration precedence, path containment, missing/deleted/recreated metadata,
  recovery, explicit removal, full refresh validation, and dependency republishing.
- Nonexecution using observable fixture callbacks: defaults, initializers,
  constructors, emitters, methods, filters, requirements, match keys, and template
  factories must remain untouched by checking and metadata export.

Use the approved host fixture as a library integration example: explicitly
register the application environment, export it, configure the editor to consume
the artifact, and demonstrate matching accepted/rejected sources. The example
must exercise general registration APIs rather than special-casing its types.

Run focused RED/GREEN tests first. Before a PR, run the repository's full
documented validation suite, strict library rustdoc, and the extension's compile
and test commands. UI rendering is not involved.

Update public checking contracts and the host/editor integration documentation.
Add a dated handoff that distinguishes static guarantees, runtime-only checks,
and the host-owned freshness obligation. Complete both issues' acceptance
criteria; any genuinely separate discovered work needs a linked GitHub issue.

## Builder-owned choices

The builder chooses Rust type/function names, module placement, the exact JSON
field spelling, and internal interning/indexing structures. Preserve the
established crate dependency direction. Reuse standard serialization and graph
facilities where they satisfy the contracts, and avoid compatibility shims for
this unreleased API.

The builder may split delivery into dependency-ordered commits. That does not
defer the shared checker, source/module parity, export, configuration, tests, or
documentation required to close these issues.

## PR #310 repair addendum: reusable structural summaries

Status: approach and detailed design approved by the maintainer.

This addendum guides library maintainers who replace occurrence expansion in
the structural checker. Talos reproduced exponential work for compact, nonempty
component inclusion DAGs. A roughly one-kilobyte source can block synchronous
LSP processing. Checking must remain complete without allocating the graph of
every transitive component occurrence.

### Approaches and scope

The maintainer selected reusable structural summaries rather than a checking-work
limit that returns incomplete results. A limit contains the stall but adds an
acceptance boundary for otherwise supported input. Continuing full occurrence
expansion preserves the defect. Summaries preserve the structural answers while
sharing work across equivalent component uses.

This repair also restores registered call-operator parity, preserves partially
known annotation shapes, and corrects the two documentation findings. It does
not change syntax, runtime model instantiation, host metadata format, runtime
solvability checks, or the approved nonexecution boundary.

### Semantic summary

Check each component specialization once. Its cache key includes the definition,
formal source flags, and any formal-alias equivalence needed by supported native
bindings. Resolve aliases before applying the existing whole-method source
pruning and read/write-overlap rules. Do not equate specializations solely by
definition or by the names of actual cells.

A summary exposes formal boundary cells and a synthetic written-cell entry.
The synthetic entry reaches every cell written by a surviving method, including
private cells in nested uses. It is an analysis device, not a model cell. It
lets a containing conditional guard the child's writes without exposing or
enumerating private descendants.

For each pair of exposed entries, retain both kinds of nonempty reachability
when they exist:

- A path containing only ordinary method edges.
- A path containing at least one guard edge.

Retain an internal guard-cycle result and incomplete-prerequisite state as
separate facts. Ordinary method-only cycles remain legal. A cycle that contains
a guard remains invalid, including a self-guard and a cycle assembled from
several component summaries.

To compose a parent, build its local graph from authored cells and direct uses.
Substitute each child's formal entries with the actual cells. Represent each
direct use's synthetic write entry separately and connect the parent's write
entry to it. A conditional adds guard edges to direct method outputs and to
the write entries of its child uses. These write-entry edges do not create
paths from model cells unless the corresponding authored guard introduces one.
Filters retain their existing candidate-placeholder exclusion.

Analyze this local graph, then project its reachability to the parent's exposed
entries. Eliminate child-private vertices only after retaining their effects on
boundary reachability and internal guard cycles. Reusing the same summary for
two uses shares immutable facts, not private model-cell identity. In particular,
do not merge two occurrences merely because they share a definition.

Use the shared `adam-rs` guard-dependency semantics rather than introducing a
different definition of an illegal cycle. Add only the projection support that
composition requires; runtime `Sheet` behavior remains unchanged.

### Work, storage, and diagnostics

Schedule summary construction iteratively in dependency order. Repeated
equivalent uses reuse the cached result. Work depends on distinct reachable
specializations and their compact local graphs, not on the number of expanded
occurrences. Source and alias specializations can themselves be numerous;
document that dimension rather than promising unconditional linear complexity.
Reachability uses established graph traversal over the two states "no guard"
and "contains a guard"; do not enumerate paths.

Store provenance as shared witness structure. Materialize a deterministic
representative explanation using authored source/use sites and the original
guard. Do not materialize exponentially repeated paths or diagnostic copies.
Deduplicate repeated authored labels and equivalent specialization findings.
Reports preserve an actionable defining location and representative invocation
chain, rather than promising one diagnostic for every expanded occurrence.
The underlying shared graph API retains its existing deterministic shortest-path
contract; the composed checker need not reproduce an expanded graph's diagnostic
multiplicity or shortest path.

Failed prerequisites must still produce incomplete status, and independently
decidable body errors must survive. No resource-exhaustion shortcut may claim
successful complete checking. No application callback becomes available to the
summary builder.

### Related semantic repairs

Ordinary calls consult complete registered `()` signatures with the callee as
operand zero. Preserve the executable compiler's precedence among registered
function markers, ordinary call operators, and structural callables. Exercise
the same accepted and rejected inputs through runtime compilation, sheet/module
checking, and an exported/imported checking environment.

Annotation resolution retains tuple, array, and callable structure after an
unresolved leaf. Replace only that leaf with `Any`, accumulate independent
annotation findings, and continue checking known siblings and consumers. Keep
the distinction between unavailable metadata and an authoritative unknown type.
Do not change strict resolution APIs that require a complete concrete type
unless their callers also adopt an explicit partial-resolution contract.

Correct the README's `register_record_schema` reference to `register_record`.
Update tracked module-checking knowledge and source anchors to describe
callback-free expression checking and static guard-cycle validation, while
retaining runtime whole-graph solvability as a separate responsibility.

### Acceptance and validation

Derive regression tests from the public checking contracts:

- A deep, shared nonempty component DAG completes with the same structural
  verdict, both with private cells and with formal-only method bodies.
- Separate uses preserve private-cell isolation; actual bindings preserve
  cross-instance guard cycles, source specialization, read/write overlap,
  conditional write frontiers, native includes, and imported source labels.
- Nested private writes under an outer conditional participate in guard-cycle
  detection even when they do not appear in the child's formal interface.
- Ordinary cycles remain legal, and direct, nested, and cross-component guard
  cycles remain invalid. Repeated invalid uses have bounded diagnostic output
  with original authored and representative use provenance.
- Registered ordinary call operators have runtime/checker/import parity.
- Missing tuple, array, and callable annotation leaves do not suppress known
  sibling or consumer errors, in complete and unavailable-metadata modes.

Keep the existing small composition tests as semantic cross-checks. Add focused
RED/GREEN regressions, then run related graph/checker/LSP suites. Before pushing,
rerun the complete documented local gate at the repaired head. Update the
handoff and PR, reply to and resolve verified repaired findings, and publish
the required Talos review of the new pushed snapshot.

## PR #310 parity repair addendum: type functions and Adam storage

Status: approach and detailed design approved on 2026-12-04.

The maintainer directs generic resolution to use type identity and to treat type
functions like value functions, taking type identifiers and returning type
identifiers. This intentionally supersedes the earlier requirement to preserve
the executable resolver's spelling-based generic lookup.

### Intent and approaches

The `4998db7` review reproduces two independent complete-checking errors:
unregistered range leaves pass Adam storage checking, and aliased generic
arguments pass checking but fail executable compilation. Both fixes must apply
to library consumers, not only editor diagnostics.

| Approach | Tradeoff | Decision |
| --- | --- | --- |
| Resolve registered type functions by their name and ordered argument identities | Requires explicit identity-based signatures shared by runtime resolution and metadata | Selected by the maintainer |
| Rewrite argument spellings to canonical names before the existing lookup | Leaves display strings as dispatch keys and requires repeated name reconstruction | Rejected as an incomplete identity model |
| Restrict static checking to existing executable spellings | Avoids expanding runtime acceptance but makes aliases noninterchangeable | Rejected by the maintainer |

### Type-function contract

Resolve each type argument first. Select a type-function overload by its name,
arity, and ordered argument type identities; obtain its registered result type
identity. Source and diagnostic names do not participate in argument equality.
Aliases of the same type select the same overload. Distinct nominal identities
remain distinct even when their names match.

Use Rust type identities at the executable boundary and catalog-local identities
in exported metadata; never serialize Rust `TypeId` values. Preserve recursive
array, tuple, and callable identity when they occur in arguments. An erased
container carrier's Rust `TypeId` is not a substitute for its complete shape.
The existing structural constructors retain their grammar and semantics.

Built-in range constructors and application-registered concrete applications
use declarative type-function signatures. Registration and projection must
retain those signatures explicitly, rather than reconstructing them by parsing
diagnostic names during lookup. Migrate dependent registration sites to the
identity-based interface without a compatibility layer for spelling dispatch.
Reject ambiguous duplicate signatures with different results explicitly.

These are supported, registered applications, not arbitrary runtime
monomorphization of Rust generics. Unknown constructors, wrong arities,
unsupported argument identities, and unresolved arguments retain explicit
diagnostics or unavailable-metadata findings as appropriate. Offline checking
does not execute a host type resolver or type-function callback.

For example, after `register::<i32>("Integer")`, both runtime and checking accept
`RangeInclusive(Integer)` wherever they accept `RangeInclusive(i32)`. This does
not create a distinct nominal integer type or register ranges as Adam cells.

### Adam storage contract

Carry the set of Adam-registered leaf identities separately from CEL value
capabilities. Project membership from `TypeRegistry`; an operation result or
built-in CEL type does not gain Adam storage eligibility merely by entering the
CEL catalog.

Keep this policy in an Adam-owned checking environment alongside the CEL
environment, not in generic CEL clone/equality capabilities. Migrate Adam
checking, native binding, metadata, and LSP callers consistently. Validate
stored array, tuple, and callable shapes with the same recursive eligibility
rules as executable Adam preparation. Preserve independently known failures
when another leaf is unresolved.

Unregistered ranges remain valid temporary CEL values, including filter
results and closure arguments, but fail when stored in an Adam cell. Explicit
Adam registration makes the same scalar or nested stored leaf eligible.
Cell-storage membership does not authorize default construction or replace
the existing capability checks.

### Export, validation, and acceptance

Export both type-function signatures and Adam storage membership using local
catalog references. Validate all references, full shapes, duplicate signatures,
and existing input bounds before exposing an imported environment. Keep native
bindings host-only and tied to the CEL catalog they describe.

Advance the strict artifact schema and checker contract together; require hosts
to regenerate artifacts. The unreleased project needs no legacy-format loader
or inferred membership fallback. Application/revision pinning and whole-snapshot
replacement remain unchanged.

Derive RED/GREEN parity tests from the public contracts: aliases and nested
generic applications; distinct nominal types; unsupported signatures and
conflicting registrations; callback nonexecution; runtime, source/module,
export/import, and LSP agreement. Cover unregistered scalar and nested stored
ranges, explicit registration, and temporary-range controls separately.
Retain strict LL(1) syntax and the existing runtime-only value/solvability
boundaries. Run focused suites, the full repository gate, and the required
independent review/publication loop before delivery.
