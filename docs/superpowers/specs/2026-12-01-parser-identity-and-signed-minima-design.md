# Parser identity and signed minima

This design guides contributors fixing #155 and #175. It changes AST construction
and numeric validation without changing CEL or Adam grammar.

## Goals and constraints

Distinguish a bare identifier named `range_full` from full-range syntax without
consulting source text. Accept signed integer minima in conditional branch keys
and in directly negated numeric expressions used by ez-adam exports.

Preserve strict Wirth-style LL(1), single-token lookahead, operator precedence,
postfix behavior, numeric suffixes, source diagnostics, and existing scope lookup.
Continue rejecting positive overflow, values below signed minima, and negative
unsigned patterns. Do not introduce dependencies or compatibility layers.

## Approaches

The approved approach separates identifier emission from operator emission and
shares sign-aware numeric conversion. Source-spelling heuristics leave AST
consumers ambiguous; an i64-only exception leaves other signed widths broken.
Neither alternative addresses the library-level problem.

## Design

Add a dedicated identifier operation to `ParserContext`. `AstContext` emits
`Expr::Ident` only for identifiers and `Expr::Op` for operators, including
zero-operand `range_full`. Runtime identifier emission retains scope lookup.
Update direct consumers and replace the formatter's source-text workaround.

Validate a negative integer's combined sign and magnitude against its declared
type. Share this conversion between CEL literal-pattern parsing and Adam's
syntax validation. Preserve Adam's separate sign/token representation.

Support directly negated integer minima in expressions without making unary
negation bind more tightly than postfix operators. Preserve existing behavior
for ordinary unary expressions and custom operator dispatch.

Remove ez-adam's obsolete minimum-key rejection and its error variant after
single-key and decomposed multi-cell exports pass parse-and-execute round trips.
Tests cover all signed widths, radix spellings, boundary errors, formatting,
AST compilation, and precedence.

## Approval

The user approved implementation provided no grammar changes are required.
The fixes use the existing productions unchanged.
