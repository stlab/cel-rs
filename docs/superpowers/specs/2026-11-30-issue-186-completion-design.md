# Complete #186 with dependency-ordered conditional evaluation

**Status:** Implemented; all local workspace gates pass. See the
[handoff](../2026-11-30-issue-186-handoff.md) and
[#299](https://github.com/stlab/cel-rs/pull/299) for verification and review.

**Issue:** [#186](https://github.com/stlab/cel-rs/issues/186)

**Separate v1 work:** [#298](https://github.com/stlab/cel-rs/issues/298)

This design gives an implementer the remaining behavioral contract for #186.
It preserves the approved seed ordering and cycle handling and fixes downstream
conditionals that reject an upstream forcing transition.

## Scope decisions

The user selected these behaviors and boundaries:

- A downstream guard reads effective values after upstream forcing, not the
  retained source aspirations. In the reproducer, `a = 13`, `guard = 113`, and
  `result = 2`, while `a` retains its aspiration of 11.
- Conditional evaluation follows dependency order. Demand-driven resolution is
  not the selected approach.
- The crop policy preserves the inner center and shrinks uniformly about it.
  Nearest-position translation is not the selected policy.
- Simplifying the crop/straighten solution, starting from `fitting_scale()` in
  `cel-euclid/tests/crop_straighten_math.rs`, belongs to #298 for v1. It is not a
  reason to redesign seedfill or add a new fitting policy in #186.

The existing crop example does not demonstrate a solver defect. Its passing
tests are regression evidence for that example, not a proof that arbitrary
nonlinear containment methods satisfy every possible relationship system.

## Existing behavior and evidence

The [Phase B design](2026-09-28-adam-rs-planner-generalization-phase-b-design.md)
settles deterministic sibling folding and explicit seed-cycle reporting.
The [conditional forced-priority design](2026-11-10-conditional-forced-priority-design.md)
defines remembered priorities and aspirations across forcing and release.
Neither design needs to be restarted.

`adam-rs/src/sheet/dependency.rs` constructs a static graph containing all
possible method input-to-output edges and conditional/filter guard edges.
Validation rejects a guard edge on a cycle; ordinary reversible method cycles
remain valid. This graph already expresses the dependency boundary needed here.

`adam-rs/src/sheet/cached.rs` instead evaluates conditional prerequisites with an
unconditional pre-plan before it selects all active branches. A final-plan
compatibility check rejects a prerequisite whose producer provenance changes.
An upstream conditional can introduce exactly that change.

The conflict reproduces with consistent reversible methods
`guard = a + 100` and `a = guard - 100`. An upfront downstream conditional
fails on forcing activation. Registering it after activation postpones the
failure until reactivation. Forcing the same numeric value also fails, so a
value-equality exception does not address the cause.

Baseline checks passed before implementation:

- `cargo test --locked -p adam-rs`: 575 tests, including doctests.
- `cargo test --locked -p cel-euclid --features adam --test crop_straighten_math --test composition`:
  12 tests.

## Required behavior

The complete reduced reproducer is:

```text
sheet guard_example {
    cell mode: i32 = 0;
    cell forced_value: f64 = 13.0;
    cell guard: f64 = 22.0;
    cell a: f64 = 11.0;
    cell result: f64 = 0.0;

    relationship {
        guard := a + 100.0;
        a := guard - 100.0;
    }

    conditional mode {
        1i32 => {
            relationship { a := forced_value; }
        }
    }

    conditional guard {
        111.0 => {
            relationship { result := 1.0; }
        }
        113.0 => {
            relationship { result := 2.0; }
        }
    }
}
```

After the host writes `guard = 22`, then `a = 11`, propagation produces
`a = 11`, `guard = 111`, and `result = 1`. Writing `mode = 1` and propagating
must produce `a = 13`, `guard = 113`, and `result = 2`.

Writing `mode = 0` must restore `a = 11`, `guard = 111`, and `result = 1`
without a new write to `a`. Repeating activation and release must preserve
these outcomes and the remembered priority contract. Reversing conditional
registration order must not change this dependency order.

This contract applies to direct-cell and computed match subjects, multiple
upstream dependencies, and longer acyclic conditional chains. It is not a
special case for the names, arithmetic, or geometry of this reproducer.

## Approaches

Dependency-ordered evaluation is the selected approach. It derives a schedule
from the graph already used to validate guard independence. Upstream decisions
and their effective values settle before downstream guards run.

Demand-driven resolution is the alternative considered with the user. It
recursively resolves the decisions needed by a requested guard and memoizes
them. It can avoid unrelated work, but intertwines planning, cycle detection,
and ownership of staged values. The user did not select it.

Retaining the existing conflict is not an acceptable resolution. Removing its
compatibility check alone can commit branches selected from stale guard values.
Repeated whole-sheet propagation until values stabilize is also outside this
design: it adds a different termination contract instead of using guard
independence.

## Dependency schedule

Reuse the static dependency graph and its strongly connected components.
Collapse ordinary method cycles into components; a validated component cannot
contain a guard edge. Process the resulting dependency DAG in topological order,
with a deterministic order for independent work.

A guard is ready only after every decision that can activate a producer of its
inputs has settled and the required effective inputs have been staged.
Computed match subjects wait for all their inputs. Default branches contribute
the same dependency edges as explicitly keyed branches.

Preserve the active-set union semantics when multiple conditionals refer to
one relationship. Readiness must account for every decision that can activate
that relationship, rather than assuming exclusive ownership.

Cache structural schedule information only with the corresponding graph
structure. Relationship, conditional, and filter changes must invalidate it.
Do not treat ordinary numeric value changes as changes to the static graph.

## Staged planning and execution

Retain one propagation stage and the existing final commit boundary:

1. Establish the dependency schedule and the unconditional active relationships.
2. Prepare and stage the prerequisite work for the next ready guards using the
   decisions already settled. This includes unconditional prerequisites before
   the first guard evaluation.
3. Evaluate those guards from their settled effective inputs, record the
   selected branches, and incorporate their relationships into the active set.
4. Continue in dependency order until all decisions have settled.
5. Prepare the complete active plan, verify reused prerequisite provenance,
   execute the remaining work, and commit using the existing propagation path.

The schedule must include filter-argument dependencies where they participate
in the same graph. It must not evaluate a downstream guard from an old committed
value merely because its upstream producer has not yet been executed.
Do not execute unrelated, not-yet-settled components merely to obtain a ready
guard's inputs, or report a seed/filter evaluation failure from those components
before their governing decisions settle.

A guard decision is made from settled inputs, not speculatively retried until
it stabilizes. Reuse shared prerequisite work only while its producer, seed, and
filter provenance remains valid. Keep the compatibility check as a safeguard;
the accepted acyclic cases must no longer fail it.

Method selection remains strength-based and value-blind. Guard matching still
selects branches by the existing match semantics; it does not select a method
by comparing its candidate output values.

## Priorities, caching, and failures

Each intermediate plan must use the existing forcing/release priority rules
against its staged active relationships. Do not overwrite remembered priorities
or source aspirations to make a pre-plan agree with the final plan. Commit the
final forcing state only through the existing commit path.

Extend the existing prepared-plan reuse mechanism to the scheduled prerequisite
stages. A stage position alone is not a sufficient cache key: active
relationships, the prerequisite frontier, and the existing source/priority
certificates still govern reuse.
Do not reuse a previous propagation's branch decision just because its prepared
plan remains valid. Cached and forced-fresh execution must agree.

Preserve existing error variants, diagnostic sites, and the safely discardable
failure guarantee. Do not add rollback, silently ignore a failed prerequisite,
or run downstream work after an upstream failure.

Schedule construction is O(V + E + C + I), where V and E describe the static
graph, C counts conditionals, and I counts their declared match inputs.
Conditionals with no governed outputs still contribute match inputs even though
they add no guard edges. Complete propagation also pays for planning and method
execution at the required dependency stages; this design does not claim that the
planner or propagation is linear. Plan reuse and shared staged prerequisites
must avoid an unconditional full-sheet execution for every conditional.

## Acceptance and scope boundary

Add focused regressions for the changed contract:

- The consistent native reproducer and an authored-language equivalent produce
  `guard = 113`, retain aspirations, and survive repeated activation/release.
- Same-value forcing and reversed conditional registration order succeed.
- Direct and computed subjects, a conditional chain, and multiple upstream
  inputs read settled effective values.
- Shared branch relationships and shared prerequisites retain their semantics.
- A ready guard does not evaluate unrelated prerequisites whose governing
  conditional decisions have not settled.
- Cached and fresh planning agree across forcing, release, reactivation,
  active-branch changes, and prerequisite failures.
- Existing guard-cycle, seed-cycle, filter, and diagnostic regressions remain
  valid; supporting acyclic dependencies must not admit guard feedback.

Retain the existing seedfill, self-referencing diamond, and geometry regression
suites. Keep the center-preserving crop simplification in #298. The final #186
handoff and PR must state this scope disposition rather than claiming that a
nearest-fit or arbitrary nonlinear-containment solver was implemented.
