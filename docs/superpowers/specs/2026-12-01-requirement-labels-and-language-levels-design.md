# Requirement labels and Adam language levels

Status: approved on 2026-12-01. This document selects the design for #258 and
#259; it does not claim that language selection or upgrade tooling ships.

This design guides Adam library and tooling contributors. It defines
requirement-label syntax, source-language compatibility, and an opt-in upgrade
boundary. It does not version Rust packages, host libraries, or saved values.

## Decisions and scope

The maintainer selected these rules:

- A requirement has the grammar
  `requirement = expression [ "," identifier ] ";".`
- Labels do not accept string literals.
- A file declaration selects its language level; hosts can supply defaults
  or impose constraints.
- With no file declaration or host default, the language level is permanently 1.
- Additions and incompatible changes to syntax or specified semantics require
  a new language level. Contract-restoring bug fixes do not.

The approved design also includes the supporting policies, API boundaries,
and rollout specified in the following sections.

The implementation scope for this PR is the label change and its dependent
parsers, formatting, diagnostics, documentation, examples, and tooling.
The #259 deliverable is this reviewed design and a phased rollout with linked
implementation issues. The minimum language-selection implementation remains
a v1 release prerequisite coordinated with #275.

## Approaches

### Requirement labels

The discussion considered retaining prefix `@identifier`, moving labels after
the predicate, and supporting quoted text or explicitly quoted identifiers.
Prefix labels interrupt predicate reading. A bare prefix `identifier ":"`
also overlaps expression starts and is not a drop-in for the shared strict
LL(1) expression grammar.

The selected comma suffix places the predicate first and needs no new keyword,
expression operator, string interpretation, or runtime name type. The current
token distinguishes the optional comma from the terminating semicolon.
A consumed comma commits to exactly one identifier.

[Eiffel's optional assertion tags](https://archive.eiffel.com/doc/online/eiffel50/intro/language/tutorial-09.html)
provide a semantic comparison.
[Later Oberon-2's optional assertion diagnostic argument](https://www.modulaware.com/zel/aos/o2report.htm)
provides a predicate-first, comma-separated comparison.
[VHDL assertions](https://www.hdlworks.com/hdl_corner/vhdl_ref/VHDLContents/AssertionStatement.htm)
distinguish a check's name from its failure message. Adam retains labels, not
evaluated messages.

### Language selection

File-only selection makes source self-describing but does not serve every host
snippet. Host/project-only selection leaves interpretation outside the file.
The selected hybrid honors a file declaration, uses an explicit host default
only when the declaration is absent, and lets hosts reject incompatible input.

The discussion also considered breaking-change editions. The selected numbered
levels give each source-level declaration a defined feature and semantics
contract without a second minimum-tool-version feature axis.

## Requirement-label contract

The syntax applies identically to `cell`, `source`, and `out` requirements:

```adam
sheet example {
    source width: i32 = 1 require {
        width > 0, positive_width;
        width <= 100;
    };
}
```

An identifier in the label position is display metadata. It does not resolve
to a cell or introduce a binding. Labels follow the existing Adam identifier
rules, are case-sensitive, and can coincide with cell names.

Explicit labels must be unique within their owning declaration, including
across that declaration's requirements. Different declarations can reuse them.
Unlabelled requirements do not acquire synthetic names.

`adam-rs` continues to identify requirements with `RequirementId`. Adam and
embedding hosts own labels in side tables; labels do not become runtime
identity or a persistence key.

Duplicate-label diagnostics identify the duplicate identifier. Type diagnostics
can include the label while pointing to the predicate. Reporting order follows
requirements, not label sorting. Hosts decide how to present unlabelled checks.

The parser rejects strings, prefix labels, missing suffix identifiers, and extra
suffix items. Nested expression commas retain their CEL meaning:

```text
width > 0, positive_width;       valid labelled requirement
width > 0;                       valid unlabelled requirement
width > 0, "positive";           invalid string label
width > 0,;                     invalid missing label
width > 0, positive, another;   invalid extra label
@positive width > 0;            invalid pre-v1 spelling
```

Both parsing paths preserve the predicate and identifier spans. The formatter
prints `expression, identifier;`, retains attached comments, and reaches a
formatting fixed point. AST identity and semantic lowering do not depend on the
old source spelling.

## Language-level contract

A language level is a positive, sequential integer independent of the crate
SemVer, application version, package version, and host recording/schema version.
Language 1 specifies the v1 source grammar, including comma-suffix labels.

The proposed optional file preamble is:

```text
language_declaration = "language" language_number ";".
language_number = nonzero_decimal_digit { decimal_digit }.
source = [ language_declaration ] { use_decl | sheet }.
```

There is one source grammar. `AdamAstParser::parse_module_str` accepts this
grammar; `AdamAstParser::parse_str` additionally requires exactly one sheet
without parameters and no imports. The live `AdamParser::parse_str` frontend
accepts a module and selects its sole root, so that source can also contain
component definitions. These are API acceptance restrictions, not alternative
source productions. The parser does not choose between a module and a
root-source interpretation.

For example:

```adam
language 1;

sheet example {
    source width: i32 = 1 require { width > 0, positive_width; };
}
```

The declaration appears at most once, before imports and sheets. Leading
comments and whitespace are permitted. The preamble does not reserve
`language` as a value identifier inside CEL expressions or sheet bodies.
The scanner rejects signs, radix prefixes, suffixes, zero, leading zeroes, and
out-of-range numbers with source-local diagnostics.

The file preamble has a stable lexical envelope. Selection and support checks
precede language-dependent body parsing, type checking, or evaluation. An
unsupported language declaration must not be interpreted by the newest parser
or hidden behind a syntax error caused by parsing its body as language 1.
Malformed preamble input produces a preamble diagnostic.

### Selection and host constraints

Each supplied source has independent selection inputs:

| File declaration | Host default | Selected level |
| --- | --- | --- |
| Present | Any | File declaration |
| Absent | Present | Explicit host default |
| Absent | Absent | Fixed baseline 1 |

A host can also supply an exact required level. This constraint checks the
selected level; it never replaces it. A mismatch produces a diagnostic even
when the parser supports both levels. Hosts must not use a moving `latest`
default. A changed host default is an explicit host compatibility change.
An unsupported selected level is diagnosed before checking the host constraint.

Diagnostics distinguish malformed declarations, unsupported levels, misplaced
or repeated declarations, and host-constraint mismatches. File diagnostics
identify the declaration span; errors originating only from host settings
identify the source and the offending setting rather than inventing a span.

Syntax results and compiled-source metadata expose the selected level and
whether it came from the file, the host default, or baseline 1. File-level
metadata belongs to the source document, not each nested sheet definition.
AST/CST tooling retains the declaration, spans, and trivia. Ordinary formatting
neither inserts a declaration into unversioned input nor changes a level.

### Compatibility and support

A published level fixes its syntax, static rules, and specified evaluation
semantics, including its embedded CEL dialect. New syntax, new reserved words,
and specified behavior changes require a new level even when additive.
Diagnostic wording, performance improvements, and fixes restoring that level's
documented contract do not require a new level.

The proposed support policy retains every language level published during a
Rust crate major-release line for the remainder of that line. A later crate
major release can remove a level only with explicit release documentation and
an available upgrade path, including a manual path for nonmechanical changes.
An unsupported old level fails explicitly; baseline 1 never advances silently.
The release contract lists supported levels.

Different files in a supplied module collection can use different supported
levels. Each file parses and lowers under its own level into the shared checked
representation. Imported source keeps its own selection inputs; the importing
file's header does not override them. Native templates have no source-language
level. All cross-module contracts still undergo normal checking.

Host-registered types, functions, constants, and libraries retain their own
compatibility contracts. A language level does not freeze arbitrary host code.
Direct CEL consumers also retain their separate API contract; upgrading
`cel-parser` must not silently change a published Adam level's CEL semantics.

## Proposed library and tooling boundary

The following names describe the minimum API surface, not implemented Rust
signatures:

| Component | Contract |
| --- | --- |
| `LanguageLevel` | Represents a supported published language level; v1 supplies level 1. |
| `LanguageOptions` | Supplies an optional explicit default and an optional exact required level for one source. Absence of both preserves baseline 1. |
| `ResolvedLanguage` | Records the selected level, selection origin, and an actual declaration location when present. |
| Source-selection entry point | Reads the stable preamble, applies options, and returns resolved selection or a diagnostic before body parsing. It does not execute source. |
| Parse/compile entry points | Use the same selection boundary for direct parsing, retained AST compilation, and module insertion; expose resolved source metadata. |
| Upgrade-planning entry point | Borrows immutable source snapshots, explicit source/target levels, and a validation environment; returns a preview plan or diagnostics without writes or evaluation. |

Unknown numeric declarations must remain available to diagnostics even though
they cannot construct a supported `LanguageLevel`. Implementers choose the
concrete result wrappers and storage without duplicating selection logic.

`adam-lang` owns selection, level-specific parsing/lowering, migration rules,
and nonexecuting validation. AST/CST and formatter code own source spans,
comment attachment, and faithful source edits. They do not discover files.

A future `adam-lang` command-line adapter owns file discovery, preview,
confirmation, stale-file checks, and writes. The LSP exposes diagnostics and
explicit upgrade code actions or a workspace command. The VS Code extension
exposes those actions and transports source/default/constraint settings.
Neither opening nor saving a file requests an upgrade.

Embedding hosts supply source collections, language options, registries, and
stable library/environment identity. LSP and application adapters use the same
per-source options as their compiler invocation. Configuration changes
invalidate affected analysis; cached results cannot retain the former selection.

## Opt-in upgrade contract

Upgrade tooling follows an explicit sequence:

1. Discover the caller-selected source set and its source levels.
2. Select a supported forward path to the requested target level.
3. Produce source-local edits, a diff, diagnostics, and manual-action reports.
4. Validate the entire candidate set with target-level parsing and nonexecuting
   resolution/type checking in the supplied environment.
5. Apply only after explicit approval and a check that each input still matches
   its preview snapshot.
6. Report changed, unchanged, unapplied, and failed files and remaining actions.

Migration rules use source structure and spans, not text-wide substitutions.
They preserve comments and untouched bytes, apply nonoverlapping edits, and
avoid whole-file formatting unless explicitly requested. Ambiguous comment
attachment produces a manual-action diagnostic rather than discarded text.

The plan retains immutable source identity/text and its validation inputs.
Adapters reject stale document versions or changed file contents and require
a fresh preview. Rules are deterministic. Repeating an upgrade to the same
target produces no edits once the source already declares and satisfies it.
Successful upgrades make the target explicit in the file; they do not depend
on a future host default.

The library composes explicit forward steps; it does not promise downgrades.
An absent path or unavailable source-level parser produces a diagnostic, not
an attempt to parse old syntax under the target level.

Syntax-only rewrites qualify for automatic edits when they preserve the
documented meaning. Changes to numeric behavior, overload resolution, method
meaning, or unavailable host libraries require a semantics-preserving rule or
human action. Tooling must not claim semantic equivalence from parse success.
If the host environment is missing, validation is incomplete and the plan is
not ready to apply.

Multi-file validation occurs before writes. A parse, migration, unresolved
manual-action, or validation failure prevents application of the selected set.
After successful preflight, filesystem writes use per-file replacement.
There is no cross-file filesystem transaction guarantee: an I/O failure stops
further writes and reports the exact applied and unapplied sets. LSP adapters
use versioned workspace edits and report their application outcome.

### The label change as a concrete example

Before v1, a labelled requirement uses:

```adam
@positive_width width > 0;
```

The selected v1 spelling is:

```adam
width > 0, positive_width;
```

This moves label metadata without changing its text or predicate. A structural
rewrite can preserve the expression and comments when their ownership is clear.
Moving a comment whose intended attachment is ambiguous needs review.

The pre-release syntax is not a published language level and does not become
a permanently supported level 0. This PR updates repository source and examples
together and documents the rewrite. A future upgrade tool must explicitly
identify any supported pre-release import mode; it must not guess one for
arbitrary unversioned source. No such import mode is part of the v1 minimum.

For a future published-level upgrade, the header also changes from the source
level to the target level. There is no defined language 2 in this design, so
examples must not invent level-2 syntax or claim that a 1-to-2 upgrade ships.

## Recording and host schema compatibility

The host-owned snapshot contract from #271 remains unchanged. It captures
effective values, not source history or aspirations. Source-language levels
do not replace host/schema identity or typed value codecs.

Hosts that reconstruct graphs from source retain the selected levels alongside
the compatible source/library/schema identity needed by their application.
Replay and source upgrade remain separate, explicit operations. This design
does not promise that changing source or language level preserves a snapshot's
graph compatibility.

## Contract-derived verification

The label implementation covers these observable cases:

- Labelled and unlabelled requirements on `cell`, `source`, and `out`.
- Identifier labels that coincide with cell names, and repeated labels in
  different declarations.
- Declaration-local duplicate errors and predicate/label diagnostic spans.
- Rejection of prefix labels, strings, missing identifiers, and extra commas.
- Nested expression commas and retained-AST/direct-parser agreement.
- Comment-preserving formatting and reparse fixed points.
- Label side-table contents and runtime requirement identities.

The version-selection implementation adds a table-driven selection/constraint
matrix, malformed/unknown/unsupported header cases, unchanged baseline calls,
mixed-level source ownership, and source-local diagnostics. Test doubles for
body processing establish that rejected selections do not reach compilation
or evaluation. Only level 1 is supported initially; tests do not invent a
supported second level.

Migration implementation tests cover explicit preview/no writes, same-target
idempotence, comments and unchanged bytes, stale snapshots, unsupported paths,
manual-action failures, missing environments, candidate-set validation,
and exact partial-application reports. A real published migration step needs
contract-derived before/after and semantic-preservation tests when it exists.

## Rollout and issue boundaries

The implementation plan separates these deliverables:

| Phase | Deliverable | Release status |
| --- | --- | --- |
| This PR | Implement #258 and document this reviewed #259 design, rollout, and linked implementation issues. | Settles the requested design work; does not claim version tooling ships. |
| [V1 selection #302](https://github.com/stlab/cel-rs/issues/302) | Implement level 1, the stable preamble, hybrid options/constraints, common parser/formatter/module boundaries, and source metadata. Depends on this design and the #258 label implementation. | Required before v1; coordinated with [#275](https://github.com/stlab/cel-rs/issues/275). |
| [V1 integrations #303](https://github.com/stlab/cel-rs/issues/303) | Carry the same options through LSP/editor and application hosts, refresh affected caches, preserve diagnostics, and publish the supported release contract. Depends on #302. | Required before v1; coordinated with [#275](https://github.com/stlab/cel-rs/issues/275). |
| [Upgrade tooling #304](https://github.com/stlab/cel-rs/issues/304) | Implement preview planning, CLI/LSP adapters, safe application, and manual-action reporting. Depends on #302. | Deferred until before a second published level needs an upgrade path; not a v1 minimum. |
| Future language level | Define that level, parser support, compatibility checks, and an actual forward migration or documented manual path. | Required before publishing the affected level. |

The linked follow-up issues contain implementation acceptance criteria. The
[delivery handoff](../2026-12-01-requirement-labels-and-language-levels-handoff.md)
distinguishes completed label implementation, approved design, and unimplemented
release prerequisites. Whole-branch review and PR publication remain separate
delivery gates; creating these issues does not satisfy those gates.
Closing #259 means the reviewed design and rollout exist, not that those
prerequisites or an upgrade framework shipped.
