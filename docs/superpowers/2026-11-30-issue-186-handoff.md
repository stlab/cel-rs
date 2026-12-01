# Issue #186 completion handoff

This handoff records the solver behavior and verification needed to finish
[#186](https://github.com/stlab/cel-rs/issues/186). It helps the next contributor
separate completed solver work from the remaining v1 release work.
[#299](https://github.com/stlab/cel-rs/pull/299) tracks the final review,
publication, and merge state.

## Implemented behavior

The [approved design](specs/2026-11-30-issue-186-completion-design.md) and
[implementation plan](plans/2026-11-30-issue-186-completion.md) extend the existing
seedfill work with dependency-ordered conditional evaluation.

- Validation derives stable guard batches from the static dependency graph.
  Pure method cycles remain valid; guard feedback still returns a dependency
  cycle with the existing diagnostic path.
- Each batch stages only its input prerequisites under previously selected
  branches. The final plan still checks prerequisite provenance before commit.
- The approved example produces `(a, guard, result) = (13, 113, 2)` on activation,
  retains `a`'s aspiration of 11, and restores `(11, 111, 1)` on release.
  Native and authored-language tests repeat both transitions.
- Same-value forcing, reversed registration, computed and multi-input subjects,
  longer chains, filtered bounds, and shared branch ownership have regressions.
- Zero-input producer owners activate before input-backed guards. Keyed and
  default constant-subject regressions verify their downstream effective values.
- Each phase retains immutable preparation, not evaluated values or decisions.
  Cached/fresh tests cover lifecycle, prerequisite failures, phase-local
  invalidation, shared signatures, and structural rebuilds.

## Decisions and compatibility

Four old tests expected conflicts when an upstream conditional changed a guard
producer or filter argument. They now assert settled effective values, as the
approved semantics require. Stale-seed provenance conflicts remain tested.

The approved shared-owner contract also relaxes registration: multiple
conditionals may refer to one relationship, which stays active when any owner
selects it. Duplicate references within one conditional remain errors.

The runtime retains strength-based, value-blind method selection, remembered
forcing priorities, existing propagation commit boundaries, and filter-failure
diagnostics. It does not iterate whole-sheet propagation to convergence.

## Verification

The following checks have passed without warnings:

- `cargo test --locked -p adam-rs`
- `cargo clippy --locked -p adam-rs --all-targets -- -D warnings`
- `cargo test --locked -p adam-lang conditional_chain_observes_forced_effective_values`
- `cargo test --locked -p cel-euclid --features adam --test crop_straighten_math --test composition`
  (12 tests)

All ten local workspace gates passed on committed snapshot `fe49851` in a
separate clean validation worktree:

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

The only warning was Cargo's documented macOS `block v0.1.6`
future-incompatibility warning for `_NSConcreteStackBlock`, confirmed with
`cargo report future-incompatibilities --id 1`. The clean snapshot excludes
the unrelated dependency edits in the implementation worktree. Linux and
browser-specific CI checks remain GitHub Actions' responsibility.

The final Talos review found a missing activation dependency for zero-input
producer owners. A public-API regression reproduced a stale downstream result
before the fix and passed afterward, together with the complete `adam-rs` suite.
The PR records the final fixed-head workspace validation and review evidence.

## Deliberately separate work

[#298](https://github.com/stlab/cel-rs/issues/298) owns the v1 crop/straighten
simplification, starting from `fitting_scale()`. The selected policy preserves
the inner center and shrinks uniformly about it. The existing crop/composition
tests remain unchanged; they cover resize, rotation, reversal, and checked
numeric failures. They do not prove arbitrary nonlinear containment or implement
nearest-position fitting.

Sibling ordering, deterministic folding, seed-cycle rejection, self-referencing
diamonds, and the existing geometry coverage remain part of the earlier Phase B
work. This change completes the agreed remaining conditional boundary rather
than replacing those algorithms.

## Remaining release work

The v1 milestone is not complete. In addition to #298, it still includes
#155, #175, #239, #258, #259, #274, and #275. Merge the focused #186 PR only
after its review and required CI checks pass.
