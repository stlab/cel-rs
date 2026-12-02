# Requirement Labels and Language Levels Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement comma-suffix identifier labels for #258 and deliver the
approved #259 design with linked, actionable rollout issues.

**Architecture:** Change the shared AST requirement parser and its formatter,
not CEL's expression grammar or `adam-rs` identity. Both retained syntax and
live compilation already enter that parser: `AdamParser::parse_str` inserts a
source into `ModuleSet`, which calls `AdamAstParser::parse_module_str`.
Language-level selection and migration tooling remain follow-up implementations.

**Tech Stack:** Rust workspace, existing CEL/Adam AST and trivia helpers,
Rustdoc, Adam book tests, and existing LSP diagnostics.

**Spec:** `docs/superpowers/specs/2026-12-01-requirement-labels-and-language-levels-design.md`

## Global constraints

- `requirement = expression [ "," identifier ] ";".`
- Labels do not accept string literals.
- Explicit labels are optional display metadata, unique within a declaration;
  different declarations can reuse them. Runtime identity remains `RequirementId`.
- Preserve strict Wirth-style LL(1), single-token cursors, and separator commitment.
- Preserve AST fields and source ownership; correct the stale contract claiming
  names are passed into `adam-rs`.
- Use existing expression formatting and `emit_decl_gap`; do not add a second
  comment scanner, parser, compatibility dialect, or migration framework.
- Do not add a `language` header to executable examples yet. This PR implements
  labels and documents the approved language-level design, not that feature.
- Preserve historical specs/plans as historical records. Update active guidance,
  executable source, fixtures, and expected output together.
- Work only in `.claude/worktrees/issue-258-259`, branch `issues/258-259`.

## Review focus

- Commas inside calls, arrays, tuples, records, and closures must not become
  requirement separators; Task 1 exercises nested CEL expressions.
- Comments before/after the suffix comma and label must remain in source order;
  Task 1 exercises block/line comments and reparse fixed points.
- Label width, including Unicode identifiers, must participate in the existing
  100-column layout; Task 1 adds boundary cases.
- Syntax recovery must report invalid suffixes while preserving following
  declarations; Task 1 exercises recovered AST and live-parser rejection.
- LSP diagnostics must accept valid suffixes and locate a labelled non-Boolean
  predicate; Task 1 exercises `diagnostics_for_source`.

## File responsibilities

The code change owns these parser and formatter files:

- `adam-lang/src/ast_parser.rs`: requirement syntax, spans, AST tests.
- `adam-lang/src/ast.rs`: requirement contract; retain existing fields.
- `adam-lang/src/fmt.rs`: suffix emission, gap comments, layout, formatter tests.
- `adam-lang/src/lib.rs`: canonical shipped grammar.
- `adam-lang/tests/contract_regressions.rs`: malformed syntax and frontend parity.
- `adam-lang/tests/formatter_layout.rs`: suffix-width boundary regressions.
- `adam-lsp/src/diagnostics.rs`: language-server regression tests.

Executable fixture and contract updates also touch:

- `adam-lang/src/parser.rs`, `adam-lang/src/trivia.rs`,
  `adam-lang/src/typecheck.rs`.
- `adam-lang/tests/container_cells.rs`, `adam-lang/tests/module_compile.rs`,
  `adam-lang/tests/composition.rs`.
- `adam-lang-book/book-src/outputs.md`,
  `adam-lang-book/book-src/reference.md`,
  `adam-lang-book/tests/tutorial.rs`.
- `adam-web-ui/src/build.rs`, `adam-web-ui/src/binding/tests.rs`,
  `adam-web-ui/src/binding/dioxus_tests.rs`,
  `adam-web-ui/src/inspector/tests.rs`.
- `begin/src/app_tests.rs`, `cel-euclid/examples/adam_geometry.rs`.

The VS Code TextMate grammar already recognizes commas and identifiers and has
no prefix-label-specific rule. Do not invent a global comma-identifier rule
that would misclassify CEL arguments. Inspect/verify its existing tokenization;
change editor source only if that check exposes a real incompatibility.

The design/delivery work owns:

- The approved spec linked in this plan.
- `docs/superpowers/2026-12-01-requirement-labels-and-language-levels-handoff.md`.
- The existing #258/#259 issue threads, #275 coordination, and three follow-up
  issues described in Task 2.

## Task 1: Change labels across syntax, formatting, and consumers

**Interfaces**

- Consume the existing
  `parse_requirement(&mut self, cursor: &mut TokenCursor) -> Result<ast::RequirementDecl>`
  in `adam-lang/src/ast_parser.rs`.
- Preserve `RequirementDecl::{name, name_span, body, span}` and all existing
  side-table APIs.
- Preserve
  `write_requirement(out: &mut String, source: &FormattingSource<'_>, req: &ast::RequirementDecl, depth: usize)`.
- Consume `emit_decl_gap` for the expression-to-name comma and the final
  name/expression-to-semicolon comment gap.
- Consume `diagnostics_for_source(source: &str) -> Vec<Diagnostic>` in LSP tests.

- [ ] **Step 1: Invoke algorithm research and test-driven development.**
  Confirm that existing parser, gap-scanning, and expression-layout helpers
  cover the change; no new algorithm, dependency, or data structure is needed.

- [ ] **Step 2: Write the failing parser contract cases.**
  Change these existing tests' source to comma suffixes, retaining their
  observable metadata/ordering assertions:
  `parse_out_with_requirements_in_declaration_order`,
  `requirement_names_are_metadata_for_explicit_labels_only`, and
  `duplicate_requirement_labels_are_rejected_per_declaration`.
  Their assertions continue to establish ordered label text, missing entries
  for unlabelled requirements, declaration-local duplicates, and runtime IDs.
  Add `requirement_suffix_rejects_invalid_labels_and_preserves_recovery`
  in `contract_regressions.rs`, using these invalid requirement bodies:

  ```rust
  [
      "@positive x > 0;",
      "x > 0, \"positive\";",
      "x > 0, @positive;",
      "x > 0,;",
      "x > 0, positive, another;",
  ]
  ```

  For each, the live parser returns `Err`; the AST parser reports a syntax
  error rather than accepting a valid declaration. Put a valid declaration
  after each malformed owner and assert that recovery retains it.
  Exercise all three owner kinds across the cases.

- [ ] **Step 3: Run the parser cases and confirm RED.**
  Run `cargo test -p adam-lang requirement` and the focused new contract test.
  Confirm failures come from the old prefix grammar, not test setup.

- [ ] **Step 4: Add failing formatting and LSP regressions.**
  In `fmt.rs`, add
  `requirement_suffix_preserves_comments_and_formatting_fixed_point`:
  place distinct block comments before the comma, after it, and before `;`,
  plus line comments that force the label or terminator onto another line.
  Assert each marker appears exactly once, in source order, and that
  `format_source(&formatted).unwrap() == formatted`.
  Include an unlabelled predicate's pre-semicolon comment.
  Include a sourceless AST format to establish canonical punctuation.

  In `formatter_layout.rs`, add
  `requirement_suffix_participates_in_exact_width_layout`: test a predicate
  at the 100-column boundary with an identifier suffix, then one column over;
  assert expected wrapping, no trailing whitespace, and fixed-point output.
  Repeat with a Unicode label, counting columns with `.chars().count()`.

  In `contract_regressions.rs`, add
  `requirement_suffix_follows_complete_nested_expressions`: parse and format
  predicates containing tuple/member access, call arguments, array literals,
  registered record fields, and a parenthesized closure call. Assert the
  intended label remains separate and frontend results agree.

  In LSP diagnostics tests, add
  `requirement_suffix_reports_the_label_and_predicate_range`:
  valid `x > 0, positive;` has no diagnostics; `x, positive;` yields one
  non-Boolean diagnostic containing `positive` whose range covers `x`.
  Derive the expected range from the fixed source's visible coordinates.
  Run each focused selector and record its expected failure.

- [ ] **Step 5: Implement the shared parser and formatter change.**
  Parse the expression first, then an optional comma and required identifier,
  then `;`. Preserve expression, name, and full declaration spans.
  Emit expression first, reserve the suffix's character width plus semicolon,
  emit the comma/name gap with `emit_decl_gap`, then preserve the terminator
  gap using `req.span.end`. Do not add optional trailing separators.
  Keep the existing AST layout; update grammar and ownership contracts.

- [ ] **Step 6: Migrate active fixtures and documentation coherently.**
  Update the files in the responsibility list from `@name expression;` to
  `expression, name;`, including expected formatted text and diagnostic
  coordinates. Preserve the purpose of each existing test.
  Update requirement-label prose and grammar in the book and public contracts.
  Do not rewrite Rust macro metavariables, npm package scopes, historical
  design records, or intentional rejected-syntax examples.

- [ ] **Step 7: Confirm GREEN and inspect the editor boundary.**
  Run `cargo test -p adam-lang`, `cargo test -p adam-lsp`, and
  `cargo test -p adam-lang-book`.
  Verify the existing TextMate grammar accepts the comma/identifier form
  without adding a label match to ordinary CEL argument lists.
  If editor source changes, run `npm run compile` and `npm test` from
  `editors/vscode-adam-lang`; restore missing dependencies only after a
  missing-dependency failure.

- [ ] **Step 8: Commit the coherent syntax change.**
  Run `cargo fmt --all`, review the diff, stage only the intended changes and
  any pending Scout memories, and commit with:
  `feat(adam-lang): move requirement labels after predicates`.
  Include the required Copilot coauthor trailer.

## Task 2: Publish the versioning rollout and delivery evidence

**Interfaces**

- Consume the approved design and Task 1's verified syntax.
- Produce linked implementation issues, a dated handoff, and a PR whose
  closing statements accurately distinguish implementation from design.
- Do not implement `LanguageLevel`, the preamble, or upgrade APIs in this PR.

- [ ] **Step 1: Create or reuse three follow-up issues after duplicate checks.**
  Link each to #259, the approved spec, and its actual prerequisites:

  1. **V1 source-language selection:** level 1, stable `language 1;` preamble,
     hybrid per-source options, fixed baseline, exact constraints, early
     malformed/unsupported diagnostics, source metadata, AST/formatter/module
     integration, and the spec's selection/constraint tests.
  2. **V1 language-selection integrations:** depends on selection; carries the
     same per-source policy through LSP/editor and application hosts, refreshes
     caches on configuration changes, preserves diagnostics, and documents
     supported levels. Link both v1 issues to #275 as release prerequisites.
  3. **Opt-in Adam upgrades:** depends on selection; specifies library preview,
     CLI/LSP entry points, no evaluation or silent writes, structural edits,
     idempotence, comments, stale checks, validation/manual actions, and honest
     multi-file failure reporting. Defer until before a second published level
     needs an upgrade path; do not invent level-2 syntax.

- [ ] **Step 2: Link issues and write the handoff.**
  Replace phase-only follow-up references in the spec with actual issue links.
  Record the completed label implementation, selected policies, deliberately
  deferred code, verification status, and remaining v1 blockers in the dated
  handoff. State explicitly that closing #259 completes its design deliverable.

- [ ] **Step 3: Run the complete pre-PR gates.**
  Run each command from the current worktree and retain its output:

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

  Require zero failures and compiler warnings, except Cargo's documented macOS
  `block v0.1.6` future-incompatibility notice. No installed-package consumption
  tests are added or run.

- [ ] **Step 4: Review the whole branch using the selected execution method.**
  Address in-scope findings immediately. Create linked issues for genuinely
  separate work. Rerun affected checks after repairs; do not rerun unrelated
  gates without a reason.

- [ ] **Step 5: Commit delivery records and open the PR.**
  Update verification and review evidence, format before committing, include
  pending Scout memories and the required coauthor trailer, then use `pr-open`.
  The PR body uses `Fixes #258` and `Fixes #259`, links the follow-ups and #275,
  and says version selection and the migration framework are not implemented.
  Verify the published PR and issue links. Reconcile the compound Doing entry
  only after every requested deliverable is complete.
