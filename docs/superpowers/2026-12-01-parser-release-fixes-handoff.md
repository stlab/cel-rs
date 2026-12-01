# Parser release fixes handoff

This handoff records the #155 and #175 fixes for contributors continuing the
v1.0 release work. The branch is `fix/155-175`, based on `origin/main` at
`248719534efdb5a6e6a20eccd0a94a3fc83456a6`, after merged PR #300.
See the [design](specs/2026-12-01-parser-identity-and-signed-minima-design.md)
and [implementation plan](plans/2026-12-01-parser-identity-and-signed-minima.md).

## What's done

#155: `ParserContext::push_identifier` separates name references from operator
emission. Full-range syntax produces a zero-operand `Expr::Op`; a binding named
`range_full` produces `Expr::Ident`. Formatting no longer inspects source-token
spelling to distinguish them. Retained-AST compilation no longer sends the
operator through external identifier resolution. Existing runtime scope lookup
remains unchanged.

#175: CEL accepts directly negated signed minima for all supported signed
integer widths, including default i32 and radix spellings. Literal-pattern
validation and retained-pattern conversion share the same conversion. Adam
syntax validation, module analysis, and lowering use it. Ez-adam exports both
single-key and decomposed multi-cell conditions containing `i64::MIN`.
The obsolete `UnrepresentableBranchLiteral` error is removed.

Neither fix changes grammar, lookahead, postfix precedence, or ordinary custom
unary dispatch. Positive overflow, values below signed minima, and negative
unsigned patterns remain errors. A follow-up regression preserves the minus
token's diagnostic span for invalid negation.

## Verification

Both bugs have regressions observed failing before their fixes. At source
commit `5f057fed89f082c14a14c7d1fc1909e90e93535e`, all ten repository gates pass:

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

The workspace run reports 3,533 passes and one intentional subprocess-helper
ignore. The separate doctest run reports 602 passes. Build and test compiles
emit no compiler warnings; Cargo reports only the permitted macOS
`block v0.1.6` future incompatibility.

## Deliberately deferred

No implementation work for these two issues is deliberately deferred.
This branch does not address other v1.0 issues or change release versioning.

## What's left

Complete and publish the independent whole-branch review, address any findings,
and merge the PR after approval. Keep the worktree for review follow-up.
Use the PR's review and checks for the final pushed-head status rather than
treating this source-snapshot validation as evidence for later code changes.
