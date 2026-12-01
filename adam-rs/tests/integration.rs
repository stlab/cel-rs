//! End-to-end integration tests for the adam-rs crate.

use std::any::TypeId;
use std::collections::HashSet;

use adam_rs::{
    CellId, CellKind, Error, ErrorSite, Filter, MatchExpr, Method, RelationshipId, Requirement,
    RequirementId, Sheet,
};

/// A consistent affine relationship with upstream forcing and a downstream guard.
struct AffineGuardFixture {
    sheet: Sheet,
    mode: CellId,
    a: CellId,
    guard: CellId,
    result: CellId,
}

/// Builds the approved forcing example with either conditional registration order.
fn affine_guard_fixture(downstream_first: bool, forced_value: f64) -> AffineGuardFixture {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let input = sheet.add_cell(forced_value);
    let guard = sheet.add_cell(22.0_f64);
    let a = sheet.add_cell(11.0_f64);
    let result = sheet.add_cell(0.0_f64);
    let one = sheet.add_cell(1.0_f64);
    let two = sheet.add_cell(2.0_f64);
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, guard, |v: &f64| Ok(*v + 100.0)),
            Method::from_fn_1_1(guard, a, |v: &f64| Ok(*v - 100.0)),
        ])
        .unwrap();
    let force = sheet
        .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &f64| Ok(*v))])
        .unwrap();
    let result_one = sheet
        .add_relationship(vec![Method::from_fn_1_1(one, result, |v: &f64| Ok(*v))])
        .unwrap();
    let result_two = sheet
        .add_relationship(vec![Method::from_fn_1_1(two, result, |v: &f64| Ok(*v))])
        .unwrap();
    let upstream = |sheet: &mut Sheet| {
        sheet
            .add_conditional(
                MatchExpr::cell(mode),
                vec![(vec![1_i32], vec![force])],
                vec![],
            )
            .unwrap()
    };
    let downstream = |sheet: &mut Sheet| {
        sheet
            .add_conditional(
                MatchExpr::cell(guard),
                vec![
                    (vec![111.0_f64], vec![result_one]),
                    (vec![113.0_f64], vec![result_two]),
                ],
                vec![],
            )
            .unwrap()
    };
    if downstream_first {
        downstream(&mut sheet);
        upstream(&mut sheet);
    } else {
        upstream(&mut sheet);
        downstream(&mut sheet);
    }
    sheet.write(guard, 22.0_f64).unwrap();
    sheet.write(a, 11.0_f64).unwrap();
    AffineGuardFixture {
        sheet,
        mode,
        a,
        guard,
        result,
    }
}

/// Reads the effective affine input, guard, and selected result.
fn snapshot(fixture: &AffineGuardFixture) -> (f64, f64, f64) {
    (
        *fixture.sheet.read::<f64>(fixture.a).unwrap(),
        *fixture.sheet.read::<f64>(fixture.guard).unwrap(),
        *fixture.sheet.read::<f64>(fixture.result).unwrap(),
    )
}

/// Publishes upstream forced values to an upfront guard and restores aspirations on release.
#[test]
fn upfront_guard_observes_forced_effective_value() {
    for downstream_first in [false, true] {
        let mut fixture = affine_guard_fixture(downstream_first, 13.0);
        fixture.sheet.propagate().unwrap();
        assert_eq!(snapshot(&fixture), (11.0, 111.0, 1.0));

        for _ in 0..2 {
            fixture.sheet.write(fixture.mode, 1_i32).unwrap();
            fixture.sheet.propagate().unwrap();
            assert_eq!(snapshot(&fixture), (13.0, 113.0, 2.0));
            assert_eq!(*fixture.sheet.source::<f64>(fixture.a).unwrap(), 11.0);
            assert!(fixture.sheet.is_forced(fixture.a));

            fixture.sheet.write(fixture.mode, 0_i32).unwrap();
            fixture.sheet.propagate().unwrap();
            assert_eq!(snapshot(&fixture), (11.0, 111.0, 1.0));
            assert!(!fixture.sheet.is_forced(fixture.a));
        }
    }
}

/// Accepts a changed producer even when forcing preserves every effective numeric value.
#[test]
fn same_value_forcing_preserves_downstream_guard() {
    for downstream_first in [false, true] {
        let mut fixture = affine_guard_fixture(downstream_first, 11.0);
        fixture.sheet.propagate().unwrap();
        for mode in [1_i32, 0, 1, 0] {
            fixture.sheet.write(fixture.mode, mode).unwrap();
            fixture.sheet.propagate().unwrap();
            assert_eq!(snapshot(&fixture), (11.0, 111.0, 1.0));
            assert_eq!(*fixture.sheet.source::<f64>(fixture.a).unwrap(), 11.0);
            assert_eq!(fixture.sheet.is_forced(fixture.a), mode == 1);
        }
    }
}

/// Resolves direct, computed, and multi-input subjects through three conditional levels.
#[test]
fn scheduled_guard_subject_variants_follow_upstream_forcing() {
    for variant in 0..3 {
        let mut fixture = affine_guard_fixture(true, 13.0);
        let output = fixture.sheet.add_cell(0.0_f64);
        let value = fixture.sheet.add_cell(3.0_f64);
        let branch = fixture
            .sheet
            .add_relationship(vec![Method::from_fn_1_1(value, output, |v: &f64| Ok(*v))])
            .unwrap();
        let (subject, key) = match variant {
            0 => (MatchExpr::cell(fixture.a), 13.0_f64),
            1 => (
                MatchExpr::from_fn_1(fixture.guard, |v: &f64| Ok(*v - 100.0)),
                13.0,
            ),
            _ => (
                MatchExpr::from_fn_2([fixture.a, fixture.guard], |a: &f64, guard: &f64| {
                    Ok(*a + *guard)
                }),
                126.0,
            ),
        };
        fixture
            .sheet
            .add_conditional(subject, vec![(vec![key], vec![branch])], vec![])
            .unwrap();
        let last = fixture.sheet.add_cell(0.0_f64);
        let last_branch = fixture
            .sheet
            .add_relationship(vec![Method::from_fn_1_1(value, last, |v: &f64| Ok(*v))])
            .unwrap();
        fixture
            .sheet
            .add_conditional(
                MatchExpr::cell(fixture.result),
                vec![(vec![2.0_f64], vec![last_branch])],
                vec![],
            )
            .unwrap();
        for (mode, expected) in [(0_i32, 0.0), (1, 3.0), (0, 0.0), (1, 3.0)] {
            fixture.sheet.write(fixture.mode, mode).unwrap();
            fixture.sheet.propagate().unwrap();
            assert_eq!(*fixture.sheet.read::<f64>(output).unwrap(), expected);
            assert_eq!(*fixture.sheet.read::<f64>(last).unwrap(), expected);
        }
    }
}

/// Clamps a downstream subject against its upstream forced effective bound.
#[test]
fn filtered_guard_waits_for_forced_bound() {
    let mut fixture = affine_guard_fixture(true, 13.0);
    let subject = fixture.sheet.add_cell(20.0_f64);
    fixture
        .sheet
        .add_filter(
            subject,
            Filter::from_fn_1(fixture.a, |v: &f64, bound: &f64| Ok(v.clamp(0.0, *bound))),
        )
        .unwrap();
    let output = fixture.sheet.add_cell(0.0_f64);
    let one = fixture.sheet.add_cell(1.0_f64);
    let two = fixture.sheet.add_cell(2.0_f64);
    let first = fixture
        .sheet
        .add_relationship(vec![Method::from_fn_1_1(one, output, |v: &f64| Ok(*v))])
        .unwrap();
    let second = fixture
        .sheet
        .add_relationship(vec![Method::from_fn_1_1(two, output, |v: &f64| Ok(*v))])
        .unwrap();
    fixture
        .sheet
        .add_conditional(
            MatchExpr::cell(subject),
            vec![
                (vec![11.0_f64], vec![first]),
                (vec![13.0_f64], vec![second]),
            ],
            vec![],
        )
        .unwrap();
    for (mode, expected_subject, expected_result) in
        [(0_i32, 11.0, 1.0), (1, 13.0, 2.0), (0, 11.0, 1.0)]
    {
        fixture.sheet.write(fixture.mode, mode).unwrap();
        fixture.sheet.propagate().unwrap();
        assert_eq!(
            *fixture.sheet.read::<f64>(subject).unwrap(),
            expected_subject
        );
        assert_eq!(*fixture.sheet.read::<f64>(output).unwrap(), expected_result);
        assert_eq!(*fixture.sheet.source::<f64>(subject).unwrap(), 20.0);
    }
}

/// Unions shared branch ownership across distinct dependency batches.
#[test]
fn shared_branch_remains_active_for_either_scheduled_owner() {
    let mut fixture = affine_guard_fixture(true, 13.0);
    let owner = fixture.sheet.add_cell(0_i32);
    let input = fixture.sheet.add_cell(99.0_f64);
    let output = fixture.sheet.add_cell(0.0_f64);
    let shared = fixture
        .sheet
        .add_relationship(vec![Method::from_fn_1_1(input, output, |v: &f64| Ok(*v))])
        .unwrap();
    fixture
        .sheet
        .add_conditional(
            MatchExpr::cell(owner),
            vec![(vec![1_i32], vec![shared])],
            vec![],
        )
        .unwrap();
    fixture
        .sheet
        .add_conditional(
            MatchExpr::cell(fixture.guard),
            vec![(vec![113.0_f64], vec![shared])],
            vec![],
        )
        .unwrap();
    for (mode, selected_owner, expected) in [
        (0_i32, 0_i32, 0.0),
        (0, 1, 99.0),
        (1, 0, 99.0),
        (1, 1, 99.0),
        (0, 0, 0.0),
    ] {
        fixture.sheet.write(fixture.mode, mode).unwrap();
        fixture.sheet.write(owner, selected_owner).unwrap();
        fixture.sheet.propagate().unwrap();
        assert_eq!(*fixture.sheet.read::<f64>(output).unwrap(), expected);
        assert_eq!(
            fixture.sheet.selected_method(shared).is_some(),
            expected == 99.0
        );
    }
}

/// Defers a failing future branch until dependency-ordered guards activate it.
#[test]
fn unselected_future_branch_does_not_evaluate_failing_method() {
    let mut fixture = affine_guard_fixture(true, 13.0);
    let output = fixture.sheet.add_cell(0.0_f64);
    let failing = fixture
        .sheet
        .add_relationship(vec![Method::from_fn_1_1(
            fixture.a,
            output,
            |_: &f64| -> anyhow::Result<f64> { Err(anyhow::anyhow!("selected future branch")) },
        )])
        .unwrap();
    fixture
        .sheet
        .add_conditional(
            MatchExpr::cell(fixture.result),
            vec![(vec![2.0_f64], vec![failing])],
            vec![],
        )
        .unwrap();
    fixture.sheet.propagate().unwrap();
    assert_eq!(*fixture.sheet.read::<f64>(output).unwrap(), 0.0);
    fixture.sheet.write(fixture.mode, 1_i32).unwrap();
    assert!(matches!(
        fixture.sheet.propagate(),
        Err(Error::MethodFailed { sites, .. }) if sites == [ErrorSite::Method(failing, 0)]
    ));
}

/// Settles keyed and default zero-input producers before their downstream guards.
#[test]
fn constant_conditional_producers_settle_before_downstream_guards() {
    for downstream_first in [false, true] {
        for use_default in [false, true] {
            let mut sheet = Sheet::new();
            let input = sheet.add_cell(13_i32);
            let a = sheet.add_cell(11_i32);
            let value = sheet.add_cell(2_i32);
            let result = sheet.add_cell(0_i32);
            let force = sheet
                .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
                .unwrap();
            let selected = sheet
                .add_relationship(vec![Method::from_fn_1_1(value, result, |v: &i32| Ok(*v))])
                .unwrap();
            for downstream in [downstream_first, !downstream_first] {
                if downstream {
                    sheet
                        .add_conditional(
                            MatchExpr::cell(a),
                            vec![(vec![13_i32], vec![selected])],
                            vec![],
                        )
                        .unwrap();
                } else {
                    sheet
                        .add_conditional(
                            MatchExpr::new(
                                vec![],
                                vec![],
                                std::any::TypeId::of::<i32>(),
                                |a, b| a.downcast_ref::<i32>() == b.downcast_ref::<i32>(),
                                |_| Ok(Box::new(1_i32)),
                            ),
                            if use_default {
                                vec![]
                            } else {
                                vec![(vec![1_i32], vec![force])]
                            },
                            if use_default { vec![force] } else { vec![] },
                        )
                        .unwrap();
                }
            }
            for _ in 0..2 {
                sheet.propagate().unwrap();
                assert_eq!(*sheet.read::<i32>(a).unwrap(), 13);
                assert_eq!(*sheet.read::<i32>(result).unwrap(), 2);
                assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
                assert_eq!(sheet.selected_method(selected), Some(0));
            }
        }
    }
}

/// Builds an area Out with editable dimensions and a dynamic maximum-area requirement.
fn sheet_with_area_output() -> (Sheet, CellId, CellId, CellId, CellId) {
    let mut sheet = Sheet::new();
    let width = sheet.add_cell(0_i32);
    let height = sheet.add_cell(0_i32);
    let max_area = sheet.add_cell(100_i32);
    let area = sheet.add_cell(0_i32);
    let writer = Method::from_fn_2_1([width, height], area, |w: &i32, h: &i32| {
        w.checked_mul(*h).ok_or_else(|| anyhow::anyhow!("overflow"))
    });
    let out = sheet
        .add_out(
            writer,
            vec![Requirement::from_fn_2(
                [area, max_area],
                |a: &i32, max: &i32| Ok(a <= max),
            )],
        )
        .unwrap();
    (sheet, out, width, height, max_area)
}

#[test]
/// Checks publication of a single method's computed value.
fn single_method_executes_correctly() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 3))])
        .unwrap();

    sheet.write(a, 7_i32).unwrap();
    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(b).unwrap(), 21);
}

#[test]
/// Checks the fixed direction of a single-method relationship.
fn single_method_forced_direction() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(0_i32); // b has higher priority
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 3))])
        .unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(b).unwrap(), 15);
}

#[test]
/// Checks forced direction cascading through an adjacent relationship.
fn forced_direction_cascades_through_adjacent_relationship() {
    // R1: a -> b (single method) forces b, regardless of strength.
    // R2: b -> c or c -> b (two methods) — b is already forced by R1, so R2's
    // c -> b method can never fire without double-writing b; c is forced too.
    // b and c are added after a and never written, so if strength alone decided
    // source selection, either could wrongly become a source instead of a.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(2_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);

    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 10))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1)),
            Method::from_fn_1_1(c, b, |x: &i32| Ok(*x + 1)),
        ])
        .unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(b).unwrap(), 20);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 21);
}

#[test]
/// Checks absence of forced-output classification before propagation.
fn is_forced_false_before_propagate() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    assert!(!sheet.is_forced(b));
}

#[test]
/// Checks forced classification of a sole pure output.
fn is_forced_true_for_single_method_output() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 3))])
        .unwrap();

    sheet.propagate().unwrap();

    assert!(sheet.is_forced(b));
    assert!(!sheet.is_forced(a));
}

#[test]
/// Checks that viable output alternatives avoid forced-cell classification.
fn is_forced_false_for_multi_method_relationship() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0.0_f64);
    let b = sheet.add_cell(0.0_f64);
    let c = sheet.add_cell(0.0_f64);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], c, |x: &f64, y: &f64| Ok((*x) * (*y))),
            Method::from_fn_2_1([b, c], a, |x: &f64, y: &f64| Ok((*y) / (*x))),
            Method::from_fn_2_1([a, c], b, |x: &f64, y: &f64| Ok((*y) / (*x))),
        ])
        .unwrap();
    sheet.write(a, 2.0_f64).unwrap();
    sheet.write(b, 3.0_f64).unwrap();

    sheet.propagate().unwrap();

    assert!(!sheet.is_forced(a));
    assert!(!sheet.is_forced(b));
    assert!(!sheet.is_forced(c));
}

#[test]
/// Checks enumeration of every classified forced cell.
fn forced_cells_iterates_all_forced_cells() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(2_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 10))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1)),
            Method::from_fn_1_1(c, b, |x: &i32| Ok(*x + 1)),
        ])
        .unwrap();

    sheet.propagate().unwrap();

    let forced: std::collections::HashSet<_> = sheet.forced_cells().collect();
    assert_eq!(forced, std::collections::HashSet::from([b, c]));
}

#[test]
/// Checks forced-cell classification against the active conditional branch.
fn is_forced_respects_conditional_branch_activation() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(0_i32);

    let rel_on = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![rel_on])],
            vec![],
        )
        .unwrap();

    // mode=0: rel_on inactive, b is not forced.
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.is_forced(b));

    // mode=1: rel_on active, b is forced.
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(b));
}

#[test]
/// Checks absence of forced-relationship classification before propagation.
fn is_relationship_forced_false_before_propagate() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let rel = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    assert!(!sheet.is_relationship_forced(rel));
}

#[test]
/// Checks forced-relationship classification for a sole method.
fn is_relationship_forced_true_for_single_method_relationship() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(0_i32);
    let rel = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 3))])
        .unwrap();

    sheet.propagate().unwrap();

    assert!(sheet.is_relationship_forced(rel));
}

#[test]
/// Checks that surviving alternatives avoid forced-relationship classification.
fn is_relationship_forced_false_for_multi_method_relationship() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0.0_f64);
    let b = sheet.add_cell(0.0_f64);
    let c = sheet.add_cell(0.0_f64);
    let rel = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], c, |x: &f64, y: &f64| Ok((*x) * (*y))),
            Method::from_fn_2_1([b, c], a, |x: &f64, y: &f64| Ok((*y) / (*x))),
            Method::from_fn_2_1([a, c], b, |x: &f64, y: &f64| Ok((*y) / (*x))),
        ])
        .unwrap();
    sheet.write(a, 2.0_f64).unwrap();
    sheet.write(b, 3.0_f64).unwrap();

    sheet.propagate().unwrap();

    assert!(!sheet.is_relationship_forced(rel));
}

#[test]
/// Checks cascading forced-relationship classification after method elimination.
fn forced_relationships_cascade_through_adjacent_relationship() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(2_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);

    let r1 = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 10))])
        .unwrap();
    let r2 = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1)),
            Method::from_fn_1_1(c, b, |x: &i32| Ok(*x + 1)),
        ])
        .unwrap();

    sheet.propagate().unwrap();

    assert!(sheet.is_relationship_forced(r1));
    assert!(sheet.is_relationship_forced(r2));
}

#[test]
/// Checks enumeration of every classified forced relationship.
fn forced_relationships_iterates_all_forced_relationships() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(2_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);

    let r1 = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 10))])
        .unwrap();
    let r2 = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1)),
            Method::from_fn_1_1(c, b, |x: &i32| Ok(*x + 1)),
        ])
        .unwrap();

    sheet.propagate().unwrap();

    let forced: std::collections::HashSet<_> = sheet.forced_relationships().collect();
    assert_eq!(forced, std::collections::HashSet::from([r1, r2]));
}

#[test]
/// Checks forced-relationship classification against branch activation.
fn is_relationship_forced_respects_conditional_branch_activation() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(0_i32);

    let rel_on = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![rel_on])],
            vec![],
        )
        .unwrap();

    // mode=0: rel_on inactive (not part of the planned active set at all).
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.is_relationship_forced(rel_on));

    // mode=1: rel_on active, single method, forced.
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_relationship_forced(rel_on));
}

#[test]
/// Checks producer-before-consumer execution through a relationship chain.
fn chained_relationships_execute_in_order() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x + 1))])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1))])
        .unwrap();

    sheet.write(a, 10_i32).unwrap();
    sheet.propagate().unwrap();

    let changed: Vec<_> = sheet.changed().collect();
    assert_eq!(changed.len(), 2);
    assert!(changed.contains(&b));
    assert!(changed.contains(&c));

    // Verify methods executed in topological order: a → b → c
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 12);
}

#[test]
/// Checks changed membership for committed method outputs.
fn changed_cells_tracked() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();

    sheet.write(a, 1_i32).unwrap();
    sheet.propagate().unwrap();

    let changed: Vec<_> = sheet.changed().collect();
    assert_eq!(changed.len(), 1);
    assert!(changed.contains(&b));
}

#[test]
/// Checks explicit clearing of completed changed membership.
fn clear_changed_empties_the_changed_set() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();

    sheet.write(a, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.changed().count(), 1);

    sheet.clear_changed();
    assert_eq!(sheet.changed().count(), 0);
}

#[test]
/// Checks replacement of changed membership when propagation reverses direction.
fn propagate_clears_previous_changed_set() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
            Method::from_fn_1_1(b, a, |x: &i32| Ok(*x)),
        ])
        .unwrap();

    sheet.write(a, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.changed().collect::<Vec<_>>(), vec![b]);

    sheet.write(b, 2_i32).unwrap();
    sheet.propagate().unwrap();
    let changed: Vec<_> = sheet.changed().collect();
    assert_eq!(changed, vec![a]);
}

#[test]
/// Checks that edit strength determines the selected relationship direction.
fn strength_drives_method_selection() {
    // a * b = c — three methods, one per direction.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0.0_f64);
    let b = sheet.add_cell(0.0_f64);
    let c = sheet.add_cell(0.0_f64);

    let methods = vec![
        Method::from_fn_2_1([a, b], c, |x: &f64, y: &f64| Ok((*x) * (*y))),
        Method::from_fn_2_1([b, c], a, |x: &f64, y: &f64| Ok((*y) / (*x))),
        Method::from_fn_2_1([a, c], b, |x: &f64, y: &f64| Ok((*y) / (*x))),
    ];
    sheet.add_relationship(methods).unwrap();

    // Write a=2 (strength=1), b=3 (strength=2). c.strength=0 is weakest → derive c.
    sheet.write(a, 2.0_f64).unwrap();
    sheet.write(b, 3.0_f64).unwrap();
    sheet.propagate().unwrap();
    assert!((sheet.read::<f64>(c).unwrap() - 6.0).abs() < 1e-10);

    // Write c=12 (strength=3). a.strength=1 is now weakest → derive a.
    sheet.write(c, 12.0_f64).unwrap();
    sheet.propagate().unwrap();
    assert!((sheet.read::<f64>(a).unwrap() - 4.0).abs() < 1e-10);
}

#[test]
/// Checks propagation of a method callback's failure.
fn method_returning_error_propagates_as_method_failed() {
    let mut sheet = Sheet::new();
    // b added first (lower strength) so it is the output; a added second
    // (higher strength) so it is the source. The planner selects [a]→b,
    // which runs the method and surfaces the error.
    let b = sheet.add_cell(0.0_f64);
    let a = sheet.add_cell(0.0_f64);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(
            a,
            b,
            |_: &f64| -> Result<f64, _> { Err(anyhow::anyhow!("intentional error")) },
        )])
        .unwrap();

    let result = sheet.propagate();
    assert!(matches!(result, Err(Error::MethodFailed { .. })));
}

#[test]
/// Checks cycle rejection for mutually dependent selected methods.
fn mutually_dependent_relationships_return_cycle() {
    // a→b and b→a: both are single-method relationships, so each is trivially
    // selected (one candidate each) regardless of cell strength. Neither method's
    // input is ever produced by anything outside this pair, so there is no valid
    // execution order between them — a genuine cycle, not an under-constrained plan.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();

    assert!(matches!(sheet.propagate(), Err(Error::Cycle { .. })));
}

#[test]
/// Checks both selected directions of a two-input/one-output string relationship.
fn arity_3_2_1() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell("a".to_string());
    let c = sheet.add_cell("ab".to_string());
    let b = sheet.add_cell("b".to_string());
    let relationship = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], c, |x: &String, y: &String| Ok(x.clone() + y)),
            Method::new(
                vec![c],
                vec![a, b],
                vec![TypeId::of::<String>()],
                vec![TypeId::of::<String>(), TypeId::of::<String>()],
                |args| {
                    let z = args[0]
                        .downcast_ref::<String>()
                        .expect("type checked at add_relationship");
                    let mut chars = z.chars();
                    let first = chars.next().unwrap_or_default().to_string();
                    let rest = chars.collect::<String>();
                    Ok(vec![Box::new(first), Box::new(rest)])
                },
            ),
        ])
        .unwrap();

    sheet.write(c, "xyz".to_string()).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(relationship), Some(1));
    assert_eq!(sheet.read::<String>(a).unwrap(), "x");
    assert_eq!(sheet.read::<String>(b).unwrap(), "yz");
    sheet.write(a, "left".to_string()).unwrap();
    sheet.write(b, "right".to_string()).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(relationship), Some(0));
    assert_eq!(sheet.read::<String>(c).unwrap(), "leftright");
}

#[test]
/// Checks direct self-reference clamping against a fixed zero bound.
fn self_ref_direct_clamp() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, a, |x: &i32| Ok((*x).min(0)))])
        .unwrap();

    // Value above 0: clamped to 0.
    sheet.write(a, 5_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 0);

    // Value at 0: unchanged.
    sheet.write(a, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 0);

    // Value below 0: idempotent, unchanged.
    sheet.write(a, -3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), -3);
}

#[test]
/// Checks propagation of self-referencing less-than-or-equal constraints.
fn self_ref_le_chain() {
    // a <= b <= c enforced by two self-referencing constraints.
    //
    // R1 — a <= b:
    //   M0: a = min(a, b)  fires when b is the stronger source
    //   M1: b = max(a, b)  fires when a is the stronger source
    //
    // R2 — b <= c:
    //   M2: b = min(b, c)  fires when c is the stronger source
    //   M3: c = max(b, c)  fires when b is the stronger source
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);

    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    // Case 1: already satisfied — no adjustment.
    // Write order c, b, a → a is strongest.
    sheet.write(c, 5_i32).unwrap();
    sheet.write(b, 3_i32).unwrap();
    sheet.write(a, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 1);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 5);

    // Case 2: a > b and a > c, a is strongest → b and c raised to a.
    sheet.write(c, 1_i32).unwrap();
    sheet.write(b, 3_i32).unwrap();
    sheet.write(a, 5_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 5);

    // Case 3: b > c, c is strongest → b lowered to c; a already <= b.
    sheet.write(a, 1_i32).unwrap();
    sheet.write(b, 5_i32).unwrap();
    sheet.write(c, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 1);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 3);

    // Case 4: b is strongest, a above and c below → a clamped to b, c raised to b.
    sheet.write(c, 1_i32).unwrap();
    sheet.write(a, 5_i32).unwrap();
    sheet.write(b, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 3);
}

#[test]
/// Checks persistent self-reference pressure without another anchor write.
fn self_ref_pressure_persists_without_rewriting_anchor() {
    // a = min(a, b): b applies downward pressure on a, but a's original written
    // value must survive across rounds where only b is rewritten.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| {
            Ok((*x).min(*y))
        })])
        .unwrap();

    sheet.write(a, 10_i32).unwrap();
    sheet.write(b, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 3);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 10);

    // Only b changes; a's original 10 (not the previous derived 3) is used.
    sheet.write(b, 20_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 10);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 10);

    sheet.write(b, 5_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 5);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 10);
}

#[test]
/// Checks activation of the branch matching the subject value.
fn conditional_activates_matching_branch() {
    // mode=1 activates rel_on which doubles `a` into `b`.
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(0_i32);

    let rel_on = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();

    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![rel_on])],
            vec![],
        )
        .unwrap();

    sheet.write(mode, 1_i32).unwrap();
    sheet.write(a, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 6);
}

#[test]
/// Checks derived shadowing of a stored aspiration by a forced conditional output.
fn conditional_forced_cell_shadows_original_value() {
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(7_i32);
    let b = sheet.add_cell(0_i32);

    let rel_force = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_force])],
            vec![],
        )
        .unwrap();

    sheet.write(p, 1_i32).unwrap();
    sheet.write(b, 42_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 42);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 7);
}

#[test]
/// Checks restoration of the stored aspiration after a forced branch deactivates.
fn conditional_forced_cell_reverts_to_source_when_deactivated() {
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(7_i32);
    let b = sheet.add_cell(0_i32);

    let rel_force = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_force])],
            vec![],
        )
        .unwrap();

    sheet.write(p, 1_i32).unwrap();
    sheet.write(b, 42_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 42);

    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(
        *sheet.read::<i32>(a).unwrap(),
        7,
        "a must revert to its original value, not stay at the stale forced 42"
    );
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 7);
}

#[test]
/// Checks changed membership for a value restored by branch deactivation.
fn changed_reports_cell_reverted_by_conditional_deactivation() {
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(7_i32);
    let b = sheet.add_cell(0_i32);

    let rel_force = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_force])],
            vec![],
        )
        .unwrap();

    sheet.write(p, 1_i32).unwrap();
    sheet.write(b, 42_i32).unwrap();
    sheet.propagate().unwrap();

    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(
        sheet.changed().any(|id| id == a),
        "a's effective value changed (42 -> 7) even though no method wrote to it this round"
    );
}

#[test]
/// Checks that downstream inputs cannot observe an inactive branch's stale override.
fn pure_input_never_observes_stale_derived_after_conditional_deactivates() {
    // a is forced to b's value only when p == 1. c always reads a directly
    // (c = a * 10), regardless of the conditional. When p flips back to 0, a
    // must revert to its own source value (7) before c is recomputed — c must
    // never see a's stale forced value from the previous round.
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(7_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);

    let rel_force = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, c, |x: &i32| Ok(*x * 10))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_force])],
            vec![],
        )
        .unwrap();

    sheet.write(p, 1_i32).unwrap();
    sheet.write(b, 42_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 42);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 420);

    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 7);
    assert_eq!(
        *sheet.read::<i32>(c).unwrap(),
        70,
        "c must be derived from a's reverted source value, not the stale forced 42"
    );
}

#[test]
/// Checks immediate publication of an explicit write before the next forced production.
fn explicit_write_to_forced_cell_takes_immediate_effect() {
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(1_i32);
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);

    let rel_force = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_force])],
            vec![],
        )
        .unwrap();

    sheet.write(p, 1_i32).unwrap();
    sheet.write(b, 42_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 42);

    // Direct write takes effect immediately, before the next propagate() re-forces it.
    sheet.write(a, 99_i32).unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 99);
}

#[test]
/// Checks successful propagation with neither a matching branch nor a default.
fn conditional_no_match_and_no_default_succeeds_silently() {
    // No branch matches, no default — propagate succeeds, b keeps its value.
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(99_i32);

    let rel_on = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();

    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![rel_on])],
            vec![],
        )
        .unwrap();

    // mode=0, no match, rel_on inactive.
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    // b unchanged: no method wrote to it.
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 99);
}

#[test]
/// Checks default activation for an unmatched subject.
fn conditional_default_branch_activates_when_no_key_matches() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);

    let rel_double = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();
    let rel_triple = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, c, |x: &i32| Ok(*x * 3))])
        .unwrap();

    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![rel_double])],
            vec![rel_triple], // default
        )
        .unwrap();

    // mode=1: double branch.
    sheet.write(mode, 1_i32).unwrap();
    sheet.write(a, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 8);

    // mode=99: default branch.
    sheet.write(mode, 99_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 12);
}

#[test]
/// Checks that any declared key can activate a multi-key branch.
fn conditional_multi_key_branch_matches_any_key() {
    // Branch is active for mode=0 OR mode=2.
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(0_i32);

    let rel = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();

    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![0_i32, 2_i32], vec![rel])],
            vec![],
        )
        .unwrap();

    sheet.write(a, 7_i32).unwrap();
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 7);

    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 7);

    // mode=1 does not match; b reverts to its original source value.
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    // b is no longer derived; it reverts to its source value (0), not the stale forced 7.
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 0);
}

#[test]
/// Checks consistent values across repeated conditional branch switches.
fn conditional_branch_switch_stability() {
    // When branch switches, previously derived cells should not block the new plan.
    // Setup: mode controls which of two independent relationships is active.
    // Branch 0: a→out (out = a * 2)
    // Branch 1: b→out (out = b * 3)
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let a = sheet.add_cell(4_i32);
    let b = sheet.add_cell(5_i32);
    let out = sheet.add_cell(0_i32);

    let rel_a = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, out, |x: &i32| Ok(*x * 2))])
        .unwrap();
    let rel_b = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, out, |x: &i32| Ok(*x * 3))])
        .unwrap();

    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![0_i32], vec![rel_a]), (vec![1_i32], vec![rel_b])],
            vec![],
        )
        .unwrap();

    // mode=0: out derived from a.
    sheet.write(mode, 0_i32).unwrap();
    sheet.write(a, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(out).unwrap(), 8);

    // mode=1: out derived from b. Must not conflict even though out has a stale derived strength.
    sheet.write(mode, 1_i32).unwrap();
    sheet.write(b, 5_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(out).unwrap(), 15);
}

#[test]
/// Checks branch selection from a subject derived by a multi-method prerequisite.
fn conditional_match_cell_derived_from_multi_method_unconditional_relationship() {
    // A multi-method unconditional relationship can produce the match cell.
    // Setup: `flag` is produced by a two-method relationship between `x` and `y`.
    //   M0: [x, y] → flag  (flag = x > y)
    //   M1: [flag, x] → y  (y = x - 1 if flag else x + 1)
    // x is written with the highest strength, so the planner picks M0.
    // When flag=true (x > y), rel_active fires and doubles a into b.
    let mut sheet = Sheet::new();
    let x = sheet.add_cell(0_i32);
    let y = sheet.add_cell(0_i32);
    let flag = sheet.add_cell(false);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(0_i32);

    // Multi-method unconditional relationship: x, y ↔ flag.
    // M0: [x, y] → flag  (true iff x > y)
    // M1: [flag, x] → y
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([x, y], flag, |x: &i32, y: &i32| Ok(*x > *y)),
            Method::new(
                vec![flag, x],
                vec![y],
                vec![TypeId::of::<bool>(), TypeId::of::<i32>()],
                vec![TypeId::of::<i32>()],
                |args| {
                    let f = args[0].downcast_ref::<bool>().unwrap();
                    let xv = args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new(if *f { *xv - 1 } else { *xv + 1 })])
                },
            ),
        ])
        .unwrap();

    let rel_active = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(flag),
            vec![(vec![true], vec![rel_active])],
            vec![],
        )
        .unwrap();

    // Write x with the highest strength so M0 (x,y→flag) is selected.
    sheet.write(y, 0_i32).unwrap();
    sheet.write(x, 10_i32).unwrap(); // x > y → flag = true
    sheet.write(a, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(*sheet.read::<bool>(flag).unwrap());
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 6);

    // Flip: x=0 ≤ y → flag = false → rel_active inactive.
    sheet.write(y, 5_i32).unwrap();
    sheet.write(x, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!*sheet.read::<bool>(flag).unwrap());
    // b reverts to its source value (0) since rel_active is no longer active.
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 0);
}

#[test]
/// Checks branch selection after its unconditional subject producer executes.
fn conditional_match_cell_is_derived_from_unconditional_relationship() {
    // The match cell (flag) is computed by an unconditional single-method relationship.
    let mut sheet = Sheet::new();
    let x = sheet.add_cell(5_i32);
    let flag = sheet.add_cell(false);
    let a = sheet.add_cell(3_i32);
    let b = sheet.add_cell(0_i32);

    // Unconditional: x → flag  (flag = x > 0)
    sheet
        .add_relationship(vec![Method::from_fn_1_1(x, flag, |x: &i32| Ok(*x > 0))])
        .unwrap();

    let rel_true = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();

    sheet
        .add_conditional(
            MatchExpr::cell(flag),
            vec![(vec![true], vec![rel_true])],
            vec![],
        )
        .unwrap();

    // x=5 > 0 → flag=true → rel_true active.
    sheet.write(x, 5_i32).unwrap();
    sheet.write(a, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(*sheet.read::<bool>(flag).unwrap());
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 6);

    // x=-1 ≤ 0 → flag=false → no match, rel_true inactive.
    sheet.write(x, -1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!*sheet.read::<bool>(flag).unwrap());
    // b has no active relationship; it reverts to its source value (0).
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 0);
}

#[test]
/// Checks that settled guard prerequisites select the matching branch.
fn guard_prerequisite_values_select_the_matching_branch() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(true);
    let guard = sheet.add_cell(false);
    let output = sheet.add_cell(false);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, guard, |value: &bool| {
            Ok(*value)
        })])
        .unwrap();
    let branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, output, |value: &bool| {
            Ok(*value)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![true], vec![branch])],
            vec![],
        )
        .unwrap();

    sheet.propagate().unwrap();

    assert!(*sheet.read::<bool>(guard).unwrap());
    assert!(*sheet.read::<bool>(output).unwrap());
}

#[test]
/// Resolves a guard after its upstream conditional selects a competing producer.
fn upstream_conditional_settles_competing_guard_assignment() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(false);
    let guard = sheet.add_cell(false);
    let switch = sheet.add_cell(true);
    let selected_output = sheet.add_cell(false);

    let shared = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(mode, guard, |value: &bool| Ok(*value)),
            Method::from_fn_1_1(guard, mode, |value: &bool| Ok(*value)),
        ])
        .unwrap();
    let competing = sheet
        .add_relationship(vec![Method::from_fn_1_1(switch, guard, |value: &bool| {
            Ok(*value)
        })])
        .unwrap();
    let selected_branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            switch,
            selected_output,
            |value: &bool| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![true], vec![selected_branch])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(switch),
            vec![(vec![true], vec![competing])],
            vec![],
        )
        .unwrap();
    sheet.write(mode, true).unwrap();

    sheet.propagate().unwrap();
    assert!(*sheet.read::<bool>(guard).unwrap());
    assert!(*sheet.read::<bool>(selected_output).unwrap());
    assert_eq!(sheet.selected_method(shared), Some(1));
    assert_eq!(sheet.selected_method(competing), Some(0));
    assert_eq!(sheet.selected_method(selected_branch), Some(0));
}

#[test]
/// Settles a guard's upstream assignment after releasing a previously forced source.
fn upstream_guard_assignment_settles_after_conditional_release() {
    let mut sheet = Sheet::new();
    let release = sheet.add_cell(false);
    let mode = sheet.add_cell(false);
    let guard = sheet.add_cell(false);
    let switch = sheet.add_cell(true);
    let selected_output = sheet.add_cell(false);
    let mode_input = sheet.add_cell(true);
    let force_mode = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            mode_input,
            mode,
            |value: &bool| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(release),
            vec![(vec![true], vec![force_mode])],
            vec![],
        )
        .unwrap();
    sheet.write(mode, true).unwrap();
    sheet.write(release, true).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(mode));

    let shared = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(mode, guard, |value: &bool| Ok(*value)),
            Method::from_fn_1_1(guard, mode, |value: &bool| Ok(*value)),
        ])
        .unwrap();
    let competing = sheet
        .add_relationship(vec![Method::from_fn_1_1(switch, guard, |value: &bool| {
            Ok(*value)
        })])
        .unwrap();
    let selected_branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            switch,
            selected_output,
            |value: &bool| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![true], vec![selected_branch])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(switch),
            vec![(vec![true], vec![competing])],
            vec![],
        )
        .unwrap();
    sheet.validate().unwrap();
    sheet.write(release, false).unwrap();

    sheet.propagate().unwrap();
    assert!(*sheet.read::<bool>(guard).unwrap());
    assert!(*sheet.read::<bool>(selected_output).unwrap());
    assert_eq!(sheet.selected_method(shared), Some(1));
    assert_eq!(sheet.selected_method(competing), Some(0));
    assert_eq!(sheet.selected_method(force_mode), None);
}

#[test]
/// Evaluates a guard after an upstream conditional replaces its input producer.
fn upstream_input_producer_settles_before_guard() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(false);
    let guard = sheet.add_cell(false);
    let switch = sheet.add_cell(true);
    let selected_output = sheet.add_cell(false);

    let prerequisite = sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, guard, |value: &bool| {
            Ok(*value)
        })])
        .unwrap();
    let new_mode_producer = sheet
        .add_relationship(vec![Method::from_fn_1_1(switch, mode, |value: &bool| {
            Ok(!*value)
        })])
        .unwrap();
    let selected_branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            switch,
            selected_output,
            |value: &bool| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![true], vec![selected_branch])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(switch),
            vec![(vec![true], vec![new_mode_producer])],
            vec![],
        )
        .unwrap();
    sheet.write(mode, true).unwrap();

    sheet.propagate().unwrap();
    assert!(!*sheet.read::<bool>(mode).unwrap());
    assert!(!*sheet.read::<bool>(guard).unwrap());
    assert!(!*sheet.read::<bool>(selected_output).unwrap());
    assert_eq!(sheet.selected_method(prerequisite), Some(0));
    assert_eq!(sheet.selected_method(new_mode_producer), Some(0));
    assert_eq!(sheet.selected_method(selected_branch), None);
}

#[test]
/// Resolves a filter argument's conditional producer before reading its guard.
fn upstream_filter_argument_producer_settles_before_guard() {
    let mut sheet = Sheet::new();
    let switch = sheet.add_cell(true);
    let bound = sheet.add_cell(3_i32);
    let guard = sheet.add_cell(8_i32);
    let branch_output = sheet.add_cell(false);

    sheet
        .add_filter(
            guard,
            Filter::from_fn_1(bound, |value: &i32, bound: &i32| Ok((*value).min(*bound))),
        )
        .unwrap();
    let new_bound_producer = sheet
        .add_relationship(vec![Method::from_fn_1_1(switch, bound, |value: &bool| {
            Ok(if *value { 5 } else { 3 })
        })])
        .unwrap();
    let guard_branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            switch,
            branch_output,
            |value: &bool| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![3_i32], vec![guard_branch])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(switch),
            vec![(vec![true], vec![new_bound_producer])],
            vec![],
        )
        .unwrap();

    sheet.write(switch, false).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.changed().collect::<Vec<_>>().is_empty());

    sheet.write(switch, true).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(bound).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(guard).unwrap(), 5);
    assert!(!*sheet.read::<bool>(branch_output).unwrap());
    assert_eq!(sheet.selected_method(new_bound_producer), Some(0));
    assert_eq!(sheet.selected_method(guard_branch), None);
}

#[test]
/// Checks preservation of guard seed values when producer provenance matches.
fn guard_seed_values_are_preserved_for_matching_provenance() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(2_i32);
    let guard = sheet.add_cell(0_i32);
    let output = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(guard, guard, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(mode, guard, |value: &i32| Ok(*value + 1)),
            Method::from_fn_1_1(guard, mode, |value: &i32| Ok(*value)),
        ])
        .unwrap();
    let branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, output, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![3_i32], vec![branch])],
            vec![],
        )
        .unwrap();
    sheet.write(mode, 2_i32).unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(guard).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(output).unwrap(), 3);
}

/// Builds a guarded sheet whose `guard` seed callback reads `staged` (optionally through a
/// recursively seeded `inner` cell) while a guard prerequisite restages `staged`'s source.
///
/// Returns the sheet, the `staged` cell, the seed relationship reading it, the outer guard
/// cell.
fn restaged_seed_input_sheet(recursive: bool) -> (Sheet, CellId, RelationshipId, CellId) {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(5_i32);
    let staged = sheet.add_cell(0_i32);
    let guard = sheet.add_cell(0_i32);
    let sink = sheet.add_cell(0_i32);
    let output = sheet.add_cell(0_i32);

    // Two methods keep `staged` unforced, so its selected producer restages its source.
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(mode, staged, |value: &i32| Ok(*value)),
            Method::from_fn_1_1(staged, mode, |value: &i32| Ok(*value)),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(guard, guard, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    let guard_seed_input = if recursive {
        let inner = sheet.add_cell(0_i32);
        let inner_sink = sheet.add_cell(0_i32);
        sheet
            .add_relationship(vec![Method::from_fn_1_1(inner, inner, |value: &i32| {
                Ok(*value)
            })])
            .unwrap();
        sheet
            .add_relationship(vec![
                Method::from_fn_2_1([staged, inner_sink], inner, |value: &i32, _: &i32| {
                    Ok(*value + 10)
                }),
                Method::from_fn_2_1([staged, inner], inner_sink, |_: &i32, value: &i32| {
                    Ok(*value)
                }),
            ])
            .unwrap();
        inner
    } else {
        staged
    };
    let seed_relationship = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([guard_seed_input, sink], guard, |value: &i32, _: &i32| {
                Ok(*value + 1)
            }),
            Method::from_fn_2_1([guard_seed_input, guard], sink, |_: &i32, value: &i32| {
                Ok(*value)
            }),
        ])
        .unwrap();
    let branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, output, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![1_i32, 11_i32], vec![branch])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional::<i32>(MatchExpr::cell(staged), vec![], vec![])
        .unwrap();
    sheet.write(mode, 5_i32).unwrap();
    (sheet, staged, seed_relationship, guard)
}

/// Asserts that restaging a seed callback's source input returns a conflict.
fn assert_restaged_seed_input_conflicts(recursive: bool) {
    let (mut sheet, staged, seed_relationship, _) = restaged_seed_input_sheet(recursive);

    let error = sheet.propagate().unwrap_err();

    assert!(
        matches!(
            error,
            Error::Conflict { ref sites }
                if sites.contains(&ErrorSite::Cell(staged))
                    && (recursive || sites.contains(&ErrorSite::Relationship(seed_relationship)))
        ),
        "{error:?}"
    );
}

#[test]
/// Checks conflict rather than reuse of a seed with restaged source provenance.
fn restaged_guard_seed_source_input_conflicts_instead_of_reusing_stale_seed() {
    assert_restaged_seed_input_conflicts(false);
}

#[test]
/// Checks conflict rather than reuse of recursively restaged seed input.
fn restaged_recursive_guard_seed_input_conflicts_instead_of_reusing_stale_seed() {
    assert_restaged_seed_input_conflicts(true);
}
#[test]
/// Checks multi-output prerequisite values and retention of a stronger later aspiration.
fn multi_input_multi_output_guard_prerequisite_preserves_values() {
    let mut sheet = Sheet::new();
    let total = sheet.add_cell(1_i32);
    let sum = sheet.add_cell(0_i32);
    let lhs = sheet.add_cell(2_i32);
    let rhs = sheet.add_cell(3_i32);
    let branch_output = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![
            Method::new(
                vec![lhs, rhs, total],
                vec![total, sum],
                vec![TypeId::of::<i32>(); 3],
                vec![TypeId::of::<i32>(); 2],
                |inputs| {
                    let lhs = *inputs[0].downcast_ref::<i32>().unwrap();
                    let rhs = *inputs[1].downcast_ref::<i32>().unwrap();
                    let total = *inputs[2].downcast_ref::<i32>().unwrap();
                    let sum = lhs
                        .checked_add(rhs)
                        .ok_or_else(|| anyhow::anyhow!("overflow"))?;
                    Ok(vec![Box::new(total.max(sum)), Box::new(sum)])
                },
            ),
            Method::new(
                vec![total, sum],
                vec![lhs, rhs],
                vec![TypeId::of::<i32>(); 2],
                vec![TypeId::of::<i32>(); 2],
                |inputs| {
                    let sum = *inputs[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new(sum), Box::new(0_i32)])
                },
            ),
        ])
        .unwrap();
    let branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            sum,
            branch_output,
            |value: &i32| {
                value
                    .checked_mul(10)
                    .ok_or_else(|| anyhow::anyhow!("overflow"))
            },
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(sum),
            vec![(vec![5_i32], vec![branch])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional::<i32>(MatchExpr::cell(total), vec![], vec![])
        .unwrap();
    sheet.write(lhs, 2_i32).unwrap();
    sheet.write(rhs, 3_i32).unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(total).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(sum).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(branch_output).unwrap(), 50);
    sheet.write(total, 12_i32).unwrap();
    sheet.write(lhs, 2_i32).unwrap();
    sheet.write(rhs, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(total).unwrap(), 12);
    assert_eq!(*sheet.read::<i32>(sum).unwrap(), 5);
}
#[test]
/// Checks the error sites for a self-referencing guard seed cycle.
fn self_referencing_guard_seed_cycle_reports_sites() {
    let (mut sheet, a, _b, _c, _d, _s, rel1, rel2) = seed_cycle_sheet();
    let output = sheet.add_cell(false);
    let branch_output = sheet.add_cell(false);
    let branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            output,
            branch_output,
            |value: &bool| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(a),
            vec![(vec![0_i32], vec![branch])],
            vec![],
        )
        .unwrap();

    let error = sheet.propagate().unwrap_err();

    assert!(matches!(
        error,
        Error::SeedCycle { ref sites }
            if sites.contains(&ErrorSite::Relationship(rel1))
                && sites.contains(&ErrorSite::Relationship(rel2))
    ));
}

#[test]
/// Checks reclamping after the active branch settles a dynamic bound.
fn conditional_bound_filter_runs_after_branch() {
    for reverse_relationship_order in [false, true] {
        let mut sheet = Sheet::new();
        let mode = sheet.add_cell(1_i32);
        let matched = sheet.add_cell(false);
        let x = sheet.add_cell(8_i32);
        let bound = sheet.add_cell(10_i32);

        sheet
            .add_filter(
                x,
                Filter::from_fn_1(bound, |value: &i32, bound: &i32| Ok((*value).min(*bound))),
            )
            .unwrap();

        let derive_match = || Method::from_fn_1_1(mode, matched, |value: &i32| Ok(*value > 0));
        let branch = if reverse_relationship_order {
            sheet.add_relationship(vec![derive_match()]).unwrap();
            sheet
                .add_relationship(vec![Method::from_fn_1_1(mode, bound, |_: &i32| Ok(3_i32))])
                .unwrap()
        } else {
            let branch = sheet
                .add_relationship(vec![Method::from_fn_1_1(mode, bound, |_: &i32| Ok(3_i32))])
                .unwrap();
            sheet.add_relationship(vec![derive_match()]).unwrap();
            branch
        };
        sheet
            .add_conditional(
                MatchExpr::cell(matched),
                vec![(vec![true], vec![branch])],
                vec![],
            )
            .unwrap();

        sheet.propagate().unwrap();

        assert_eq!(*sheet.read::<i32>(bound).unwrap(), 3);
        assert_eq!(*sheet.read::<i32>(x).unwrap(), 3);
    }
}

#[test]
/// Checks branch selection using the conformed guard value.
fn filtered_guard_value_determines_branch_selection() {
    let mut sheet = Sheet::new();
    let guard = sheet.add_cell(8_i32);
    let bound = sheet.add_cell(3_i32);
    let output = sheet.add_cell(0_i32);

    sheet
        .add_filter(
            guard,
            Filter::from_fn_1(bound, |value: &i32, bound: &i32| Ok((*value).min(*bound))),
        )
        .unwrap();

    let branch = sheet
        .add_relationship(vec![Method::from_fn_1_1(guard, output, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![(vec![3_i32], vec![branch])],
            vec![],
        )
        .unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(guard).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(output).unwrap(), 3);
}

#[test]
/// Checks source/derived publication when switching between self-reference and plain writes.
fn cell_shadowed_as_self_ref_in_one_branch_and_plain_reassignment_in_another() {
    // p == 0: a <= b enforced by a two-way self-referencing relationship.
    // p != 0 (default): a and b are mutually assignable (two methods, neither
    // structurally forced), so whichever is the stronger (more recently written)
    // cell wins and becomes the new source, exactly as an unconditional two-method
    // relationship would behave -- being inside a conditional does not, on its own,
    // shadow a genuinely choosable output.
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(4_i32);
    let b = sheet.add_cell(9_i32);

    let rel_self_ref = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    let rel_swap = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, a, |y: &i32| Ok(*y)),
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![0_i32], vec![rel_self_ref])],
            vec![rel_swap],
        )
        .unwrap();

    // p == 0: self-referencing branch. a=4, b=9 already satisfy a <= b: unchanged.
    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 4);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 9);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 4);
    assert_eq!(*sheet.source::<i32>(b).unwrap(), 9);

    // p == 1: default (swap) branch. b is the more recently written cell, so
    // a <- b -- and, since rel_swap is not structurally forced (either cell could
    // be the source), a's source is overwritten just like an ordinary derived
    // cell, not preserved.
    sheet.write(a, 4_i32).unwrap();
    sheet.write(b, 20_i32).unwrap();
    sheet.write(p, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 20);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 20);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 20);
    assert_eq!(*sheet.source::<i32>(b).unwrap(), 20);

    // Back to p == 0: self-ref recomputed fresh from each cell's own source --
    // both now 20, since rel_swap already overwrote a's source above.
    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 20);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 20);
}

#[test]
/// Checks ordinary publication for an unforced conditional method's output.
fn unforced_conditional_relationship_does_not_shadow_its_losing_cell() {
    // A two-method mutual relationship (`a := b; b := a;`), active only while a
    // conditional's key matches -- e.g. adam-lang-book's constrain.adm2. Neither
    // method is self-referencing, and with two live methods the relationship is
    // never structurally forced, so activating it must behave exactly like an
    // ordinary (unconditional) two-method relationship: the losing cell's source
    // is overwritten, not preserved for later reveal.
    let mut sheet = Sheet::new();
    let constrain = sheet.add_cell(false);
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(10_i32);

    let rel = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, a, |x: &i32| Ok(*x)),
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(constrain),
            vec![(vec![true], vec![rel])],
            vec![],
        )
        .unwrap();

    // Inactive: both cells are plain, untouched sources.
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 10);
    assert!(sheet.is_source(a));
    assert!(sheet.is_source(b));

    // Active: b has higher strength (added after a), so a <- b, and a's source is
    // overwritten (not shadowed) -- matching an unconditional two-method
    // relationship's behavior.
    sheet.write(constrain, true).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 10);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 10);

    // Deactivating again does not reveal a stale original value: a's source was
    // genuinely overwritten while the relationship was active, so it stays 10.
    sheet.write(constrain, false).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 10);
}

#[test]
/// Checks restored write priority when conditional forcing changes to a reversible relationship.
fn conditional_forcing_restores_priority_for_reversible_release() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let input = sheet.add_cell(30_i32);
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let force = sheet
        .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
        .unwrap();
    let reversible = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![force]), (vec![2_i32], vec![reversible])],
            vec![],
        )
        .unwrap();
    sheet.write(b, 22_i32).unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 30);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
    sheet.write(input, 40_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 40);
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(a));
    assert_eq!(
        (
            *sheet.read::<i32>(a).unwrap(),
            *sheet.read::<i32>(b).unwrap()
        ),
        (11, 11)
    );
}

/// Checks write order and same-value writes while conditional forcing is active.
#[test]
fn conditional_forcing_preserves_write_order_and_same_value_writes() {
    let make_sheet = || {
        let mut sheet = Sheet::new();
        let mode = sheet.add_cell(0_i32);
        let input = sheet.add_cell(30_i32);
        let a = sheet.add_cell(11_i32);
        let b = sheet.add_cell(22_i32);
        let force = sheet
            .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
            .unwrap();
        let reversible = sheet
            .add_relationship(vec![
                Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
                Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
            ])
            .unwrap();
        sheet
            .add_conditional(
                MatchExpr::cell(mode),
                vec![(vec![1_i32], vec![force]), (vec![2_i32], vec![reversible])],
                vec![],
            )
            .unwrap();
        (sheet, mode, a, b)
    };

    let (mut sheet, mode, a, b) = make_sheet();
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.write(b, 22_i32).unwrap();
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(b));
    assert_eq!(
        (
            *sheet.read::<i32>(a).unwrap(),
            *sheet.read::<i32>(b).unwrap()
        ),
        (22, 22)
    );

    let (mut sheet, mode, a, b) = make_sheet();
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(b, 22_i32).unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(a));
    assert_eq!(
        (
            *sheet.read::<i32>(a).unwrap(),
            *sheet.read::<i32>(b).unwrap()
        ),
        (11, 11)
    );

    let (mut sheet, mode, a, b) = make_sheet();
    sheet.write(b, 22_i32).unwrap();
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(a));
    assert_eq!(
        (
            *sheet.read::<i32>(a).unwrap(),
            *sheet.read::<i32>(b).unwrap()
        ),
        (11, 11)
    );
}

/// Checks that switching between conditional forcing causes preserves priority.
#[test]
fn conditional_forcing_switches_between_independent_conditions() {
    let mut sheet = Sheet::new();
    let first = sheet.add_cell(false);
    let second = sheet.add_cell(false);
    let first_input = sheet.add_cell(30_i32);
    let second_input = sheet.add_cell(35_i32);
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let force_first = sheet
        .add_relationship(vec![Method::from_fn_1_1(first_input, a, |v: &i32| Ok(*v))])
        .unwrap();
    let force_second = sheet
        .add_relationship(vec![Method::from_fn_1_1(second_input, a, |v: &i32| Ok(*v))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(first),
            vec![(vec![true], vec![force_first])],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(second),
            vec![(vec![true], vec![force_second])],
            vec![],
        )
        .unwrap();
    sheet.write(b, 22_i32).unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.write(first, true).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(a));
    assert!(!sheet.is_source(a));
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 30);

    sheet.write(first, false).unwrap();
    sheet.write(second, true).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 35);
    sheet.write(second_input, 40_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 40);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);

    sheet.write(second, false).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(a));
    assert!(!sheet.is_forced(a));
    assert_eq!(
        (
            *sheet.read::<i32>(a).unwrap(),
            *sheet.read::<i32>(b).unwrap()
        ),
        (11, 11)
    );
}

/// Checks that simultaneous conditional causes retain a cascaded output's priority.
#[test]
fn simultaneous_forcing_causes_retain_shared_cascade_priority() {
    let mut sheet = Sheet::new();
    let first = sheet.add_cell(false);
    let second = sheet.add_cell(false);
    let first_input = sheet.add_cell(30_i32);
    let second_input = sheet.add_cell(40_i32);
    let d = sheet.add_cell(0_i32);
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let c = sheet.add_cell(9_i32);
    let force_a = sheet
        .add_relationship(vec![Method::from_fn_1_1(first_input, a, |v: &i32| Ok(*v))])
        .unwrap();
    let force_b = sheet
        .add_relationship(vec![Method::from_fn_1_1(second_input, b, |v: &i32| Ok(*v))])
        .unwrap();
    let force_d = sheet
        .add_relationship(vec![Method::from_fn_1_1(second_input, d, |v: &i32| Ok(*v))])
        .unwrap();
    let force_a_from_d = sheet
        .add_relationship(vec![Method::from_fn_1_1(d, a, |v: &i32| Ok(*v))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, c], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
            Method::from_fn_2_1([a, b], c, |x: &i32, y: &i32| {
                x.checked_add(*y).ok_or_else(|| anyhow::anyhow!("overflow"))
            }),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(first),
            vec![
                (vec![true], vec![force_a]),
                (vec![false], vec![force_a_from_d]),
            ],
            vec![],
        )
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(second),
            vec![(vec![true], vec![force_b, force_d])],
            vec![],
        )
        .unwrap();
    sheet.write(a, 1_i32).unwrap();
    sheet.write(b, 2_i32).unwrap();
    sheet.write(c, 9_i32).unwrap();
    sheet.write(first, true).unwrap();
    sheet.write(second, true).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(c));
    assert_eq!(*sheet.source::<i32>(c).unwrap(), 9);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 70);

    sheet.write(first_input, 50_i32).unwrap();
    sheet.write(second_input, 60_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(c));
    assert_eq!(*sheet.source::<i32>(c).unwrap(), 9);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 110);

    sheet.write(first, false).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(c));
    assert_eq!(*sheet.source::<i32>(c).unwrap(), 9);

    sheet.write(second, false).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.is_forced(c));
    assert!(sheet.is_source(c));
    assert_eq!(*sheet.source::<i32>(c).unwrap(), 9);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 9);
}

/// Checks that conditional forcing preserves an ordinary-derived priority and value.
#[test]
fn conditional_forcing_preserves_ordinary_derived_priority() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let force_input = sheet.add_cell(30_i32);
    let d = sheet.add_cell(3_i32);
    let b = sheet.add_cell(22_i32);
    let a = sheet.add_cell(1_i32);
    let force = sheet
        .add_relationship(vec![Method::from_fn_1_1(force_input, b, |v: &i32| Ok(*v))])
        .unwrap();
    let ordinary_reversible = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |value: &i32| Ok(*value)),
            Method::from_fn_1_1(b, a, |value: &i32| Ok(*value)),
        ])
        .unwrap();
    let released_reversible = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, d, |value: &i32| Ok(*value + 200)),
            Method::from_fn_1_1(d, b, |value: &i32| Ok(*value + 100)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![
                (vec![0_i32], vec![ordinary_reversible]),
                (vec![1_i32], vec![force]),
                (vec![2_i32], vec![released_reversible]),
            ],
            vec![],
        )
        .unwrap();
    sheet.write(b, 22_i32).unwrap();
    sheet.write(a, 10_i32).unwrap();
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 10);
    assert_eq!(*sheet.source::<i32>(b).unwrap(), 10);
    assert!(!sheet.is_source(b));

    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(b));
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 30);
    assert_eq!(*sheet.source::<i32>(b).unwrap(), 10);
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(d));
    assert!(!sheet.is_source(b));
    assert_eq!(
        (
            *sheet.read::<i32>(b).unwrap(),
            *sheet.read::<i32>(d).unwrap()
        ),
        (103, 3)
    );
    assert_eq!(*sheet.source::<i32>(b).unwrap(), 103);
}

/// Checks that self-referencing seeds and spring-back survive conditional forcing.
#[test]
fn conditional_forcing_preserves_self_referencing_aspiration() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let input = sheet.add_cell(30_i32);
    let limit = sheet.add_cell(5_i32);
    let a = sheet.add_cell(4_i32);
    let force = sheet
        .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
        .unwrap();
    let self_reference = sheet
        .add_relationship(vec![Method::from_fn_2_1(
            [a, limit],
            a,
            |value: &i32, maximum: &i32| Ok((*value).min(*maximum)),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![
                (vec![1_i32], vec![force]),
                (vec![2_i32], vec![self_reference]),
            ],
            vec![],
        )
        .unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 30);

    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.is_forced(a));
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 5);
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(a));
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 11);
}

/// Checks that a remembered priority selects an independent conditional guard.
#[test]
fn conditional_release_priority_drives_independent_guard_preplan() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    let input = sheet.add_cell(11_i32);
    let a = sheet.add_cell(1_i32);
    let guard = sheet.add_cell(2_i32);
    let force = sheet
        .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, guard, |v: &i32| Ok(*v + 100)),
            Method::from_fn_1_1(guard, a, |v: &i32| Ok(*v + 200)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![force])],
            vec![],
        )
        .unwrap();
    sheet.write(guard, 22_i32).unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.validate().unwrap();
    sheet.propagate().unwrap();

    sheet.write(mode, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);

    let from_a = sheet.add_cell(111_i32);
    let from_guard = sheet.add_cell(222_i32);
    let output = sheet.add_cell(0_i32);
    let branch_from_a = sheet
        .add_relationship(vec![Method::from_fn_1_1(from_a, output, |v: &i32| Ok(*v))])
        .unwrap();
    let branch_from_guard = sheet
        .add_relationship(vec![Method::from_fn_1_1(from_guard, output, |v: &i32| {
            Ok(*v)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(guard),
            vec![
                (vec![111_i32], vec![branch_from_a]),
                (vec![22_i32], vec![branch_from_guard]),
            ],
            vec![],
        )
        .unwrap();
    sheet.validate().unwrap();
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_source(a));
    assert_eq!(*sheet.read::<i32>(guard).unwrap(), 111);
    assert_eq!(*sheet.read::<i32>(output).unwrap(), 111);
}

/// Checks shadowing and restoration through cascaded forced outputs.
#[test]
fn cascaded_forced_output_of_an_unconditional_relationship_shadows_and_reverts() {
    // R1 (a -> b, single method) lives in a conditional and forces b only while
    // active. R2 (b <-> c, two methods) is itself unconditional, but once R1 is
    // active, R2's c -> b method would double-write b, so c becomes forced too --
    // purely via cascading through the planner's forced-output fixpoint, not
    // because R2 is registered under any conditional. c's output must still be
    // shadowed while forced, preserving its own original source underneath --
    // otherwise it would be permanently overwritten by the cascaded value, with
    // no original left to fall back to once R1 deactivates and the cascade lifts.
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(2_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(9_i32);

    let rel_force = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 10))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1)),
            Method::from_fn_1_1(c, b, |x: &i32| Ok(*x + 1)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_force])],
            vec![],
        )
        .unwrap();

    // p == 1: R1 active, forces b, which cascades to force c too.
    sheet.write(p, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 20);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 21);
    assert_eq!(
        *sheet.source::<i32>(c).unwrap(),
        9,
        "c's cascade-forced output must be shadowed, preserving its own original source"
    );

    // p == 0: R1 inactive, cascade lifts, and R2 is a genuine two-way choice
    // again. c's remembered pre-force priority keeps its original value as the
    // source, and b is freshly derived from it.
    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(
        *sheet.read::<i32>(b).unwrap(),
        10,
        "b must be derived from c's remembered source value"
    );
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 9);
}

#[test]
/// Checks acyclic diamond resolution when outer cells have stronger aspirations.
fn diamond_relationships_resolve_when_outer_cells_outrank_shared_cells() {
    // Reproduces begin/examples/diamond.adm2: R1{a,b,c} and R2{b,c,d} are triangle
    // relationships sharing b and c. Writing a then d makes them outrank the
    // never-written b and c (strength order: d > a > c > b). {a, d} can never both be
    // sources for this structure -- whichever of R1/R2 is fixed to use the other's
    // shared cell as input needs that cell already determined, but only the other
    // relationship can determine it, and it has the same problem in reverse. Since a
    // and d can't coexist, the strength-optimal resolution must sacrifice the *lower*
    // of the two (a) and promote the next-highest remaining cell (c) instead --
    // keeping d and c as sources, deriving a and b. Before this change, propagate()
    // returned Error::Conflict for this exact case -- see
    // docs/superpowers/specs/2026-08-04-cyclic-constraint-planner-design.md.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0.0_f64);
    let b = sheet.add_cell(0.0_f64);
    let c = sheet.add_cell(0.0_f64);
    let d = sheet.add_cell(0.0_f64);
    let r1 = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], c, |x: &f64, y: &f64| Ok(x * y)),
            Method::from_fn_2_1([a, c], b, |x: &f64, y: &f64| Ok(y / x)),
            Method::from_fn_2_1([b, c], a, |x: &f64, y: &f64| Ok(y / x)),
        ])
        .unwrap();
    let r2 = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], d, |x: &f64, y: &f64| Ok(x * y)),
            Method::from_fn_2_1([b, d], c, |x: &f64, y: &f64| Ok(y / x)),
            Method::from_fn_2_1([c, d], b, |x: &f64, y: &f64| Ok(y / x)),
        ])
        .unwrap();

    sheet.write(a, 3.0).unwrap();
    sheet.write(d, 24.0).unwrap();

    sheet.propagate().unwrap();

    let r1_idx = sheet.selected_method(r1).expect("r1 is planned");
    let r2_idx = sheet.selected_method(r2).expect("r2 is planned");
    let r1_out = sheet.method_outputs(r1, r1_idx).unwrap()[0];
    let r2_out = sheet.method_outputs(r2, r2_idx).unwrap()[0];

    assert_ne!(
        r1_out, r2_out,
        "no double-write between the two relationships"
    );

    // Strength order is d(24) > a(3) > c(0, default) > b(0, default). {a, d} can't
    // both be sources, so the strength-optimal plan sacrifices the lower of the two
    // (a) and keeps the higher (d); the next-highest remaining cell (c) becomes the
    // other source, not b.
    assert!(
        sheet.is_source(d),
        "d has the highest strength: must stay a source"
    );
    assert!(
        !sheet.is_source(a),
        "a cannot coexist with d as a source for this structure: must be derived"
    );
    assert!(
        sheet.is_source(c),
        "c outranks b among the remaining candidates: must be the other source"
    );
    assert!(
        !sheet.is_source(b),
        "b is the lowest-strength cell: must be derived"
    );
}

#[test]
/// Checks resolution of cascading claims across overlapping diamonds.
fn overlapping_diamond_chain_resolves_via_cascade() {
    // R1{a,b,c}, R2{b,c,d}, R3{c,d,e}: two overlapping diamonds (R1/R2 share b,c;
    // R2/R3 share c,d). a and e -- the two outer tips -- outrank the three shared
    // cells, exercising the cascade: resolving the first diamond must be able to
    // shrink the second rather than each being resolved in isolation.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0.0_f64);
    let b = sheet.add_cell(0.0_f64);
    let c = sheet.add_cell(0.0_f64);
    let d = sheet.add_cell(0.0_f64);
    let e = sheet.add_cell(0.0_f64);
    let r1 = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], c, |x: &f64, y: &f64| Ok(x * y)),
            Method::from_fn_2_1([a, c], b, |x: &f64, y: &f64| Ok(y / x)),
            Method::from_fn_2_1([b, c], a, |x: &f64, y: &f64| Ok(y / x)),
        ])
        .unwrap();
    let r2 = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], d, |x: &f64, y: &f64| Ok(x * y)),
            Method::from_fn_2_1([b, d], c, |x: &f64, y: &f64| Ok(y / x)),
            Method::from_fn_2_1([c, d], b, |x: &f64, y: &f64| Ok(y / x)),
        ])
        .unwrap();
    let r3 = sheet
        .add_relationship(vec![
            Method::from_fn_2_1([c, d], e, |x: &f64, y: &f64| Ok(x * y)),
            Method::from_fn_2_1([c, e], d, |x: &f64, y: &f64| Ok(y / x)),
            Method::from_fn_2_1([d, e], c, |x: &f64, y: &f64| Ok(y / x)),
        ])
        .unwrap();

    sheet.write(a, 3.0).unwrap();
    sheet.write(e, 24.0).unwrap();

    sheet.propagate().unwrap();

    let outputs: std::collections::HashSet<_> = [r1, r2, r3]
        .into_iter()
        .map(|r| {
            let idx = sheet
                .selected_method(r)
                .expect("every relationship is planned");
            sheet.method_outputs(r, idx).unwrap()[0]
        })
        .collect();
    assert_eq!(
        outputs.len(),
        3,
        "no two relationships may claim the same cell"
    );
    let sources = [a, b, c, d, e]
        .into_iter()
        .filter(|&x| sheet.is_source(x))
        .count();
    assert_eq!(sources, 2);
}

#[test]
/// Checks that a closed dependency loop remains unschedulable.
fn mutually_dependent_relationships_with_no_external_input_remain_cycle() {
    // x = f(y); y = g(x), each with only one method and no other cell involved: a
    // genuine algebraic loop with no valid acyclic execution order, regardless of
    // strength. Must return Error::Cycle, not Error::Conflict -- a method assignment
    // exists (each relationship's sole method is trivially selected), it's just
    // inescapably cyclic.
    let mut sheet = Sheet::new();
    let x = sheet.add_cell(0_i32);
    let y = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(y, x, |v: &i32| Ok(*v + 1))])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(x, y, |v: &i32| Ok(*v + 1))])
        .unwrap();
    assert!(matches!(sheet.propagate(), Err(Error::Cycle { .. })));
}

#[test]
/// Checks fixed Out registration without requirements.
fn add_out_succeeds_with_no_requirements() {
    let mut sheet = Sheet::new();
    let width = sheet.add_cell(0_i32);
    let height = sheet.add_cell(0_i32);
    let area = sheet.add_cell(0_i32);
    let writer = Method::from_fn_2_1([width, height], area, |w: &i32, h: &i32| Ok(w * h));
    let out = sheet.add_out(writer, Vec::<Requirement>::new()).unwrap();
    assert_eq!(out, area);
}

#[test]
/// Checks fixed Out registration with one attached requirement.
fn add_out_succeeds_with_one_requirement() {
    let mut sheet = Sheet::new();
    let width = sheet.add_cell(0_i32);
    let height = sheet.add_cell(0_i32);
    let max_area = sheet.add_cell(100_i32);
    let area = sheet.add_cell(0_i32);
    let writer = Method::from_fn_2_1([width, height], area, |w: &i32, h: &i32| {
        w.checked_mul(*h).ok_or_else(|| anyhow::anyhow!("overflow"))
    });
    let out = sheet
        .add_out(
            writer,
            vec![Requirement::from_fn_2(
                [area, max_area],
                |a: &i32, max: &i32| Ok(a <= max),
            )],
        )
        .unwrap();
    assert_eq!(sheet.cell_requirements(out).unwrap().len(), 1);
}

#[test]
/// Checks fixed Out registration with multiple attached requirements.
fn add_out_succeeds_with_multiple_requirements() {
    let mut sheet = Sheet::new();
    let width = sheet.add_cell(0_i32);
    let height = sheet.add_cell(0_i32);
    let max_width = sheet.add_cell(50_i32);
    let max_height = sheet.add_cell(50_i32);
    let area = sheet.add_cell(0_i32);
    let writer = Method::from_fn_2_1([width, height], area, |w: &i32, h: &i32| {
        w.checked_mul(*h).ok_or_else(|| anyhow::anyhow!("overflow"))
    });
    let out = sheet
        .add_out(
            writer,
            vec![
                Requirement::from_fn_2([width, max_width], |w: &i32, max: &i32| Ok(w <= max)),
                Requirement::from_fn_2([height, max_height], |h: &i32, max: &i32| Ok(h <= max)),
            ],
        )
        .unwrap();
    assert_eq!(sheet.cell_requirements(out).unwrap().len(), 2);
}

#[test]
/// Checks rejection of an Out writer without outputs.
fn add_out_returns_invalid_output_for_writer_with_zero_outputs() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let writer = Method::new(vec![a], vec![], vec![TypeId::of::<i32>()], vec![], |_| {
        Ok(vec![])
    });
    let result = sheet.add_out(writer, Vec::<Requirement>::new());
    assert!(matches!(result, Err(Error::InvalidOutput)));
}

#[test]
/// Checks rejection of an Out writer targeting multiple cells.
fn add_out_returns_invalid_output_for_writer_with_two_outputs() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);
    let writer = Method::new(
        vec![a],
        vec![b, c],
        vec![TypeId::of::<i32>()],
        vec![TypeId::of::<i32>(), TypeId::of::<i32>()],
        |args| {
            let x = args[0].downcast_ref::<i32>().unwrap();
            Ok(vec![Box::new(*x), Box::new(*x)])
        },
    );
    let result = sheet.add_out(writer, Vec::<Requirement>::new());
    assert!(matches!(result, Err(Error::InvalidOutput)));
}

#[test]
/// Registers independent checks without display metadata in the runtime.
fn add_out_accepts_multiple_requirements() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let writer = Method::from_fn_1_1(a, b, |x: &i32| Ok(*x));
    let result = sheet.add_out(
        writer,
        vec![
            Requirement::from_fn_1(a, |x: &i32| Ok(*x >= 0)),
            Requirement::from_fn_1(a, |x: &i32| Ok(*x < 100)),
        ],
    );
    assert_eq!(result.unwrap(), b);
    assert_eq!(sheet.cell_requirements(b).unwrap().len(), 2);
}

#[test]
/// Checks rejection of Out promotion for a cell with an existing writer.
fn add_out_returns_invalid_cell_kind_when_output_cell_already_has_a_relationship() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    // b already has an incoming relationship before add_out is attempted on it.
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    let c = sheet.add_cell(0_i32);
    let writer = Method::from_fn_1_1(c, b, |x: &i32| Ok(*x));
    let result = sheet.add_out(writer, Vec::<Requirement>::new());
    assert!(matches!(result, Err(Error::InvalidCellKind { .. })));
}

#[test]
/// Checks legal Out promotion of a previously registered conditional subject.
fn add_out_succeeds_when_output_cell_was_previously_a_conditional_match_cell() {
    // Superseded behavior (was `add_output_returns_invalid_cell_kind_when_output_cell_is_a_conditional_match_cell`,
    // asserting `Err(InvalidCellKind)`): `add_conditional` never records adjacency in
    // `cell.adj`/any relationship's outputs, so a plain match cell has no "prior use"
    // per `cell_has_prior_use` and remains free to become an `out` cell's writer target.
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(0_i32);
    sheet
        .add_conditional::<i32>(MatchExpr::cell(mode), vec![], vec![])
        .unwrap();
    let a = sheet.add_cell(0_i32);
    let writer = Method::from_fn_1_1(a, mode, |x: &i32| Ok(*x));
    let result = sheet.add_out(writer, Vec::<Requirement>::new());
    assert!(result.is_ok());
    assert_eq!(sheet.cell_kind(mode), Some(CellKind::Out));
}

#[test]
/// Checks legal use of an existing Out as another Out writer's input.
fn add_out_succeeds_when_writer_input_is_already_an_out_cell() {
    // Superseded behavior (was `add_output_returns_invalid_cell_kind_when_writer_input_is_already_an_output_cell`,
    // asserting `Err(InvalidCellKind)`): an `out` cell is no longer terminal — it
    // remains an ordinary, freely-referenceable cell everywhere except `write()` and a
    // second writer, so using one as another writer's input is legal.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_out(
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
            Vec::<Requirement>::new(),
        )
        .unwrap();
    let c = sheet.add_cell(0_i32);
    let result = sheet.add_out(
        Method::from_fn_1_1(b, c, |x: &i32| Ok(*x)),
        Vec::<Requirement>::new(),
    );
    assert!(result.is_ok());
}

#[test]
/// Checks legal use of an existing Out as a requirement input.
fn add_out_succeeds_when_requirement_input_is_already_an_out_cell() {
    // Superseded behavior (was `add_output_returns_invalid_cell_kind_when_requirement_input_is_already_an_output_cell`,
    // asserting `Err(InvalidCellKind)`): `Sheet::add_requirement`'s inputs may be any
    // cell in the sheet, with no kind restriction — an out cell is a legal requirement
    // input just like any other cell.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_out(
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
            Vec::<Requirement>::new(),
        )
        .unwrap();
    let c = sheet.add_cell(0_i32);
    let d = sheet.add_cell(0_i32);
    let result = sheet.add_out(
        Method::from_fn_1_1(c, d, |x: &i32| Ok(*x)),
        vec![Requirement::from_fn_1(b, |x: &i32| Ok(*x >= 0))],
    );
    assert!(result.is_ok());
}

#[test]
/// Checks a requirement reading its own governed Out value.
fn add_out_allows_a_requirement_to_reference_the_outputs_own_cell() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let result = sheet.add_out(
        Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
        vec![Requirement::from_fn_1(b, |x: &i32| Ok(*x >= 0))],
    );
    assert!(result.is_ok());
}

#[test]
/// Checks rejection of an external write to a fixed Out.
fn write_returns_invalid_cell_kind_for_an_output_cell() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_out(
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
            Vec::<Requirement>::new(),
        )
        .unwrap();
    assert!(matches!(
        sheet.write(b, 5_i32),
        Err(Error::InvalidCellKind { .. })
    ));
}

#[test]
/// Checks declaration-order enumeration of a cell's requirements.
fn cell_requirements_returns_requirement_ids_in_declaration_order() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let out = sheet
        .add_out(Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)), vec![])
        .unwrap();
    let first = sheet
        .add_requirement(out, Requirement::from_fn_1(a, |x: &i32| Ok(*x >= 0)))
        .unwrap();
    let second = sheet
        .add_requirement(out, Requirement::from_fn_1(a, |x: &i32| Ok(*x < 100)))
        .unwrap();
    assert_eq!(
        sheet.cell_requirements(out),
        Some([first, second].as_slice())
    );
}

#[test]
/// Checks governed-cell and ordered-input identities for an unlabeled requirement.
fn requirement_cell_and_inputs_return_correct_values() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let out = sheet
        .add_out(
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_1(a, |x: &i32| Ok(*x >= 0))],
        )
        .unwrap();
    let id = sheet.cell_requirements(out).unwrap()[0];
    assert_eq!(sheet.requirement_cell(id), Some(out));
    assert_eq!(sheet.requirement_inputs(id), Some([a].as_slice()));
}

#[test]
/// Checks absent requirement metadata for an unknown identity.
fn requirement_cell_inputs_return_none_for_invalid_id() {
    let sheet = Sheet::new();
    let id = RequirementId::default();
    assert_eq!(sheet.requirement_cell(id), None);
    assert_eq!(sheet.requirement_inputs(id), None);
}

#[test]
/// Checks absent successful requirement validation before propagation.
fn cell_requirements_valid_false_before_propagate() {
    let (sheet, out, ..) = sheet_with_area_output();
    assert!(!sheet.cell_requirements_valid(out));
}

#[test]
/// Checks successful requirement status after a conforming propagation.
fn cell_requirements_valid_true_when_requirement_holds() {
    let (mut sheet, out, width, height, _max_area) = sheet_with_area_output();
    sheet.write(width, 5_i32).unwrap();
    sheet.write(height, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.cell_requirements_valid(out));
    assert_eq!(sheet.violated_requirements(out).count(), 0);
}

#[test]
/// Checks enumeration of the failed requirement identity.
fn violated_requirements_lists_the_failing_requirement() {
    let (mut sheet, out, width, height, _max_area) = sheet_with_area_output();
    sheet.write(width, 50_i32).unwrap();
    sheet.write(height, 40_i32).unwrap();
    sheet.propagate().unwrap();
    let violated: Vec<_> = sheet.violated_requirements(out).collect();
    assert_eq!(violated.len(), 1);
    assert_eq!(violated, sheet.cell_requirements(out).unwrap());
}

#[test]
/// Checks exclusion of passing requirements from the violation subset.
fn violated_requirements_returns_only_the_failing_subset_of_multiple_requirements() {
    let mut sheet = Sheet::new();
    let width = sheet.add_cell(0_i32);
    let height = sheet.add_cell(0_i32);
    let max_width = sheet.add_cell(50_i32);
    let max_height = sheet.add_cell(50_i32);
    let area = sheet.add_cell(0_i32);
    let writer = Method::from_fn_2_1([width, height], area, |w: &i32, h: &i32| {
        w.checked_mul(*h).ok_or_else(|| anyhow::anyhow!("overflow"))
    });
    let out = sheet
        .add_out(
            writer,
            vec![
                Requirement::from_fn_2([width, max_width], |w: &i32, max: &i32| Ok(w <= max)),
                Requirement::from_fn_2([height, max_height], |h: &i32, max: &i32| Ok(h <= max)),
            ],
        )
        .unwrap();

    // width passes (10 <= 50); height fails (60 > 50).
    sheet.write(width, 10_i32).unwrap();
    sheet.write(height, 60_i32).unwrap();
    sheet.propagate().unwrap();

    assert!(!sheet.cell_requirements_valid(out));
    let violated: Vec<_> = sheet.violated_requirements(out).collect();
    assert_eq!(violated.len(), 1);
    assert_eq!(violated, [sheet.cell_requirements(out).unwrap()[1]]);
}

#[test]
/// Checks requirement-status recovery after a later conforming edit.
fn cell_requirements_valid_updates_across_propagate_calls() {
    let (mut sheet, out, width, height, _max_area) = sheet_with_area_output();
    sheet.write(width, 50_i32).unwrap();
    sheet.write(height, 40_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.cell_requirements_valid(out));

    sheet.write(height, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.cell_requirements_valid(out));
}

#[test]
/// Checks propagation failure from a requirement callback error.
fn requirement_function_error_aborts_propagate_with_method_failed() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_out(
            Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_1(a, |_: &i32| {
                Err(anyhow::anyhow!("check failed"))
            })],
        )
        .unwrap();
    assert!(matches!(sheet.propagate(), Err(Error::MethodFailed { .. })));
}

#[test]
/// Checks an isolated plain source's singleton contributor set.
fn contributing_cells_returns_self_for_plain_source_cell() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(5_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.contributing_cells(a), HashSet::from([a]));
}

#[test]
/// Checks singleton contributor queries before a completed plan exists.
fn contributing_cells_returns_singleton_before_propagate() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    assert_eq!(sheet.contributing_cells(b), HashSet::from([b]));
}

#[test]
/// Checks transitive root contributors through a derived chain.
fn contributing_cells_returns_root_sources_for_derived_chain() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(2_i32);
    let b = sheet.add_cell(0_i32);
    let c = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x * 2))])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(b, c, |x: &i32| Ok(*x + 1))])
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.contributing_cells(c), HashSet::from([a]));
}

#[test]
/// Checks self-aspiration and other inputs as self-reference contributors.
fn contributing_cells_includes_self_and_other_inputs_for_self_referencing_cell() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(3_i32);
    sheet
        .add_relationship(vec![Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| {
            Ok((*x).min(*y))
        })])
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 3);
    let contrib = sheet.contributing_cells(a);
    assert!(contrib.contains(&a));
    assert!(contrib.contains(&b));
}

#[test]
/// Checks active-branch contributors together with its controlling match cell.
fn contributing_cells_follows_active_conditional_branch_and_includes_match_cell() {
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let rel0 = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    let rel1 = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![0_i32], vec![rel0]), (vec![1_i32], vec![rel1])],
            vec![],
        )
        .unwrap();

    // Which cell is derived from which still follows only the active branch's data edge,
    // but the match cell (which chose that branch) must also be reported as a contributor —
    // writing p can flip which of a/b is the source.
    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.contributing_cells(b), HashSet::from([a, p]));

    sheet.write(p, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.contributing_cells(a), HashSet::from([b, p]));
}

#[test]
/// Checks contributor traversal across every viable direction, not only today's selection.
fn contributing_cells_includes_every_direction_of_an_unforced_multi_method_relationship() {
    // a * b = c -- three methods, one per direction (same shape as
    // strength_drives_method_selection). With a, b currently sources and c derived,
    // nothing here is forced: for a different strength ordering, any single cell could be
    // the one left as the free source, with the other two determining it. Tracing from
    // any one of them must therefore report the other two as contributors too -- not just
    // whichever pair the *current* strengths happen to have picked.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(2.0_f64);
    let b = sheet.add_cell(3.0_f64);
    let c = sheet.add_cell(0.0_f64);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], c, |x: &f64, y: &f64| Ok(x * y)),
            Method::from_fn_2_1([b, c], a, |x: &f64, y: &f64| Ok(y / x)),
            Method::from_fn_2_1([a, c], b, |x: &f64, y: &f64| Ok(y / x)),
        ])
        .unwrap();
    sheet.write(a, 2.0_f64).unwrap();
    sheet.write(b, 3.0_f64).unwrap();
    sheet.propagate().unwrap();
    assert!((*sheet.read::<f64>(c).unwrap() - 6.0).abs() < 1e-10);

    assert!(!sheet.is_forced(a));
    assert!(!sheet.is_forced(b));
    assert!(!sheet.is_forced(c));
    assert_eq!(sheet.contributing_cells(a), HashSet::from([a, b, c]));
    assert_eq!(sheet.contributing_cells(b), HashSet::from([a, b, c]));
    assert_eq!(sheet.contributing_cells(c), HashSet::from([a, b, c]));
}

#[test]
/// Checks transitive contributors of a conditional's derived match cell.
fn contributing_cells_includes_transitive_contributors_of_a_conditional_match_cell() {
    // p is itself derived (not a plain source) from x and y; a conditional branch only
    // defined for p == 1 writes target. With p == 3 (no branch match, no default), target
    // has no active producer at all -- but that absence is controlled by p, so p's own root
    // contributors x, y must show up as target's contributors too (p itself is an
    // intermediate derived cell, not a root, so it is correctly omitted -- same as any other
    // derived cell in the walk).
    let mut sheet = Sheet::new();
    let x = sheet.add_cell(1_i32);
    let y = sheet.add_cell(2_i32);
    let p = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_2_1([x, y], p, |a: &i32, b: &i32| {
            Ok(a + b)
        })])
        .unwrap();

    let target = sheet.add_cell(0_i32);
    let rel_branch_one = sheet
        .add_relationship(vec![Method::from_fn_1_1(p, target, |v: &i32| Ok(*v))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![1_i32], vec![rel_branch_one])],
            vec![],
        )
        .unwrap();

    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(p).unwrap(), 3);

    let contrib = sheet.contributing_cells(target);
    assert_eq!(contrib, HashSet::from([target, x, y]));
}

#[test]
/// Checks requirement contributors that lie outside the governed Out writer's inputs.
fn requirement_contributing_cells_unions_inputs_outside_writer() {
    let (mut sheet, out, width, height, max_area) = sheet_with_area_output();
    sheet.write(width, 5_i32).unwrap();
    sheet.write(height, 4_i32).unwrap();
    sheet.propagate().unwrap();
    let id = sheet.cell_requirements(out).unwrap()[0];
    let contrib = sheet.requirement_contributing_cells(id);
    assert_eq!(contrib, HashSet::from([width, height, max_area]));
}

#[test]
/// Checks an empty contributor set for an unknown requirement.
fn requirement_contributing_cells_returns_empty_for_invalid_id() {
    let sheet = Sheet::new();
    assert_eq!(
        sheet.requirement_contributing_cells(RequirementId::default()),
        HashSet::new()
    );
}

#[test]
/// Checks empty Out enumeration when none are registered.
fn out_cells_empty_for_sheet_with_no_out_cells() {
    let sheet = Sheet::new();
    assert_eq!(sheet.out_cells().count(), 0);
}

#[test]
/// Checks enumeration of every registered Out identity.
fn out_cells_iterates_every_live_out_cell() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let out_a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let out_b = sheet.add_cell(0_i32);

    sheet
        .add_out(Method::from_fn_1_1(a, out_a, |x: &i32| Ok(*x)), vec![])
        .unwrap();
    sheet
        .add_out(Method::from_fn_1_1(b, out_b, |x: &i32| Ok(*x)), vec![])
        .unwrap();

    let ids: HashSet<_> = sheet.out_cells().collect();
    assert_eq!(ids, HashSet::from([out_a, out_b]));
}

#[test]
/// Checks empty relevance when no requirements exist.
fn requirement_relevant_cells_empty_when_sheet_has_no_requirements() {
    let sheet = Sheet::new();
    assert_eq!(sheet.requirement_relevant_cells(), HashSet::new());
}

#[test]
/// Checks pre-propagation relevance of a requirement's governed Out.
fn requirement_relevant_cells_returns_out_cell_itself_before_propagate() {
    let (sheet, out, ..) = sheet_with_area_output();
    assert_eq!(sheet.requirement_relevant_cells(), HashSet::from([out]));
}

#[test]
/// Checks root-source relevance after requirement propagation.
fn requirement_relevant_cells_returns_root_sources_after_propagate() {
    let (mut sheet, _out, width, height, _max_area) = sheet_with_area_output();
    sheet.write(width, 5_i32).unwrap();
    sheet.write(height, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(
        sheet.requirement_relevant_cells(),
        HashSet::from([width, height])
    );
}

#[test]
/// Checks relevance union across requirements on different Out cells.
fn requirement_relevant_cells_unions_across_multiple_out_cells() {
    // Unlike the old `output_relevant_cells` (relevant for *any* out cell,
    // unconditionally), `requirement_relevant_cells` is scoped to cells with at least
    // one requirement (see its doc comment) — so, unlike the test this replaces, each
    // out cell here needs a (trivially-true) requirement attached to participate.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let out_a = sheet.add_cell(0_i32);
    let out_b = sheet.add_cell(0_i32);
    sheet
        .add_out(
            Method::from_fn_1_1(a, out_a, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_1(out_a, |_: &i32| Ok(true))],
        )
        .unwrap();
    sheet
        .add_out(
            Method::from_fn_1_1(b, out_b, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_1(out_b, |_: &i32| Ok(true))],
        )
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.requirement_relevant_cells(), HashSet::from([a, b]));
}

#[test]
/// Checks relevance updates after conditional activation changes producers.
fn requirement_relevant_cells_updates_when_a_different_relationship_becomes_active() {
    let mut sheet = Sheet::new();
    let p = sheet.add_cell(0_i32);
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let c = sheet.add_cell(0_i32);
    let rel0 = sheet
        .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
        .unwrap();
    let rel1 = sheet
        .add_relationship(vec![Method::from_fn_1_1(b, a, |x: &i32| Ok(*x))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(p),
            vec![(vec![0_i32], vec![rel0]), (vec![1_i32], vec![rel1])],
            vec![],
        )
        .unwrap();
    sheet
        .add_out(
            Method::from_fn_1_1(b, c, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_1(c, |_: &i32| Ok(true))],
        )
        .unwrap();

    sheet.write(p, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.requirement_relevant_cells(), HashSet::from([a, p]));

    sheet.write(p, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.requirement_relevant_cells(), HashSet::from([b, p]));
}

#[test]
/// Checks empty violation contributors without requirements.
fn requirement_violation_cells_empty_when_sheet_has_no_requirements() {
    let sheet = Sheet::new();
    assert_eq!(sheet.requirement_violation_cells(), HashSet::new());
}

#[test]
/// Checks empty violation contributors when every requirement passes.
fn requirement_violation_cells_empty_when_all_requirements_hold() {
    let (mut sheet, _out, width, height, _max_area) = sheet_with_area_output();
    sheet.write(width, 5_i32).unwrap();
    sheet.write(height, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.requirement_violation_cells(), HashSet::new());
}

#[test]
/// Checks root contributors of a failed requirement.
fn requirement_violation_cells_returns_contributing_cells_for_the_failing_requirement() {
    let (mut sheet, out, width, height, max_area) = sheet_with_area_output();
    sheet.write(width, 50_i32).unwrap();
    sheet.write(height, 40_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.cell_requirements_valid(out));
    assert_eq!(
        sheet.requirement_violation_cells(),
        HashSet::from([width, height, max_area])
    );
}

#[test]
/// Checks union of contributors across multiple failed requirements.
fn requirement_violation_cells_unions_across_multiple_violated_requirements() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let max_a = sheet.add_cell(5_i32);
    let out_a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(0_i32);
    let max_b = sheet.add_cell(5_i32);
    let out_b = sheet.add_cell(0_i32);

    sheet
        .add_out(
            Method::from_fn_1_1(a, out_a, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_2([a, max_a], |v: &i32, max: &i32| {
                Ok(v <= max)
            })],
        )
        .unwrap();
    sheet
        .add_out(
            Method::from_fn_1_1(b, out_b, |x: &i32| Ok(*x)),
            vec![Requirement::from_fn_2([b, max_b], |v: &i32, max: &i32| {
                Ok(v <= max)
            })],
        )
        .unwrap();

    sheet.write(a, 50_i32).unwrap();
    sheet.write(b, 50_i32).unwrap();
    sheet.propagate().unwrap();

    assert_eq!(
        sheet.requirement_violation_cells(),
        HashSet::from([a, max_a, b, max_b])
    );
}

#[test]
/// Checks refreshed violation contributors after later propagation.
fn requirement_violation_cells_updates_across_propagate_calls() {
    let (mut sheet, _out, width, height, _max_area) = sheet_with_area_output();
    sheet.write(width, 50_i32).unwrap();
    sheet.write(height, 40_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(!sheet.requirement_violation_cells().is_empty());

    sheet.write(height, 1_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.requirement_violation_cells(), HashSet::new());
}

#[test]
/// Checks preservation of a constraint-consistent edit in issue 182's inequality chain.
fn issue_182_inequality_chain_preserves_a_consistent_edit() {
    // a<=b<=c via two self-referencing relationships (the inequality.adm2 tutorial
    // shape). Writing a=25 then c=40 is jointly consistent (any b in [25,40] satisfies
    // a<=b<=c), so both edits must survive across two separate propagate() rounds.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet.propagate().unwrap();
    sheet.write(a, 25_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(c, 40_i32).unwrap();
    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(a).unwrap(), 25);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 25);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 40);
}

#[test]
/// Checks the inequality-chain result that distinguishes the correct seed choice.
fn issue_182_inequality_chain_discriminating_case_unchanged() {
    // The case that must stay correct: stays are already consistent (11 <= 20 <= 100),
    // so nothing needs to move.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet.propagate().unwrap();
    sheet.write(a, 11_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(c, 0_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(c, 100_i32).unwrap();
    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(a).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 20);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);
}

#[test]
/// Checks repropagation when a later inequality-chain edit falls below an earlier one.
fn issue_182_inequality_chain_later_edit_below_earlier_one_repropagates() {
    // a<=b<=c again. Writing a=25 raises b to 25 too. Writing c=24 then makes the
    // chain jointly inconsistent unless a also moves down: r2's min-method is
    // self-referencing on b, and its seed must be b's aspiration from r1 (b := max(a,
    // b) = 25, build_seeds folding r1's method from a's source) rather than b's stale
    // source of 20 -- otherwise b snaps to 20 and drags a down to 20 with it,
    // discarding a's higher-strength 25 for a value nobody asked for. Seeding from 25
    // instead lets r2 settle b (and so a, via r1) at 24, the strongest value
    // consistent with both edits.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet.propagate().unwrap();
    sheet.write(a, 25_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(c, 24_i32).unwrap();
    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(a).unwrap(), 24);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 24);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 24);
}

#[test]
/// Checks seed-method selection against the release elimination state.
fn seed_method_selection_follows_elimination_state() {
    let mut sheet = Sheet::new();
    let x = sheet.add_cell(0_i32);
    let b = sheet.add_cell(3_i32);
    let a = sheet.add_cell(10_i32);
    let i32_type = TypeId::of::<i32>();

    sheet
        .add_relationship(vec![
            Method::new(
                vec![b],
                vec![x, a],
                vec![i32_type],
                vec![i32_type, i32_type],
                |_| Ok(vec![Box::new(100_i32), Box::new(1_i32)]),
            ),
            Method::new(
                vec![a, b],
                vec![x, b],
                vec![i32_type, i32_type],
                vec![i32_type, i32_type],
                |args| {
                    let aa = *args[0].downcast_ref::<i32>().unwrap();
                    let bb = *args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new(aa + bb), Box::new(bb)])
                },
            ),
            Method::new(
                vec![x, b],
                vec![a, b],
                vec![i32_type, i32_type],
                vec![i32_type, i32_type],
                |args| {
                    let xx = *args[0].downcast_ref::<i32>().unwrap();
                    let bb = *args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new(xx - bb), Box::new(bb)])
                },
            ),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(x, x, |value: &i32| {
            Ok((*value).max(14))
        })])
        .unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(x).unwrap(), 14);
}

#[test]
/// Checks stable inequality propagation across repeated edits to one cell.
fn issue_182_inequality_chain_survives_two_consecutive_edits_to_the_same_cell() {
    // a<=b<=c again. Writing a=25 raises b to 25. Writing c=24 correctly pulls a and b
    // down to 24 (issue_182_inequality_chain_later_edit_below_earlier_one_repropagates).
    // A THIRD edit to c (23, continuing to slide down) guards against any mechanism that
    // only rebuilds a self-referencing input's seed correctly on the *first* round a
    // relationship claims it: build_seeds recomputes b's seed from a's `source` fresh
    // every round regardless of how many consecutive rounds r2 has claimed b, so a and b
    // must keep sliding down to 23 rather than springing back to their untouched
    // declared values (10, 20) on this second consecutive round.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet.propagate().unwrap();
    sheet.write(a, 25_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(c, 24_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.write(c, 23_i32).unwrap();
    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(a).unwrap(), 23);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 23);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 23);
}

#[test]
/// Checks aspiration restoration when a previously raising bound is lowered.
fn issue_182_inequality_chain_springs_back_when_the_raising_edit_is_lowered() {
    // a<=b<=c. Writing a=100 raises b and c to 100 (a pushes the whole chain up). Then
    // writing a=0 releases that pressure: b and c must spring back to their own
    // untouched declared values (20, 30), not stay pinned at 100. b's derived value
    // (100) is stale once a stops forcing it up; build_seeds recomputes b's and c's
    // seeds from `source` fresh every round, so the spring-back falls out of seedfill
    // directly rather than needing any dedicated unwind logic.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet.propagate().unwrap();
    sheet.write(a, 100_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);

    sheet.write(a, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 0);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 20);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 30);
}

#[test]
/// Checks inequality-chain spring-back without history-dependent hysteresis.
fn issue_182_inequality_chain_has_no_spring_back_hysteresis_when_dragging_a_bound() {
    // Simulates dragging the `c` slider in the a<=b<=c tutorial after writing a=25:
    // down through the point where the chain fully collapses (a=b=c=20), then back up.
    // At every step a and b must equal min(c, 25) -- a's stored aspiration, clamped by
    // c. The two-method min/max encoding on its own cannot raise a "sunk" cell back up
    // when c relaxes (a single execution pass only lowers); seedfill removes that
    // hysteresis by rebuilding each self-referencing input's value from source every
    // round, so b re-aspires to a=25 and both climb back as c does.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet.propagate().unwrap();
    sheet.write(a, 25_i32).unwrap();
    sheet.propagate().unwrap();

    // Slide c down past the collapse point, then back up above a's stored 25.
    for c_val in [29, 28, 25, 24, 23, 22, 21, 20, 21, 24, 30, 40] {
        sheet.write(c, c_val).unwrap();
        sheet.propagate().unwrap();
        let expected = c_val.min(25);
        assert_eq!(*sheet.read::<i32>(a).unwrap(), expected, "a at c={c_val}");
        assert_eq!(*sheet.read::<i32>(b).unwrap(), expected, "b at c={c_val}");
        assert_eq!(*sheet.read::<i32>(c).unwrap(), c_val);
    }
}

#[test]
/// Checks retention of a middle-cell edit after editing a previously untouched endpoint.
fn issue_182_inequality_chain_writing_the_middle_cell_then_an_untouched_endpoint_keeps_its_edit() {
    // a<=b<=c again, but this time the *middle* cell is written directly, unlike every
    // other issue_182 case above (which only ever writes the two endpoints). write(a,
    // 100) drags the whole chain up to 100; write(b, 50) then correctly pulls a down to
    // meet it (b now outranks a's stale write). The regression: a third write to c --
    // even to its already-current value of 100 -- must not resurrect a's stale strength
    // and drag b back up to 100. b's higher-strength edit must still stand.
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(42_i32);
    let c = sheet.add_cell(100_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();

    sheet.propagate().unwrap();
    sheet.write(a, 100_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);

    sheet.write(b, 50_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 50);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 50);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);

    sheet.write(c, 100_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 50);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 50);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);
}

#[test]
/// Checks that late conditional registration preserves unconditional seed folding.
fn registering_conditional_after_propagation_preserves_unconditional_seed_folding() {
    let mut sheet = Sheet::new();
    let x = sheet.add_cell(4_i32);
    let sink_a = sheet.add_cell(0_i32);
    let sink_b = sheet.add_cell(0_i32);
    let b = sheet.add_cell(3_i32);
    let a = sheet.add_cell(5_i32);
    let input = sheet.add_cell(5_i32);
    let int_type = std::any::TypeId::of::<i32>();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(input, a, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(x, x, |value: &i32| Ok(*value))])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::new(
                vec![a, x, sink_a],
                vec![sink_a],
                vec![int_type; 3],
                vec![int_type],
                |args| {
                    let lhs = args[0].downcast_ref::<i32>().unwrap();
                    let rhs = args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new((*lhs).min(*rhs))])
                },
            ),
            Method::new(
                vec![a, x, sink_a],
                vec![x],
                vec![int_type; 3],
                vec![int_type],
                |args| {
                    let lhs = args[0].downcast_ref::<i32>().unwrap();
                    let rhs = args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new((*lhs).max(*rhs))])
                },
            ),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::new(
                vec![x, b, sink_b],
                vec![x],
                vec![int_type; 3],
                vec![int_type],
                |args| {
                    let lhs = args[0].downcast_ref::<i32>().unwrap();
                    let rhs = args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new((*lhs).min(*rhs))])
                },
            ),
            Method::new(
                vec![x, b, sink_b],
                vec![sink_b],
                vec![int_type; 3],
                vec![int_type],
                |args| {
                    let lhs = args[0].downcast_ref::<i32>().unwrap();
                    let rhs = args[1].downcast_ref::<i32>().unwrap();
                    Ok(vec![Box::new((*lhs).max(*rhs))])
                },
            ),
        ])
        .unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 5);
    assert_eq!(*sheet.read::<i32>(x).unwrap(), 5);

    // The guard adds no forcing: both phases must fold with a's derived priority.
    sheet
        .add_conditional(
            MatchExpr::cell(x),
            vec![(vec![3_i32, 5_i32], vec![])],
            vec![],
        )
        .unwrap();
    sheet.propagate().unwrap();

    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.source::<i32>(x).unwrap(), 4);
    assert_eq!(*sheet.read::<i32>(x).unwrap(), 3);
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(x).unwrap(), 3);
}

#[test]
/// Checks strength-ordered folding of sibling seed contributions.
fn sibling_seed_fold_uses_strength_order() {
    // Build the cells in x,a,b,c order so the values stay the required 4,5,3,10 while
    // the explicit strengths satisfy a < b < c and both sibling inputs outrank x. That
    // forces x's seed to fold both a<=x and x<=b, making the result depend on sibling
    // fold order unless seedfill sorts them by input strength.
    let mut forward = Sheet::new();
    let x = forward.add_cell(4_i32);
    let a = forward.add_cell(5_i32);
    let b = forward.add_cell(3_i32);
    let c = forward.add_cell(10_i32);
    forward
        .add_relationship(vec![
            Method::from_fn_2_1([x, c], x, |lhs: &i32, rhs: &i32| Ok((*lhs).min(*rhs))),
            Method::from_fn_2_1([x, c], c, |lhs: &i32, rhs: &i32| Ok((*lhs).max(*rhs))),
        ])
        .unwrap();
    forward
        .add_relationship(vec![
            Method::from_fn_2_1([a, x], a, |lhs: &i32, rhs: &i32| Ok((*lhs).min(*rhs))),
            Method::from_fn_2_1([a, x], x, |lhs: &i32, rhs: &i32| Ok((*lhs).max(*rhs))),
        ])
        .unwrap();
    forward
        .add_relationship(vec![
            Method::from_fn_2_1([x, b], x, |lhs: &i32, rhs: &i32| Ok((*lhs).min(*rhs))),
            Method::from_fn_2_1([x, b], b, |lhs: &i32, rhs: &i32| Ok((*lhs).max(*rhs))),
        ])
        .unwrap();

    let mut reversed = Sheet::new();
    let x_rev = reversed.add_cell(4_i32);
    let a_rev = reversed.add_cell(5_i32);
    let b_rev = reversed.add_cell(3_i32);
    let c_rev = reversed.add_cell(10_i32);
    reversed
        .add_relationship(vec![
            Method::from_fn_2_1([x_rev, c_rev], x_rev, |lhs: &i32, rhs: &i32| {
                Ok((*lhs).min(*rhs))
            }),
            Method::from_fn_2_1([x_rev, c_rev], c_rev, |lhs: &i32, rhs: &i32| {
                Ok((*lhs).max(*rhs))
            }),
        ])
        .unwrap();
    reversed
        .add_relationship(vec![
            Method::from_fn_2_1([x_rev, b_rev], x_rev, |lhs: &i32, rhs: &i32| {
                Ok((*lhs).min(*rhs))
            }),
            Method::from_fn_2_1([x_rev, b_rev], b_rev, |lhs: &i32, rhs: &i32| {
                Ok((*lhs).max(*rhs))
            }),
        ])
        .unwrap();
    reversed
        .add_relationship(vec![
            Method::from_fn_2_1([a_rev, x_rev], a_rev, |lhs: &i32, rhs: &i32| {
                Ok((*lhs).min(*rhs))
            }),
            Method::from_fn_2_1([a_rev, x_rev], x_rev, |lhs: &i32, rhs: &i32| {
                Ok((*lhs).max(*rhs))
            }),
        ])
        .unwrap();

    forward.propagate().unwrap();
    reversed.propagate().unwrap();

    assert_eq!(*forward.read::<i32>(x).unwrap(), 3);
    assert_eq!(*reversed.read::<i32>(x_rev).unwrap(), 3);
}

#[test]
/// Checks insertion-order independence when sibling seed strengths tie.
fn sibling_seed_fold_ties_ignore_relationship_insertion_order() {
    /// Creates an integer maximum method with a declared but value-irrelevant third input.
    fn max_with_phantom(lhs: CellId, rhs: CellId, phantom: CellId, output: CellId) -> Method {
        Method::new(
            vec![lhs, rhs, phantom],
            vec![output],
            vec![
                TypeId::of::<i32>(),
                TypeId::of::<i32>(),
                TypeId::of::<i32>(),
            ],
            vec![TypeId::of::<i32>()],
            |args| {
                let lhs = args[0]
                    .downcast_ref::<i32>()
                    .expect("type checked at add_relationship");
                let rhs = args[1]
                    .downcast_ref::<i32>()
                    .expect("type checked at add_relationship");
                Ok(vec![Box::new((*lhs).max(*rhs))])
            },
        )
    }

    /// Creates an integer minimum method with a declared but value-irrelevant third input.
    fn min_with_phantom(lhs: CellId, rhs: CellId, phantom: CellId, output: CellId) -> Method {
        Method::new(
            vec![lhs, rhs, phantom],
            vec![output],
            vec![
                TypeId::of::<i32>(),
                TypeId::of::<i32>(),
                TypeId::of::<i32>(),
            ],
            vec![TypeId::of::<i32>()],
            |args| {
                let lhs = args[0]
                    .downcast_ref::<i32>()
                    .expect("type checked at add_relationship");
                let rhs = args[1]
                    .downcast_ref::<i32>()
                    .expect("type checked at add_relationship");
                Ok(vec![Box::new((*lhs).min(*rhs))])
            },
        )
    }

    /// Builds equivalent sibling constraints in the requested insertion order.
    fn build_sheet(reverse_siblings: bool) -> (Sheet, CellId) {
        let mut sheet = Sheet::new();
        let x = sheet.add_cell(4_i32);
        let a = sheet.add_cell(5_i32);
        let b = sheet.add_cell(3_i32);
        let c = sheet.add_cell(10_i32);
        let shared_strongest = sheet.add_cell(0_i32);
        sheet
            .add_relationship(vec![
                Method::from_fn_2_1([x, c], x, |lhs: &i32, rhs: &i32| Ok((*lhs).min(*rhs))),
                Method::from_fn_2_1([x, c], c, |lhs: &i32, rhs: &i32| Ok((*lhs).max(*rhs))),
            ])
            .unwrap();

        let a_le_x = vec![
            min_with_phantom(a, x, shared_strongest, a),
            max_with_phantom(a, x, shared_strongest, x),
        ];
        let x_le_b = vec![
            min_with_phantom(b, x, shared_strongest, x),
            max_with_phantom(b, x, shared_strongest, b),
        ];
        if reverse_siblings {
            sheet.add_relationship(x_le_b).unwrap();
            sheet.add_relationship(a_le_x).unwrap();
        } else {
            sheet.add_relationship(a_le_x).unwrap();
            sheet.add_relationship(x_le_b).unwrap();
        }

        (sheet, x)
    }

    let (mut forward, x) = build_sheet(false);
    let (mut reversed, x_rev) = build_sheet(true);

    forward.propagate().unwrap();
    reversed.propagate().unwrap();

    assert_eq!(*forward.read::<i32>(x).unwrap(), 3);
    assert_eq!(*reversed.read::<i32>(x_rev).unwrap(), 3);
}

/// Builds the `a <= b <= c` tutorial chain (`inequality.adm2`) with declared values
/// 10, 20, 30, already propagated once.
fn inequality_chain() -> (Sheet, CellId, CellId, CellId) {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(10_i32);
    let b = sheet.add_cell(20_i32);
    let c = sheet.add_cell(30_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([a, b], a, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([a, b], b, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet
        .add_relationship(vec![
            Method::from_fn_2_1([b, c], b, |x: &i32, y: &i32| Ok((*x).min(*y))),
            Method::from_fn_2_1([b, c], c, |x: &i32, y: &i32| Ok((*x).max(*y))),
        ])
        .unwrap();
    sheet.propagate().unwrap();
    (sheet, a, b, c)
}

#[test]
/// Checks retention of another cell's aspiration after a redundant write.
fn inequality_chain_redundant_write_does_not_discard_another_cells_edit() {
    // a<=b<=c. write(b, 100) raises c to 100 and leaves a alone (10, 100, 100). A
    // *redundant* write of a's own current value (10) -- what a slider drag or arrow-key
    // nudge emits before it emits a new one -- claims a and b through their
    // self-referencing methods but changes nothing. That round must not cost b its
    // edit's explicit strength: the following write(a, 9) is still consistent with
    // b=100, so b and c must stay at 100 rather than springing back to their declared
    // 20 and 30.
    let (mut sheet, a, b, c) = inequality_chain();
    sheet.write(b, 100_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 10);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);

    sheet.write(a, 10_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 10);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);

    sheet.write(a, 9_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 9);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 100);
    assert_eq!(*sheet.read::<i32>(c).unwrap(), 100);
}

#[test]
/// Checks retention of a middle-cell aspiration while dragging the lower endpoint.
fn inequality_chain_dragging_the_low_end_keeps_the_middle_cells_edit() {
    // a<=b<=c after write(b, 100): dragging a across many intermediate values (the
    // stream of writes a slider emits) must leave b and c pinned at b's edit of 100
    // whenever a <= 100, and push the whole chain up only while a exceeds it. Every
    // round re-claims b and c self-referencingly, so this also guards against b's
    // explicit strength decaying over a long run of rounds rather than on just one.
    let (mut sheet, a, b, c) = inequality_chain();
    sheet.write(b, 100_i32).unwrap();
    sheet.propagate().unwrap();

    for a_val in [10, 9, 8, 5, 0, 5, 50, 100, 120, 100, 50, 10] {
        sheet.write(a, a_val).unwrap();
        sheet.propagate().unwrap();
        let expected = a_val.max(100);
        assert_eq!(*sheet.read::<i32>(a).unwrap(), a_val, "a at a={a_val}");
        assert_eq!(*sheet.read::<i32>(b).unwrap(), expected, "b at a={a_val}");
        assert_eq!(*sheet.read::<i32>(c).unwrap(), expected, "c at a={a_val}");
    }
}

/// Checks recursive seed spring-back and aspiration preservation after repeated warm propagations.
#[test]
fn inequality_chain_warm_rounds_preserve_current_aspirations() {
    let (mut sheet, a, b, c) = inequality_chain();
    for _ in 0..4 {
        sheet.propagate().unwrap();
    }
    for (value, expected) in [(100_i32, [100, 100, 100]), (0, [0, 20, 30])] {
        sheet.write(a, value).unwrap();
        sheet.propagate().unwrap();
        for (&cell, value) in [a, b, c].iter().zip(expected) {
            assert_eq!(*sheet.read::<i32>(cell).unwrap(), value);
        }
        assert_eq!(*sheet.source::<i32>(b).unwrap(), 20);
        assert_eq!(*sheet.source::<i32>(c).unwrap(), 30);
        for _ in 0..3 {
            sheet.propagate().unwrap();
            assert_eq!(*sheet.read::<i32>(b).unwrap(), expected[1]);
            assert_eq!(*sheet.read::<i32>(c).unwrap(), expected[2]);
        }
    }
    sheet.write(b, 100_i32).unwrap();
    sheet.propagate().unwrap();
    for value in [10_i32, 9, 120, 50, 0] {
        sheet.write(a, value).unwrap();
        sheet.propagate().unwrap();
        assert_eq!(*sheet.read::<i32>(b).unwrap(), value.max(100));
        assert_eq!(*sheet.read::<i32>(c).unwrap(), value.max(100));
        assert_eq!(*sheet.source::<i32>(b).unwrap(), 100);
        assert_eq!(*sheet.source::<i32>(c).unwrap(), 30);
    }
}

/// Checks seed-cycle failure keeps the last completed display across warm rounds and recovery.
#[test]
fn conditional_seed_cycle_preserves_completed_queries_and_recovers() {
    let (mut sheet, mode, selected, a, b, c, d) = conditional_seed_cycle_sheet();
    sheet.write(mode, 0_i32).unwrap();
    for _ in 0..4 {
        sheet.propagate().unwrap();
    }
    let relationships = sheet.relationships().collect::<Vec<_>>();
    let choices = relationships
        .iter()
        .map(|id| {
            (
                sheet.selected_method(*id),
                sheet.is_relationship_forced(*id),
            )
        })
        .collect::<Vec<_>>();
    let cells = [selected, a, b, c, d];
    let before = cells.map(|id| {
        (
            *sheet.read::<i32>(id).unwrap(),
            *sheet.source::<i32>(id).unwrap(),
            sheet.is_source(id),
            sheet.is_forced(id),
        )
    });
    sheet.write(mode, 1_i32).unwrap();
    assert!(matches!(sheet.propagate(), Err(Error::SeedCycle { .. })));
    assert_eq!(sheet.changed().count(), 0);
    for (&cell, expected) in cells.iter().zip(before) {
        assert_eq!(
            (
                *sheet.read::<i32>(cell).unwrap(),
                *sheet.source::<i32>(cell).unwrap(),
                sheet.is_source(cell),
                sheet.is_forced(cell),
            ),
            expected
        );
    }
    for (&relationship, expected) in relationships.iter().zip(&choices) {
        assert_eq!(
            (
                sheet.selected_method(relationship),
                sheet.is_relationship_forced(relationship)
            ),
            *expected
        );
    }
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(selected).unwrap(), 0);
    for (&relationship, expected) in relationships.iter().zip(&choices) {
        assert_eq!(
            (
                sheet.selected_method(relationship),
                sheet.is_relationship_forced(relationship)
            ),
            *expected
        );
    }
}

#[test]
/// Checks the exact cell and relationship sites of a seed cycle.
fn seed_cycle_reports_exact_sites() {
    let (mut sheet, a, b, _c, _d, _s, rel1, rel2) = seed_cycle_sheet();

    let err = sheet.propagate().unwrap_err();

    assert!(matches!(
        err,
        Error::SeedCycle { sites }
            if sites
                == vec![
                    ErrorSite::Cell(a),
                    ErrorSite::Relationship(rel1),
                    ErrorSite::Cell(b),
                    ErrorSite::Relationship(rel2),
                ]
    ));
}

#[test]
/// Returns a conditional seed-cycle error after a successful propagation.
fn conditional_seed_cycle_returns_error_after_success() {
    let (mut sheet, mode, selected, _, _, _, _) = conditional_seed_cycle_sheet();
    sheet.write(mode, 0_i32).unwrap();
    sheet.propagate().unwrap();
    let changed_after_success: Vec<_> = sheet.changed().collect();
    assert!(changed_after_success.contains(&selected));
    assert!(!changed_after_success.is_empty());

    sheet.write(mode, 1_i32).unwrap();

    let err = sheet.propagate().unwrap_err();

    assert!(matches!(err, Error::SeedCycle { .. }));
}

#[test]
/// Checks propagation against current prerequisite and conditional values.
fn propagation_uses_current_preplan_and_conditional_values() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_cell(1_i32);
    let selected = sheet.add_cell(0_i32);
    let output = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, selected, |value: &i32| {
            Ok(*value)
        })])
        .unwrap();
    let active = sheet
        .add_relationship(vec![Method::from_fn_1_1(
            selected,
            output,
            |value: &i32| Ok(*value),
        )])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::from_fn_1(selected, |value: &i32| Ok(*value)),
            vec![(vec![1_i32], vec![active])],
            vec![],
        )
        .unwrap();

    sheet.propagate().unwrap();

    assert_eq!(*sheet.read::<i32>(selected).unwrap(), 1);
    assert_eq!(*sheet.read::<i32>(output).unwrap(), 1);
}

#[test]
/// Returns a seed-cycle error for an active conditional branch.
fn conditional_seed_cycle_in_active_branch_returns_error() {
    let (mut sheet, _, _, _, _, _, rel1, rel2) = seed_cycle_sheet();
    let mode = sheet.add_cell(0_i32);
    let selected = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, selected, |_value: &i32| {
            Ok(1_i32)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(selected),
            vec![(vec![1_i32], vec![rel1, rel2])],
            vec![],
        )
        .unwrap();

    let err = sheet.propagate().unwrap_err();

    assert!(matches!(err, Error::SeedCycle { .. }));
}

/// Builds the mutually dependent self-reference seed fixture and returns its diagnostic handles.
fn seed_cycle_sheet() -> (
    Sheet,
    CellId,
    CellId,
    CellId,
    CellId,
    CellId,
    RelationshipId,
    RelationshipId,
) {
    let mut sheet = Sheet::new();
    let c = sheet.add_cell(-1_i32);
    let d = sheet.add_cell(-2_i32);
    let a = sheet.add_cell(0_i32);
    let b = sheet.add_cell(10_i32);
    let s = sheet.add_cell(7_i32);
    sheet
        .add_relationship(vec![Method::new(
            vec![a, s],
            vec![a],
            vec![TypeId::of::<i32>(), TypeId::of::<i32>()],
            vec![TypeId::of::<i32>()],
            |args| Ok(vec![Box::new(*args[1].downcast_ref::<i32>().unwrap())]),
        )])
        .unwrap();
    let rel1 = sheet
        .add_relationship(vec![
            Method::new(
                vec![a, b, c],
                vec![a],
                vec![
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                ],
                vec![TypeId::of::<i32>()],
                |args| Ok(vec![Box::new(*args[1].downcast_ref::<i32>().unwrap())]),
            ),
            Method::new(
                vec![a, b, c],
                vec![c],
                vec![
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                ],
                vec![TypeId::of::<i32>()],
                |args| {
                    Ok(vec![Box::new(
                        (*args[2].downcast_ref::<i32>().unwrap()).max(1000),
                    )])
                },
            ),
        ])
        .unwrap();
    let rel2 = sheet
        .add_relationship(vec![
            Method::new(
                vec![b, a, d],
                vec![b],
                vec![
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                ],
                vec![TypeId::of::<i32>()],
                |args| Ok(vec![Box::new(*args[1].downcast_ref::<i32>().unwrap())]),
            ),
            Method::new(
                vec![b, a, d],
                vec![d],
                vec![
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                    TypeId::of::<i32>(),
                ],
                vec![TypeId::of::<i32>()],
                |args| {
                    Ok(vec![Box::new(
                        (*args[2].downcast_ref::<i32>().unwrap()).max(2000),
                    )])
                },
            ),
        ])
        .unwrap();
    (sheet, a, b, c, d, s, rel1, rel2)
}

/// Builds a conditional seed-cycle fixture and identifies its published-value cells.
fn conditional_seed_cycle_sheet() -> (Sheet, CellId, CellId, CellId, CellId, CellId, CellId) {
    let (mut sheet, a, b, c, d, _s, rel1, rel2) = seed_cycle_sheet();
    let mode = sheet.add_cell(1_i32);
    let selected = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(mode, selected, |v: &i32| Ok(*v))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(selected),
            vec![(vec![1_i32], vec![rel1, rel2])],
            vec![],
        )
        .unwrap();
    (sheet, mode, selected, a, b, c, d)
}
