# v1 release handoff

> Historical snapshot. For verified issue status and remaining work, use the
> [2026-12-12 outstanding-items handoff](2026-12-12-outstanding-items-handoff.md).
> This document is committed; its original status record describes the snapshot.

**Snapshot:** 2026-11-16  
**Repository:** `main` at `4833ff22`  
**Milestone plan:** [`2026-09-16-v1.0-milestone-plan.md`](2026-09-16-v1.0-milestone-plan.md)

Use this handoff to resume the remaining v1.0 release work. The milestone plan
remains the source of scope and rationale, but some status text predates merged
PRs. Check GitHub issue and PR state before acting.

## Completed release gates

- **Capture and playback:** #271 closed; PR #277 merged.
- **Framework integration:** #272 closed.
- **Propagation outcomes:** #273 closed.
- **Conditional forced priority:** #219 closed; PR #285 merged.
- **Tuple-selector diagnostic spans:** PR #287 merged. This fixes malformed
  numeric tuple-selector diagnostics; it does not close #155's identifier and
  range ambiguity.
- **Scout memory and Playwright artifacts:** PRs #288 and #289 merged. The
  repository ignores generated `.playwright-mcp/` artifacts.

The PRs #277, #285, and #287–#289 are merged. Their checks do not replace the
fresh release-candidate verification required by #275.

## Open v1 issues

The v1.0 milestone still has these open issues:

- **#186:** Generalize seedfill beyond self-referencing chains.
- **#155 and #175:** Resolve CEL identifier/range ambiguity and the minimum
  signed branch-literal gap.
- **#258 and #259:** Settle requirement-label syntax and design language
  versioning and upgrade tooling. Coordinate these before source-breaking
  language changes; #259 is a design and rollout plan, not a tooling
  implementation.
- **#239 and #274:** Complete Adam LSP diagnostics and nonexecuting
  application-provided type/operation metadata.
- **#275:** Verify external Rust consumption and publish the supported release
  contract. Treat this as the final release gate after implementation work.

## Resume with #186

The existing Phase B design is approved:
[`2026-09-28-adam-rs-planner-generalization-phase-b-design.md`](specs/2026-09-28-adam-rs-planner-generalization-phase-b-design.md).
It settles deterministic sibling selection and folding, nested output-set
validation, and explicit seed-cycle errors. Phase B's implementation merged in
#240.

The remaining #186 acceptance is not covered by that design: it explicitly
defers the two-dimensional rectangle-containment stress test. The #219 handoff
also records an unresolved guard boundary: registering an independent guard
before forcing activation can make remembered-priority pre-planning conflict
with the active final plan. The existing tests stage the guard after activation.

Before changing code:

1. Re-read #186, the approved Phase B design, and
   [`2026-11-10-issue-219-handoff.md`](2026-11-10-issue-219-handoff.md).
2. Discuss the rectangle-containment and guard-boundary acceptance, then write
   and obtain approval for a spec or spec addendum.
3. Implement #186 in its own worktree only after that approval. Add contract
   tests for 2D containment spring-back and reversal, and resolve or explicitly
   accept the pre-plan/final-plan boundary in the approved design.

Do not reopen the settled sibling-ordering and cycle-handling design without
new evidence.

## Workflow and release constraints

- Work on each issue in a separate worktree. Discuss and approve its spec
  before implementation.
- Keep #258 and #259 coordinated. Settle language-version and migration policy
  before making any source-breaking syntax decision.
- Complete #239 and #274 against their nonexecuting editor/tooling contracts;
  do not construct a live sheet or execute host callbacks in the editor.
- Close or otherwise resolve each accepted v1 issue against its full
  acceptance criteria. Then use #275 to verify external consumption, supported
  artifacts, documentation, and release-candidate behavior.
- Run the repository's full release checks on the final candidate. The known
  macOS `block v0.1.6` future-incompatibility warning is documented; investigate
  any other warnings.

## Status record

No non-main worktree was active at this snapshot; the reviewed worktrees for
#219, #272, #287, and #288 were removed after their changes merged. This
handoff is uncommitted, and no code or milestone-plan changes are included.
