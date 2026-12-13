# Outstanding cel-rs items handoff

This handoff helps the next contributor resume unfinished cel-rs work without
reopening completed deliveries. It records verified GitHub and local Git status
on 2026-12-12 against `origin/main` at `73a2213121101ad79afe7f2198275d426ec05a2f`.
It is a work reconciliation, not a fresh implementation audit or release
certification.

## Outstanding tracked tasks

The open-work ledger contained two cel-rs tasks before this review:

| Doing ID | Task | Disposition |
| --- | --- | --- |
| `c51026725b90452d9dc35a8f5788c938` | Summarize v1 release status and recommend the next step. | Completed by the verified release status and sequence in this handoff. The original session contains a request but no saved answer. |
| `442abd17b94f42b19e9079dbfeb3f0e8` | Documentation review of `cel-euclid-record-registration` diff. | Unfinished; handed off here. The ledger has no originating session ID, and the original diff/review report was not recovered. Keep the task open. |

For the documentation review, recover the original base/head or inline diff and
acceptance criteria before reviewing. An exact task-name lookup in available
90-day local conversation history found no request; a scoped Scout lookup in
`docs/superpowers` returned related Euclid plans and the
[Euclid handoff](2026-10-15-cel-euclid-handoff.md), not the original review.
That handoff records independent reviews of completed implementation stages,
but does not establish completion of this separately recorded task. If the
original evidence remains unavailable, obtain an explicit replacement review
scope; do not report the old review as passed or invent its findings.

No tasks belonging to other repositories were completed or changed.

## Release status

The [v1.0 milestone](https://github.com/stlab/cel-rs/milestone/1) has two open
issues and 26 closed issues. There are no open pull requests at this snapshot.
The [November release handoff](2026-11-16-v1-release-handoff.md) is committed on
`main`; its old statement that it is uncommitted and its open-issue list describe
historical status.

The following blockers from that handoff are closed:

| Issues | Merged delivery |
| --- | --- |
| #186: conditional forcing and guard ordering | [#299](https://github.com/stlab/cel-rs/pull/299), merged 2026-12-01. Crop fitting is separately tracked by #298. |
| #155 and #175: AST identity and minimum signed branch keys | [#301](https://github.com/stlab/cel-rs/pull/301), merged 2026-12-01. |
| #258 and #259: requirement-label syntax and language-level design | [#305](https://github.com/stlab/cel-rs/pull/305), merged 2026-12-02. Selection and upgrade implementation did not ship in this design delivery. |
| #239 and #274: nonexecuting checking and application metadata | [#310](https://github.com/stlab/cel-rs/pull/310), merged 2026-12-05. |

The Adam UI/checkpoint/history delivery is also merged in
[#312](https://github.com/stlab/cel-rs/pull/312). Its
[handoff](2026-12-04-adam-ui-simplification-handoff.md) retains implementation and
verification provenance. The dependency update is merged in
[#313](https://github.com/stlab/cel-rs/pull/313).

## Resume release work

The two milestone issues do not represent the entire prerequisite chain.
[#302](https://github.com/stlab/cel-rs/issues/302) and
[#303](https://github.com/stlab/cel-rs/issues/303) are open, explicitly required
by #275, and not assigned to the milestone at this snapshot.

1. Complete #302's source-language selection and metadata boundary against the
   [approved design](specs/2026-12-01-requirement-labels-and-language-levels-design.md).
   Preserve file declaration over host default over fixed baseline 1, independent
   per-source selection, exact host constraints, and rejection before
   language-dependent body processing. Do not invent level-2 syntax.
2. Complete #303's editor and application propagation after #302. Preserve
   compiler/checker agreement, source-local diagnostics, and cache invalidation
   when configuration or environment inputs change.
3. Complete [#298](https://github.com/stlab/cel-rs/issues/298) in its own worktree.
   Simplify authored crop fitting using the existing `fitting_scale()` starting
   point. Preserve uniform center-preserving shrink, the supported numeric
   domain, checked failures, four-corner/maximal-scale verification, and Adam
   aspiration spring-back and reversal. This can proceed independently of
   language selection; do not move fitting policy into the planner.
4. Finish [#275](https://github.com/stlab/cel-rs/issues/275) on the final candidate.
   Settle the supported distribution/support contract and collect the required
   platform, editor, publication, and release-gate evidence. Do not add or run
   installed-package consumption tests beyond cpp-library-provided checks.
   That restriction is explicit in #302 and the language-level handoff; resolve
   any proposed verification approach against it before execution.

[#304](https://github.com/stlab/cel-rs/issues/304), structural upgrade previews
and tools, depends on #302 but is deliberately deferred until before a second
published language level needs an upgrade path. See the
[language-level handoff](2026-12-01-requirement-labels-and-language-levels-handoff.md)
for the distinction between the delivered design and outstanding implementation.

## Other open issues

The remaining issue inventory is handed off by area. These are GitHub-open
items, not newly reproduced defects or additional accepted v1 scope. Revalidate
older claims against `main` and full acceptance criteria before implementing
or closing them:

| Area | Open issues |
| --- | --- |
| Application checking and editor/formatter features | #308, #107, #55, #54 |
| Memory, dependency advisories, and validation/build tooling | #309, #297, #296, #283, #282, #249, #115, #116, #83 |
| Dioxus bindings and desktop assets | #281, #280, #279, #95, #87 |
| Begin hot loading, presentation, and Inspector | #220, #157, #113, #108, #96, #85, #72, #67, #66 |
| EZ Adam persistence and export | #178, #174, #173 |
| EZ Adam editing, dialogs, and interactive verification | #243, #242, #241, #177, #176, #163, #148, #147 |
| Parameterized-sheet extensions | #264, #263, #262, #261 |
| Runtime/planner design and optimization | #276, #256, #136, #93, #82, #80 |
| CEL syntax, diagnostics, and native backend | #226, #215, #131, #112, #100 |
| Live examples and slide staging | #251, #196 |

#308 already has a published
[deferral-impact explanation](https://github.com/stlab/cel-rs/issues/308#issuecomment-7658867907):
multi-root VS Code workspaces reject configured application checking metadata.
Separate project windows preserve application checking; bundled checking is
available when no folder configures application metadata. This is a supported
boundary, not silent fallback or completed per-folder session support.

## Local work and verification evidence

The root checkout is clean on `main`. Before this handoff there were no linked
worktrees and no uncommitted Scout memory files. All local branch changes are
already reachable from `origin/main` or patch-equivalent to changes there.
In particular, `git cherry origin/main` reports the remaining commits on
`worktree-20261106-114354` (`1516e45`) and `worktree-euclid-cpp-port` (`f449f33`)
as equivalent patches, not unpublished implementation work. No branches were
deleted or rewritten.

Hosted verification of the baseline commit is successful:

| Evidence | Result |
| --- | --- |
| [CI run 47931744001](https://github.com/stlab/cel-rs/actions/runs/47931744001) | Completed successfully at `73a2213`. |
| [Docs run 47931743783](https://github.com/stlab/cel-rs/actions/runs/47931743783) | Completed successfully at `73a2213`. |

These runs do not complete #275 or certify a future release candidate. This
closeout changes only handoff documentation; it does not rerun builds, Rust
tests, UI checks, sanitizers, or external-consumer tests. Publication uses the
isolated `docs/outstanding-items-handoff` branch under `.claude/worktrees/`; it does not
merge into `main`. Keep the unresolved documentation-review ledger entry open
after publishing this handoff.

The first handoff push also reports 58 default-branch dependency vulnerabilities:
22 high, 25 moderate, and 11 low. This is GitHub's notification, not a vulnerability
audit performed here. Reconcile the
[Dependabot dashboard](https://github.com/stlab/cel-rs/security/dependabot)
against the shipped-artifact boundary in #275; do not assume #115 and #249 cover
every reported alert.
