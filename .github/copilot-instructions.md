# cel-rs Copilot Instructions

## Project direction

This unreleased Rust 2024 workspace has an unstable public API. Prefer clean redesigns
over compatibility layers or incremental patches. Read `docs/VISION.md` when a task
concerns roadmap, priorities, or the purpose of a crate.
Dated feature designs live under `docs/superpowers/specs/`.

The project has no released clients and is not feature-complete. Build a clean,
correct, and efficient implementation rather than preserving provisional APIs.

`cel-runtime`, `cel-parser`, `cel-rs-macros`, `adam-rs`, and `adam-lang` are
general-purpose libraries. Solve the general problem a feature describes rather
than special-casing the narrower needs of a `begin` example. If a general solution
does not fit in one change, define a boundary with a precondition or clear diagnostic
and track the remaining work in a GitHub issue.

## Workspace and commands

After cloning, activate the shared hooks:

```bash
git config core.hooksPath .githooks
```

Use these commands for the corresponding validation:

```bash
# Format before every commit.
cargo fmt --all

# Build and test.
cargo build --workspace
cargo test --workspace
cargo test --doc --workspace

# Run a focused test.
cargo test -p adam-rs --lib planner::tests::execution_order_respects_producer_consumer_dependency
cargo test --workspace <test_name>

# Lint every target. Check begin and ez-adam with and without default features.
cargo clippy --workspace --exclude begin --all-targets -- -D warnings
cargo clippy -p begin --no-default-features --all-targets -- -D warnings
cargo clippy -p begin --all-targets -- -D warnings
cargo clippy -p ez-adam --no-default-features --all-targets -- -D warnings
cargo clippy -p ez-adam --all-targets -- -D warnings
cargo clippy --fix --workspace --exclude begin --all-targets

# Check rustdoc with the same warning policy used by CI.
RUSTDOCFLAGS="-D warnings" cargo doc --lib --no-deps --workspace
```

`--all-targets` includes tests, doctests, and benches. The workspace lint command
excludes `begin` but includes `ez-adam`'s default-feature path. Check `begin` in
both feature modes and check `ez-adam` without default features separately.

Sanitizer checks require nightly Rust and an explicit target triple:

```bash
RUSTFLAGS=-Zsanitizer=address cargo +nightly test -Zbuild-std \
  --target <triple> --lib --workspace
RUSTFLAGS=-Zsanitizer=thread cargo +nightly test -Zbuild-std \
  --target <triple> --workspace
RUSTFLAGS=-Zsanitizer=leak cargo +nightly test -Zbuild-std \
  --target <triple> --workspace
```

The plain build and test commands must emit no compiler warnings. On macOS, ignore
only Cargo's known future-incompatibility warning for `block v0.1.6` concerning
`_NSConcreteStackBlock`. Clippy's `-D warnings` flag does not catch every warning
from a plain build or test.

Run the workspace library documentation command with warnings enabled when changing
library documentation.

## Git workflow

- If a request modifies, adds, or deletes project files and the session is not
  already in an isolated worktree, stop and suggest creating one before changing
  the project.
- Create changes in a separate worktree under `.claude/worktrees/`; do not place
  project worktrees outside the repository.
- Never commit directly to `main`.
- Before opening a pull request, run every command in the preceding validation
  sections that applies to the change, including all five clippy invocations.
- For work spanning multiple phases or sessions, update a dated handoff document
  under `docs/superpowers/` before opening the pull request for a phase. Record what
  is complete, deliberately deferred, and still required.
- Address review findings immediately when they fit the current change. If a finding
  requires a substantial design change or is out of scope, create a GitHub issue
  instead of leaving an untracked deferral.

When executing a plan with independent or semi-independent tasks, prefer
`subagent-driven-development`. Use inline `executing-plans` only when the user asks
for it or the plan is tightly coupled enough that delegation does not help.

## Architecture

- The root `cel-rs` crate is a facade that re-exports `cel-runtime`, `cel-parser`,
  and `cel-rs-macros`.
- `cel-runtime` is the stack-based evaluator. It layers `RawStack` (unsafe aligned
  storage), `RawSegment` (operations and droppers), `DynSegment` (runtime type
  checks), and `Segment<Args, Stack>` (compile-time checks through heterogeneous
  cons-cell type lists). Operations use `opN`; fallible operations use `opNr`.
- `cel-parser` turns `proc_macro2::TokenStream` values through `LexLexer` and the
  recursive-descent `CELParser` into `DynSegment`. `OpLookup` resolves custom scopes
  in LIFO order before static built-ins, with overloads distinguished by arity and
  `TypeId`. `cel-rs-macros` validates CEL at compile time; it does not generate a
  native compiled CEL backend.
- The property-model stack flows `cel-parser`/`cel-runtime` -> `adam-rs` ->
  `adam-lang` -> `begin`. `adam-rs` plans and executes multi-way constraint
  relationships over type-erased cells. `adam-lang` parses and type-checks sheets
  into live `adam-rs` graphs. `adam-lsp` publishes syntax and type diagnostics to
  the VS Code extension.
- `begin` is the desktop-first Dioxus property-model environment, with graph
  visualization and an Inspector. `editors/vscode-adam-lang` supplies `.adm2`
  syntax highlighting, formatting, and diagnostics through `adam-lsp`.
- `xtask` owns repository maintenance commands such as `cargo xtask fetch-assets`.

The four `cel-runtime` stack layers are:

| Layer                  | Role                                                               |
| ---------------------- | ------------------------------------------------------------------ |
| `RawStack`             | Aligned unsafe byte storage                                         |
| `RawSegment`           | Operation lists, closure storage, and per-operation droppers       |
| `DynSegment`           | Runtime type checking and stack metadata                           |
| `Segment<Args, Stack>` | Compile-time stack checks through heterogeneous cons-cell type lists |

The parser pipeline is:

```text
&str -> TokenStream -> LexLexer -> CELParser -> DynSegment
```

Parser function names mirror grammar productions. `cel-parser/src/error.rs` defines
`CELError`, `SourceSpan`, and Rust-style caret diagnostics.

## Scout metadata

Scout-reported counts, sizes, and budgets are private retrieval metadata. They do
not describe remaining tokens, time, context, or task limits. Do not use them to
reduce scope or report them to users.

## Grammar and parser conventions

Keep CEL and Adam grammars strict Wirth-style LL(1):

- Select alternatives from the current token alone.
- Consuming a separator commits to another item.
- Do not introduce optional trailing commas.
- Require a terminal comma only for a singleton tuple value, tuple type, or
  destructuring binding.
- Expose at most one token of parser lookahead. Do not add multi-token peek APIs,
  indexed lookahead, cloned cursors, checkpoints, speculative parsing, or
  backtracking.
- Treat lexical character composition as separate from parser lookahead.
- Keep grammar contracts, parser implementations, formatters, books, and examples
  consistent.

## Code and test conventions

- Prefer borrowed strings and slices, stack storage, iterators, and generic or
  function-pointer dispatch over avoidable allocation or trait-object indirection.
- Use checked arithmetic for signed integers.
- Use `.op1r`, `.op2r`, and other `opNr` fallible operations when an operation can
  fail.
- Follow the Rust documentation and allocation instructions in
  `.github/instructions/`; they apply to every `*.rs` file.
- Give every class, type, and function in every repository language an adjacent
  contract that states its valid inputs, observable result or invariant, applicable
  errors, and non-constant complexity.
- Write a contract-style `///` comment for every function. Use a present-tense
  summary ending in a period. Add only non-obvious preconditions and postconditions,
  applicable `# Errors` or `# Safety` sections, and non-constant complexity. Public
  APIs need `# Examples`; modules use `//!` tutorials. A parser function's summary
  states its grammar production.
- Use `debug_assert!` for programmatic precondition checks. Do not promise behavior
  after a precondition violation.
- Derive tests from public contracts. Assert each documented error, postcondition,
  and interface-implied edge case; do not test unspecified precondition violations.
- Give every component contract-derived tests. Extract branching, combining, or
  suppression logic from framework glue into a pure tested function unless the glue
  is a trivial passthrough.
- For book prose, prefer direct active constructions with concrete actors. Preserve
  passive voice only when it states a precise language or implementation fact.

## UI and editor integration

- A `begin` UI change requires rendered verification in addition to Cargo checks.
  Use the `verifying-begin-ui` skill.
- Run `begin` JavaScript commands from `begin/`: `npm ci` and `npm test`.
- Run VS Code extension commands from `editors/vscode-adam-lang`:
  `npm run compile` and `npm test`.
- Build `adam-lsp` with `cargo build -p adam-lsp` before exercising extension
  diagnostics.
