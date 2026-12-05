# Adam UI simplification handoff

This handoff records the approved graph extraction, sheet-state APIs, binding
redesign, and loan calculator for contributors continuing verification.
Implementation is committed on `worktree-issue-311`.

## Implemented

- `adam-graph-ui` owns graph rendering, channels, geometry policy, assets, and
  JavaScript tests. Begin and the live book import it directly. The controls
  crate doesn't depend on or initialize the graph.
- Sheet values use ordinary `Clone` with independent mutable-value semantics.
  Reusable checkpoints preserve editing priorities, pending changes, selected
  plans, and diagnostics without evaluating callbacks during restore.
- Requirement validity follows selected value dependencies and requirements on
  requirement inputs. Typed actions recheck validity and clone their arguments
  before releasing the model borrow and calling application code.
- The UI owner no longer reconstructs failed models. Optional in-memory history
  supports multiple undo/redo steps, committed text drafts, grouped gestures,
  cancellation, and distinct host notifications. Begin and the book own their
  document journals.
- Embedded sources retain physical Rust line origins. `parse_str_at` returns
  the existing typed parser result rather than the plan's proposed
  `anyhow::Result`, preserving owning diagnostic provenance.
- The graph-free `sheet-binding` example embeds a reversible loan model with
  stable zero/near-zero-interest calculations, explicit invalid estimates,
  display-only rounding, history, and a requirement-bound clipboard action.
  `docs/dioxus-integration.md` describes the resulting APIs.

## Verification

The following checks passed during implementation and integration:

| Check | Result |
| --- | --- |
| Workspace build, tests, and explicit doctests | Passed, including a separate explicit doctest run. |
| All five contributor Clippy configurations | Passed with `-D warnings`. |
| Workspace library rustdoc | Passed with `RUSTDOCFLAGS="-D warnings"`. |
| Calculator example in web/example and desktop feature modes | 11 tests passed in each mode; focused Clippy passed. |
| Graph JavaScript tests | 64 passed. |
| Begin JavaScript tests | 8 passed. |
| Numeric and text event JavaScript tests | 21 passed. |
| AddressSanitizer and ThreadSanitizer | Each passed 570 `adam-rs` library/integration tests on nightly with `-Zbuild-std` and explicit `aarch64-apple-darwin` target. |
| Begin rendered web checks | Graph replacement, Fit, zoom, and physical background panning passed; screenshot and DOM inspected. |
| Calculator rendered web checks | Initial values, both editing directions, rate/term priorities, invalid states, history, and actual clipboard success/permission denial passed. |
| Repeated-key gesture in the rendered calculator | Three increments formed one undo step; Escape restored the starting state without discarding redo. |
| Physical bound-slider interaction | Drag previews added no history; release committed one entry. Escape restored the starting value and preserved redo despite subsequent pointer movement and release. Redo and subsequent keyboard editing passed. |

Builds emitted only the permitted existing `block v0.1.6`
future-incompatibility notice.

## Review and slider repair

Task-scoped and whole-branch reviews found no outstanding code defects. The
calculator review's two guide corrections are committed.

The physical-slider gate exposed a cancellation defect after the initial
review: restoring the checkpoint left the upstream drag alive, allowing its
value callback to reopen a gesture and discard redo. Commit `abaf662` keys the
slider lifetime to the interaction-reset revision. A failing mounted regression
now covers the actual pointer transport, value callback, owner, and history.
Scoped source review and real browser drag/Escape/move/release verification
passed. The temporary browser harness was removed.

## Deferred and CI-only verification

The user explicitly deferred native rendered verification. Native launch created
an on-screen calculator window, but macOS denied Accessibility access (`-25211`)
and window capture. Native pixels, controls, and clipboard success/failure remain
unverified. A successful launch isn't rendered verification.

LeakSanitizer rejects the macOS target as unsupported. Linux CI must run the
existing sanitizer job after the authorized push. The extracted graph package
inherits the former Dioxus-package exclusion under
[DioxusLabs/dioxus#6190](https://github.com/DioxusLabs/dioxus/issues/6190);
core coverage isn't excluded.

## Deliberately excluded

History is session-local and uncapped. Durable serialization, document panic
recovery, amortization schedules, fees, extra repayments, and variable rates
remain outside this design. Inherited graph development-tool advisories remain
tracked in [#283](https://github.com/stlab/cel-rs/issues/283).
