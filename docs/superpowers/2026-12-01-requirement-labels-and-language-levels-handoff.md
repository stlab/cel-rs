# Requirement labels and language levels: delivery handoff

This 2026-12-01 handoff helps the delivery controller finish review and publication
for #258 and #259. Read the
[approved design](specs/2026-12-01-requirement-labels-and-language-levels-design.md)
before implementing its follow-ups. This handoff records label implementation
and a language-level design, not shipped version-selection or migration tooling.

## Completed implementation

Task 1 commit `bf7474544423260ac12b4f4a428288ed7865257d` implements:

- The grammar `requirement = expression [ "," identifier ] ";".` for `cell`,
  `source`, and `out`. A consumed comma requires exactly one identifier; strings
  and prefix labels are rejected.
- Optional display labels, unique within a declaration and reusable across
  declarations. Runtime identity remains `RequirementId`; Adam and hosts own
  label metadata. Existing AST fields and source ownership remain intact.
- Predicate-first formatting through existing expression and gap machinery,
  including comments, Unicode label widths, and formatting fixed points.
- Synchronized active grammar, book prose, executable fixtures, diagnostics,
  and expected output. Historical plans/specifications remain historical.

During delivery, Task 1's accepted report and scoped review use the local,
ignored SDD scratch directory
`.superpowers/sdd/2026-12-01-requirement-labels-and-language-levels/` as
`task-1-report.md` and `task-1-review.md`. The review covers all 33 Task 1 files,
finds the implementation spec compliant, and approves quality with no findings.
It is not a final whole-branch review. Its indexed-coverage gaps remain explicit;
Scout impact/review/affected-test analyses are unknown, not negative.

## Selected versioning policies

The approved design separates source-language levels from Rust crate SemVer,
application/package versions, host libraries, and recording/schema compatibility.
It selects file declaration over explicit host default over permanently fixed
baseline 1, plus an optional exact host constraint that never replaces selection.
Unsupported selection precedes constraint checking and language-dependent body
processing. Sources in a module collection retain independent options and origins.

A published level fixes syntax, static rules, and specified semantics, including
embedded CEL. Additive language changes require a new level; contract-restoring
fixes do not. A crate major line retains every level it publishes. Later removal
needs release documentation and an available automatic or manual upgrade path.
Arbitrary host registrations retain separate compatibility contracts.

No executable example gains a language header in this delivery. `LanguageLevel`,
the stable optional `language 1;` preamble, options, selection diagnostics/source
metadata, and upgrade APIs remain unimplemented. The pre-release prefix spelling
is not a supported level 0. No second published level or level-2 syntax is defined.

## Linked rollout and remaining v1 blockers

The following implementation issues contain acceptance criteria:

| Issue | Dependency | Delivery boundary |
| --- | --- | --- |
| [#302: V1 source-language selection](https://github.com/stlab/cel-rs/issues/302) | Approved #259 design and #258 labels. | V1 prerequisite: level 1, stable preamble, per-source defaults/exact constraints, early diagnostics, shared AST/formatter/module boundary, metadata, and selection tests. |
| [#303: V1 selection integrations](https://github.com/stlab/cel-rs/issues/303) | #302. | V1 prerequisite: common policy in LSP/editor and application hosts, configuration-driven cache invalidation, faithful diagnostics, and supported-level release contract. |
| [#304: Opt-in upgrades](https://github.com/stlab/cel-rs/issues/304) | #302. | Deferred until before a second published level needs a path: immutable preview, structural edits, no evaluation/silent writes, explicit approval, stale checks, nonexecuting validation, manual actions, and honest partial-write reporting. |

[#275](https://github.com/stlab/cel-rs/issues/275) coordinates both v1 prerequisites
and the separate external-consumer/distribution/support evidence. This task adds
no installed-package consumption tests and does not complete #275.
Closing #259 completes its reviewed design and linked rollout deliverable,
not #302, #303, or #304.

The saved duplicate queries found #259 as the only plausible overlapping body;
it explicitly requests design and follow-ups, not their implementation. The
other title candidates (#262 generics, #211 CEL book, #110 CEL surface) cover
different work. Three distinct follow-ups were therefore created.

Rollout comments connect
[#259](https://github.com/stlab/cel-rs/issues/259#issuecomment-7329344774),
[#275](https://github.com/stlab/cel-rs/issues/275#issuecomment-7329345232),
and [#302's dependents](https://github.com/stlab/cel-rs/issues/302#issuecomment-7329345679).
Their design links name this branch and become remotely available only after
the controller publishes it; no push is part of this delegated task.

## Verification evidence

Task 1's scoped package, consumer, example, begin non-desktop, lint, and strict
documentation evidence remains accepted; this task does not repeat those focused
checks. The full workspace gates validate the unchanged runtime source at
`bf7474544423260ac12b4f4a428288ed7865257d`. Subsequent changes contain delivery
documentation only.

During delivery, full Task 2 gate results use the scratch directory's
`task-2-validation.json` manifest and complete `task-2-gate-01.log` through
`task-2-gate-10.log` files. The manifest records commands,
cwd, source head, toolchain/host, exit statuses, test counts, and warning lines.
`task-2-report.md` provides the controller's detailed evidence index.
The controller archives this plan's reports, manifests, logs, and review artifacts
to the parent session folder before deleting the ignored scratch workspace.
After publication, the published PR's verification and review records provide
the shared final evidence; this handoff does not promise permanent scratch files.

All ten gates pass on 2026-12-01 on macOS arm64 with Rust/Cargo 1.100.1:

| Gate | Result |
| --- | --- |
| `cargo fmt --all --check` | Pass. |
| `cargo build --workspace` | Pass. |
| `cargo test --workspace` | 3,538 passed, zero failed, one intentionally ignored subprocess helper, across 113 result groups. |
| `cargo test --doc --workspace` | 602 passed, zero failed, across 17 result groups; these doctests also run in the workspace test command. |
| `cargo clippy --workspace --exclude begin --all-targets -- -D warnings` | Pass. |
| `cargo clippy -p begin --no-default-features --all-targets -- -D warnings` | Pass. |
| `cargo clippy -p begin --all-targets -- -D warnings` | Pass. |
| `cargo clippy -p ez-adam --no-default-features --all-targets -- -D warnings` | Pass. |
| `cargo clippy -p ez-adam --all-targets -- -D warnings` | Pass. |
| `RUSTDOCFLAGS="-D warnings" cargo doc --lib --no-deps --workspace` | Pass. |

Complete-log warning inspection finds only the permitted macOS Cargo
future-incompatibility notice for `block v0.1.6`. The retained future-incompatibility
report confirms `_NSConcreteStackBlock`. The ignored
`begin::recovery::tests::desktop_fatal_child` is intentionally launched by
`desktop_fatal_subprocesses`, which passes; it must not exit the controlling
harness. No failure, other compiler warning, dependency installation, or repair
occurs. Final delivery-record formatting and whitespace checks run before commit.

## Controller-owned delivery

Final whole-branch review, any resulting repairs, push, and PR publication remain
pending. Do not equate Task 1's scoped approval or the follow-up issue publication
with those gates. The eventual PR uses `Fixes #258` and `Fixes #259`, links
#302/#303/#304 and #275, and explicitly says language selection and migration
tooling are not implemented.

Delegated Doing entry `be42041c3cac47a8badb5bebbc2cdaa1` covers only Task 2
Steps 1–3 and committing delivery records. Parent entry
`c590ccfcfef7472887dffb989d5188b9` remains open through review/publication.
