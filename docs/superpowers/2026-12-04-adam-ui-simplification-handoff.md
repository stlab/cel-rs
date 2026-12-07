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

The following checks passed before the main integration, at `0667818`.
They are historical results, not validation of the merged tree:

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

The initial task-scoped and whole-branch reviews reported no outstanding code
defects. The later challenged Talos findings and their repairs appear below.
The calculator review's two guide corrections are committed.

The physical-slider gate exposed a cancellation defect after the initial
review: restoring the checkpoint left the upstream drag alive, allowing its
value callback to reopen a gesture and discard redo. Commit `abaf662` keys the
slider lifetime to the interaction-reset revision. A failing mounted regression
now covers the actual pointer transport, value callback, owner, and history.
Scoped source review and real browser drag/Escape/move/release verification
passed. The temporary browser harness was removed.

## Main integration, 2026-12-05

Merged `origin/main` at `8aa1e09` without rewriting the approved implementation.
The merge retains upstream semantic checking, explicit storage membership, and
the updated Scout module-checking memory. The calculator and integration guide
retain the loan, checkpoint, history, and typed-action redesign. Its application
type registration now propagates the upstream fallible registration result.

The auto-merged registry adapters and native template builders retain the
`Clone` bounds needed for independent checkpoints. Commits `abaf662` and
`0667818`, including the slider interaction-reset repair, remain ancestors.

Targeted post-merge verification passed:

- Library and integration tests for `adam-lang`, `adam-rs`, and `adam-web-ui`
  with default features disabled.
- All 11 calculator tests in each of web/example and desktop feature modes.
- All 90 `adam-lang` doctests.
- All-target downstream checks for `adam-lsp`, `begin`, and `ez-adam`.
- All-target Clippy for the three integration packages with `adam-web-ui/web`
  and `-D warnings`.
- `cargo fmt --all` and whitespace/conflict checks.

The controller must rerun the full workspace gates before opening the PR.
This integration did not rerun rendered UI verification, JavaScript suites,
workspace rustdoc, or sanitizers. No push or PR creation occurred.

## Challenged Talos repair wave, 2026-12-05

Review `6205532524` on #312 identified three behavioral failures and graph
knowledge citation drift after the passing `2ab3725` baseline. Focused regression
tests demonstrated each behavioral failure before production changes:

- Global-only slider release did not commit history.
- A dirty `OnCommit` draft of `50` stepped the old model value instead of the
  draft and could overwrite the accepted step on blur.
- Direct `SheetOwner::commit_gesture` returned `true` instead of the recorder's
  failure diagnostic.

The numeric source now owns capture-phase slider listeners and global
release/cancellation listeners. Its existing ordered channel forwards those
boundaries through the slider's shared gesture tracker. The mounted test releases
globally without also dispatching wrapper `pointerup`. The existing keyed slider
lifetime still retires movement after Escape and preserves redo.

Numeric stepping normalizes a dirty draft with its originating locale, uses the
existing next-zero-anchored-multiple operation, and consumes the draft before
submission. For example, `50` with step `3` becomes `51`, not the prior model's
next step. Repeated keys, blur, cancellation, invalid text, and blocked bounds
have focused coverage. Nudge availability uses the same draft origin.

The direct owner commit API returns `Result<Option<HostOutcome>, BindingError>`:
`None` means no accepted preview; `Some(RecordingFailed(...))` retains accepted
model/history and stops recording. It is not a request to retry. Reactive bindings
retain their boolean result and deliver that same diagnostic with the committed
change event. Both knowledge pages now cite the extracted graph sources and
verified live-book ranges. The conditional-failure page distinguishes its current
diagnostic-retention test from historical browser evidence.

Targeted verification passed on the repair tree:

- `adam-web-ui` with `--no-default-features --features web,example`: 199 library,
  three integration, and 93 documentation tests.
- All 11 calculator tests in each of web/example and desktop modes.
- All 22 numeric JavaScript tests.
- All-target `adam-web-ui` Clippy in web/example and desktop modes, with
  `-D warnings`; focused warning-denied library rustdoc.
- Format and whitespace checks.

Release web builds for `gesture_probe` and `sheet-binding` passed with explicit
`--features web,example,dioxus/web`. The shorter feature selection lacks the
Dioxus web launcher and failed compilation; no manifest workaround was added.
The temporary public-API probe source is removed after building; its artifact
remains at `target/dx/gesture_probe/release/web/public`. The calculator artifact is
at `target/dx/sheet-binding/release/web/public`. These builds do not verify rendered
interaction. The controller owns fresh browser checks, the complete workspace
gate, push, thread resolution, and the required Talos rerun.

## Delayed-geometry review repair

The follow-up review identified a terminal-ordering race in the pinned upstream
slider. Its initial pointer task awaits geometry, then reports a value even if
the pointer has already ended. The mounted regression held the real upstream
`get_client_rect()` future pending until after global release. On unchanged
`a1edbe3` production code, the model became `65` without an undo entry: the value
callback reopened an unfinished preview. The initial focused run executed three
tests, with one behavioral failure and two passes.

`NumericSlider` and `EditSlider` now serialize slider values through the numeric
editor's existing epoch-checked source alongside native gesture boundaries.
Value callbacks never infer a gesture start. A value arriving after release is
an ordinary committed edit, so the valid delayed click isn't lost or left open.
Native capture owns terminal events; duplicate framework terminals cannot race a
later interaction. The keyed upstream lifetime still retires pending work on
Escape, reset, and unmount.

Native capture also routes slider arrows through the existing checked numeric
nudge operation. Upstream keyboard value callbacks run before ancestor keydown,
so retaining upstream keyboard initiation would lose the first repeated step
from its undo group. Arrows use the numeric editor's next zero-anchored multiple;
Shift applies ten nudges within the same gesture. Release and blur finish the
group, and Escape discards it. Failed aspiration transport cancels admission and
reports its diagnostic rather than leaving other cells blocked.

The upstream lifecycle gap is tracked in
[DioxusLabs/dioxus-components#363](https://github.com/DioxusLabs/dioxus-components/issues/363).
The adjacent adapter comment states the condition for removing the workaround.
No dependency version or public Rust API changes.

Focused verification passed on this repair tree:

- All 11 slider cases, including delayed release, another pointer interaction,
  host notification/recording, unrelated-cell edits, undo/redo, pending Escape and
  reset, overlap rejection, and transport failure.
- All 202 library, three integration, and 93 documentation tests in web/example
  mode, plus all 11 calculator tests in each web/example and desktop mode.
- All 24 numeric JavaScript tests, including actual capture-phase arrow
  suppression, accelerated/repeated steps, blur, cancellation, stale epochs,
  and value/release ordering.
- Web/example and desktop all-target Clippy with `-D warnings`, focused
  warning-denied library rustdoc, formatting, and whitespace checks.

Both release-web artifacts are rebuilt with
`--features web,example,dioxus/web` at the paths recorded in the preceding repair
section. The temporary public-API probe source is removed after building.
These builds aren't rendered verification. The controller still owns fresh
browser interaction, full workspace gates, final-head review, push, thread
resolution, and CI. Earlier full-gate and CI results don't validate this repair.
The user-explicit native rendered verification deferral remains unchanged.

## Rejected delayed-slider review repair

The next review found that a rejected slider could submit delayed geometry into
another slider's same-cell gesture. Its release cleared local rejection even
though upstream still held a pending value callback. Two mounted regressions
hold the real upstream geometry future pending, deliver rejected admission and
global release, then resume geometry. On unchanged `fd7e6ea` production code,
both fail: the late value changes the finished owner's model from `20` to `65`,
or adds three host notifications to the still-active owner's preview.

Rejected participation now stays rejected for its callback lifetime. A failed
Begin creates fresh participation and advances only that control's reset
revision. The existing source epoch and keyed upstream-slider lifetime retire
its pending work; old callbacks retain their rejected participation. This
doesn't cancel the admitted owner or change its history. Admitted post-release
clicks still commit through the preceding repair's ordered value path.
The adjacent explanation retains
[DioxusLabs/dioxus-components#363](https://github.com/DioxusLabs/dioxus-components/issues/363)
and requires verified upstream pending-geometry cancellation before simplifying
the workaround. No dependency or public API changes.

Both regressions now pass. They assert unchanged model and host notifications,
one uncontaminated committed transaction group, recorded values, a fresh
admitted edit through the formerly rejected control, and two-step undo/redo.
They exercise the rejected pointer as a distinct nonprimary touch while another
pointer owns the cell. The fixture explicitly models independently delivered
native capture and renderer transports; no production delays or timing guesses
are introduced.

Focused verification passed on this repair tree:

- All 204 library, three integration, and 93 documentation tests in web/example
  mode, including all 13 slider cases and both combined regressions.
- All 11 calculator tests in each web/example and desktop mode.
- All 24 numeric JavaScript tests.
- Web/example and desktop all-target Clippy with `-D warnings`, warning-denied
  package library rustdoc, formatting, and whitespace checks.

The public-API gesture probe and calculator release-web bundles are rebuilt at
`target/dx/gesture_probe/release/web/public` and
`target/dx/sheet-binding/release/web/public`, using
`--features web,example,dioxus/web`. Their generated entry points reference
existing nonempty JavaScript and WebAssembly assets. The exact temporary
`adam-web-ui/examples/gesture_probe.rs` source is removed after building.
These builds don't establish rendered correctness. The controller still owns
fresh browser checks, full workspace gates, final-head review, push, thread
resolution, and CI. Earlier full-gate and CI results remain historical.
The user-explicit native rendered verification deferral remains unchanged.

## Calculator refinements, 2026-12-06

The calculator publishes complete numeric edits immediately. Focused typing,
arrow steps, and nudge clicks share one undo group until blur or Enter. Further
editing after Enter starts another group without refocusing. Escape cancels the
group and preserves redo. Incomplete text stays local. Nudge clicks keep input
focus, and sequential keyboard focus skips the increment/decrement buttons.
Undo, Redo, and Copy summary use the shared button styling.

The annual nominal rate uses `EditSlider` with quarter-point steps and the
sheet's inclusive `0.0..=25.0` filter. Typed values outside the range clamp to
its bounds. Registering the example's custom scalar codec preserves the live
range metadata needed by the slider and nudges.

Browser verification exposed a rejected display update when repeated slider
events advanced the native source sequence without changing the model text.
Every accepted frame now retries the latest display with its accepted sequence,
while the existing epoch, sequence, and composition guards remain in force.
A mounted regression delays renderer display delivery and verifies synchronized
text plus separate undo groups for the preceding text edit and slider gesture.
Nudge availability also refreshes after draft publication, disabling outward
steps at the model's bounds.

Targeted verification passed: 206 UI library tests, 17 calculator tests in
desktop mode, 93 UI documentation tests, 26 numeric JavaScript tests, all-target
desktop UI Clippy, workspace library rustdoc with warnings denied, formatting,
and whitespace checks. The release web build passed. Physical browser checks
verified noncommitting nudges, focus retention, mixed typing/nudging, rate
clamping, bound-button state, slider/text synchronization, quarter-point slider
arrows, and separate text/drag undo and redo. The rendered layout was inspected.
These checks do not replace the full pre-push workspace gate or establish native
rendered correctness.

The subsequent pre-push workspace gate also passed: workspace build, tests,
explicit doctests, all five contributor Clippy configurations, both UI Clippy
feature modes, both calculator feature modes, warning-denied workspace rustdoc,
graph and Begin JavaScript tests, and formatting/whitespace checks. Linux CI
must validate the published commit separately.

## Exact-bound nudge repair, 2026-12-06

Docs CI at `99fc7a8` exposed a stale nudge button after typing an exact range
endpoint. Draft publication rendered before model synchronization; when the
accepted model text matched the draft, synchronization didn't publish another
display change. Bound rendering now reads the controlled canonical value
directly while retaining local dirty-draft precedence for deferred edits.
The mounted rate regression failed before this repair and passes for both exact
endpoints and clamped values. The integration guide now uses a zero-month term
for its invalid-estimate undo/redo procedure and explains live edits and clamping.

Fresh workspace build/tests/doctests, all five contributor Clippy configurations,
both UI Clippy/calculator feature modes, warning-denied workspace rustdoc,
JavaScript suites, formatting, and whitespace checks passed. The live-book WASM
was rebuilt; all 14 slide unit tests and all 33 Chromium browser tests passed,
including the exact-bound test that failed in Docs CI. These local checks
recorded 4,457 Rust passing executions and zero failures. Native rendered
interaction and clipboard validation remain explicitly user-deferred.

## Deferred and CI-only verification

The user explicitly deferred native rendered verification. Native launch created
an on-screen calculator window, but macOS denied Accessibility access (`-25211`)
and window capture. Native pixels, controls, and clipboard success/failure remain
unverified. A successful launch isn't rendered verification.

LeakSanitizer rejects the macOS target as unsupported. Linux CI, including its
sanitizer job, passed at `2ab3725`; that result is historical for this repair wave.
The controller must obtain fresh CI after the next authorized push. The extracted graph package
inherits the former Dioxus-package exclusion under
[DioxusLabs/dioxus#6190](https://github.com/DioxusLabs/dioxus/issues/6190);
core coverage isn't excluded.

## Deliberately excluded

History is session-local and uncapped. Durable serialization, document panic
recovery, amortization schedules, fees, extra repayments, and variable rates
remain outside this design. Inherited graph development-tool advisories remain
tracked in [#283](https://github.com/stlab/cel-rs/issues/283).
