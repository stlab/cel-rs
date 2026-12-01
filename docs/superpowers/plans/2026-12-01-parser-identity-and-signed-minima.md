# Parser identity and signed minima implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix #155 and #175 without changing CEL or Adam grammar.

**Architecture:** Separate identifier emission from generic operator emission.
Share signed literal conversion between syntax validation and runtime parsing,
then remove ez-adam's obsolete export limitation.

**Tech Stack:** Rust 2024, existing CEL/Adam parsers, Cargo.

**Spec:** [Approved design](../specs/2026-12-01-parser-identity-and-signed-minima-design.md).

## Global Constraints

- Preserve strict Wirth-style LL(1), single-token lookahead, operator precedence,
  postfix behavior, numeric suffixes, source diagnostics, and existing scope lookup.
- Do not introduce dependencies or compatibility layers.
- Continue rejecting positive overflow, values below signed minima, and negative
  unsigned patterns.
- Use contract-derived tests, adjacent declaration contracts, and checked signed
  arithmetic. Preserve unrelated work and include the required commit trailer.

## Review Focus

- Source-less AST formatting must distinguish names from operators.
- A binding named `range_full` must not change operator/identifier AST identity.
- Signed minima must work for every signed width and nondecimal spellings.
- Negation must not change postfix precedence or bypass ordinary custom dispatch.
- Generated multi-cell predicates must parse and execute with minimum keys.

## Task 1: Distinguish identifiers and zero-input operators

**Files:** `cel-parser/src/{parser_context,ast,lib,fmt,compile}.rs`,
`cel-parser/tests/better_code_contracts.rs`, and directly affected AST consumers.

**Interfaces:**
- Consume existing `ParserContext::apply_op`.
- Add `ParserContext::push_identifier(&mut self, lookup: &OpLookup,
  name: &str, span: Span) -> crate::Result<()>`.
- Preserve `apply_op` parameters; zero arity now denotes an operator, not a name.

- [ ] Add failing tests asserting `range_full` parses as `Expr::Ident` and `..`
  as `Expr::Op { name: "range_full", operands: [] }`; test both formatting paths
  without source-text spelling and compile with an external `range_full` binding.
- [ ] Run `cargo test -p cel-parser --test better_code_contracts` and record RED.
- [ ] Implement both context methods, migrate identifier call sites and direct
  consumers, and remove the source-text formatter workaround. Preserve dispatch.
- [ ] Run `cargo test -p cel-parser` and `cargo test -p adam-lang`; require GREEN.
- [ ] Run `cargo fmt --all` and commit the focused fix with `Fixes #155`.

## Task 2: Accept signed minima and export minimum keys

**Files:** `cel-parser/src/lib.rs`, `adam-lang/src/{token_cursor,parser,
ast_parser,fmt}.rs`, `adam-lang/src/module/{analysis,compile}.rs`,
`ez-adam/src/codegen/{ast_builder,mod}.rs`, and their
existing test suites.

**Interfaces:**
- Add `cel_parser::validate_literal_pattern(lit: &lex_lexer::Literal,
  negated: bool) -> Result<()>`; retain `validate_literal` for unsigned tokens.
- Share internal conversion with `Parser::parse_literal_pattern`.
- Add `cel_parser::literal_pattern_expr(lit: &lex_lexer::Literal,
  negated: bool, span: ExprSpan) -> Result<Expr>` for retained branch keys in
  Adam module analysis and lowering.
- Preserve `ConditionalBranch::{literal,negated,literal_span,span}`.
- Preserve `generate_adm2` signature; remove `UnrepresentableBranchLiteral`.

- [ ] Add failing tests for `-9223372036854775808i64` branch selection and
  ez-adam single-key/multi-cell export round trips. Cover all signed widths,
  unsuffixed i32, radix spelling, positive overflow, below-minimum values,
  unsigned/non-numeric negation, and formatting/reparse.
- [ ] Run focused tests in the three crates and record RED for the new cases.
- [ ] Implement sign-aware conversion using existing normalized literal digits
  and standard numeric parsing. Preserve spans and existing float behavior.
- [ ] Route Adam pattern validation through the shared public function.
- [ ] Support directly negated minimum literals in CEL expressions while
  preserving postfix precedence and existing ordinary unary dispatch. Add
  regressions distinguishing `-literal.member()` from `(-literal).member()`.
- [ ] Remove ez-adam's minimum-key rejection, obsolete error variant, and stale
  contracts; replace rejection tests with successful runtime round trips.
- [ ] Run `cargo test -p cel-parser -p adam-lang -p ez-adam --no-default-features`;
  require GREEN, then format and commit with `Fixes #175`.

## Task 3: Verify and deliver

- [ ] Run all ten repository pre-PR gates: formatting; workspace build, tests,
  and doctests; workspace clippy excluding begin; begin and ez-adam clippy each
  with and without default features; rustdoc with `-D warnings`.
- [ ] Review the final branch, fix in-scope findings, and rerun affected checks.
- [ ] Update this plan and add the required dated handoff with verified status.
- [ ] Open a PR linking both issues; include any uncommitted Scout memories.
- [ ] Reconcile the parent Doing ID only after both fixes and delivery complete.

## Algorithm research note

Identifier/operator separation is parser-specific emission logic; no new
algorithm or data structure is needed. Signed conversion uses normalized digits
from the existing lexer and Rust's checked numeric parsing, with O(n) time and
space for n literal characters. Do not accumulate a positive signed magnitude
before negating it: that intermediate cannot represent the minimum value.
Existing expression traversal and scope lookup remain unchanged.
