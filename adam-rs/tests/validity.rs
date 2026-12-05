//! Exercises validity over selected producers and recursively attached requirements.

use adam_rs::{CellValidity, Filter, MatchExpr, Method, Requirement, Sheet};
use std::{cell::Cell, rc::Rc};

/// Keeps passing predicates distinct from the validity of their declared inputs.
#[test]
fn passing_requirement_reads_invalid_requirement_input() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    sheet
        .add_requirement(a, Requirement::from_fn_1(b, |_: &i32| Ok(true)))
        .unwrap();
    let failed = sheet
        .add_requirement(b, Requirement::from_fn_1(b, |_: &i32| Ok(false)))
        .unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.cell_requirements_valid(a));
    assert!(!sheet.cell_valid(a));
    assert_eq!(sheet.cell_validity()[&a].violations, vec![failed]);
}

/// Reports every live cell as unevaluated until a successful propagation.
#[test]
fn validity_before_propagation_has_no_evaluated_witnesses() {
    let mut sheet = Sheet::new();
    assert!(sheet.cell_validity().is_empty());
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_source(2_i32);
    sheet
        .add_requirement(a, Requirement::from_fn_1(a, |_: &i32| Ok(false)))
        .unwrap();
    let validity = sheet.cell_validity();
    assert_eq!(validity.len(), 2);
    for cell in [a, b] {
        assert_eq!(
            validity[&cell],
            CellValidity {
                valid: false,
                violations: vec![],
            }
        );
        assert!(!sheet.cell_valid(cell));
    }
    sheet.propagate().unwrap();
    assert!(sheet.cell_valid(b));
    assert!(!sheet.cell_valid(a));
}

/// Terminates requirement cycles and orders distinct shared witnesses by registration.
#[test]
fn requirement_cycles_and_shared_inputs_preserve_distinct_ordered_witnesses() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let c = sheet.add_cell(3_i32);
    let d = sheet.add_cell(4_i32);
    let unrelated = sheet.add_cell(5_i32);
    sheet
        .add_requirement(
            a,
            Requirement::from_fn_2([b, d], |_: &i32, _: &i32| Ok(true)),
        )
        .unwrap();
    sheet
        .add_requirement(b, Requirement::from_fn_1(c, |_: &i32| Ok(true)))
        .unwrap();
    sheet
        .add_requirement(c, Requirement::from_fn_1(a, |_: &i32| Ok(true)))
        .unwrap();
    sheet
        .add_requirement(d, Requirement::from_fn_1(c, |_: &i32| Ok(true)))
        .unwrap();
    let first = sheet
        .add_requirement(c, Requirement::from_fn_1(c, |_: &i32| Ok(false)))
        .unwrap();
    let other = sheet
        .add_requirement(
            unrelated,
            Requirement::from_fn_1(unrelated, |_: &i32| Ok(false)),
        )
        .unwrap();
    let second = sheet
        .add_requirement(b, Requirement::from_fn_1(b, |_: &i32| Ok(false)))
        .unwrap();
    sheet.propagate().unwrap();
    let validity = sheet.cell_validity();
    for cell in [a, b, c, d] {
        assert!(!validity[&cell].valid);
        assert_eq!(validity[&cell].violations, [first, second]);
    }
    assert_eq!(validity[&unrelated].violations, [other]);
}

/// Follows only the selected direction and includes failing intermediate outputs.
#[test]
fn selected_producers_exclude_alternate_inputs_and_include_intermediate_outputs() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let output = sheet.add_cell(0_i32);
    let rel = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    sheet
        .add_out(Method::from_fn_1_1(b, output, |v: &i32| Ok(*v)), vec![])
        .unwrap();
    let failed = sheet
        .add_requirement(b, Requirement::from_fn_1(b, |_: &i32| Ok(false)))
        .unwrap();
    sheet.write(a, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(rel), Some(0));
    assert!(sheet.cell_valid(a));
    assert_eq!(sheet.cell_validity()[&b].violations, [failed]);
    assert_eq!(sheet.cell_validity()[&output].violations, [failed]);
    sheet.write(b, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(rel), Some(1));
    assert_eq!(sheet.cell_validity()[&a].violations, [failed]);
}

/// Keeps selector failures out of an active relationship's unselected direction.
#[test]
fn conditional_selectors_only_invalidate_selected_outputs_and_their_consumers() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_source(true);
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let independent = sheet.add_cell(0_i32);
    let relationship = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![true], vec![relationship])],
            vec![],
        )
        .unwrap();
    sheet
        .add_out(
            Method::from_fn_1_1(a, independent, |v: &i32| Ok(*v)),
            vec![],
        )
        .unwrap();
    let failed = sheet
        .add_requirement(mode, Requirement::from_fn_1(mode, |_: &bool| Ok(false)))
        .unwrap();
    sheet.write(a, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(relationship), Some(0));
    let validity = sheet.cell_validity();
    assert_eq!(validity[&b].violations, [failed]);
    assert!(validity[&a].valid);
    assert!(validity[&independent].valid);
    assert!(!sheet.cell_valid(b));
    assert!(sheet.cell_valid(a));
    assert!(sheet.cell_valid(independent));
    sheet.write(b, 4_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(relationship), Some(1));
    let validity = sheet.cell_validity();
    assert_eq!(validity[&a].violations, [failed]);
    assert_eq!(validity[&independent].violations, [failed]);
    assert!(validity[&b].valid);
}

/// Excludes inactive branch inputs until an attached requirement explicitly reads them.
#[test]
fn inactive_branch_values_are_excluded_unless_read_by_a_requirement() {
    let mut sheet = Sheet::new();
    let mode = sheet.add_source(true);
    let left = sheet.add_source(1_i32);
    let right = sheet.add_source(2_i32);
    let output = sheet.add_cell(0_i32);
    let left_rel = sheet
        .add_relationship(vec![Method::from_fn_1_1(left, output, |v: &i32| Ok(*v))])
        .unwrap();
    let right_rel = sheet
        .add_relationship(vec![Method::from_fn_1_1(right, output, |v: &i32| Ok(*v))])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(mode),
            vec![(vec![true], vec![left_rel])],
            vec![right_rel],
        )
        .unwrap();
    let failed = sheet
        .add_requirement(right, Requirement::from_fn_1(right, |_: &i32| Ok(false)))
        .unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.cell_valid(output));
    sheet.write(mode, false).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.cell_validity()[&output].violations, [failed]);
    sheet.write(mode, true).unwrap();
    sheet
        .add_requirement(output, Requirement::from_fn_1(right, |_: &i32| Ok(true)))
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.cell_validity()[&output].violations, [failed]);
}

/// Includes selectors governing absent producers, but not inactive value inputs.
#[test]
fn selectors_govern_producer_absence_transitively() {
    let mut sheet = Sheet::new();
    let control = sheet.add_source(false);
    let selector = sheet.add_cell(false);
    let inactive = sheet.add_source(1_i32);
    let output = sheet.add_cell(0_i32);
    let downstream = sheet.add_cell(0_i32);
    sheet
        .add_relationship(vec![Method::from_fn_1_1(control, selector, |v: &bool| {
            Ok(*v)
        })])
        .unwrap();
    let conditional = sheet
        .add_relationship(vec![Method::from_fn_1_1(inactive, output, |v: &i32| {
            Ok(*v)
        })])
        .unwrap();
    sheet
        .add_conditional(
            MatchExpr::cell(selector),
            vec![(vec![true], vec![conditional])],
            vec![],
        )
        .unwrap();
    sheet
        .add_out(
            Method::from_fn_1_1(output, downstream, |v: &i32| Ok(*v)),
            vec![],
        )
        .unwrap();
    let failed = sheet
        .add_requirement(
            control,
            Requirement::from_fn_1(control, |_: &bool| Ok(false)),
        )
        .unwrap();
    let inactive_failed = sheet
        .add_requirement(
            inactive,
            Requirement::from_fn_1(inactive, |_: &i32| Ok(false)),
        )
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(conditional), None);
    let validity = sheet.cell_validity();
    assert_eq!(validity[&selector].violations, [failed]);
    assert_eq!(validity[&output].violations, [failed]);
    assert_eq!(validity[&downstream].violations, [failed]);
    sheet.write(control, true).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(
        sheet.cell_validity()[&downstream].violations,
        [failed, inactive_failed]
    );
}

/// Includes dynamic conforming arguments and excludes diagnostic-only filter arguments.
#[test]
fn filters_only_contribute_inputs_when_they_conform_values() {
    let mut sheet = Sheet::new();
    let limit = sheet.add_source(5_i32);
    let source = sheet.add_source(10_i32);
    let independent = sheet.add_source(10_i32);
    let output = sheet.add_cell(0_i32);
    let self_reference = sheet.add_cell(10_i32);
    for cell in [source, output, self_reference] {
        sheet
            .add_filter(
                cell,
                Filter::from_fn_1(limit, |v: &i32, max: &i32| Ok((*v).min(*max))),
            )
            .unwrap();
    }
    sheet
        .add_relationship(vec![Method::from_fn_1_1(independent, output, |v: &i32| {
            Ok(*v)
        })])
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(
            self_reference,
            self_reference,
            |v: &i32| Ok(*v),
        )])
        .unwrap();
    let failed = sheet
        .add_requirement(limit, Requirement::from_fn_1(limit, |_: &i32| Ok(false)))
        .unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(source).unwrap(), 5);
    assert!(sheet.filter_violation(output).is_some());
    assert!(sheet.filter_violation(self_reference).is_some());
    let validity = sheet.cell_validity();
    assert_eq!(validity[&source].violations, [failed]);
    assert!(validity[&output].valid);
    assert!(validity[&self_reference].valid);
    assert!(validity[&independent].valid);
}

/// Observes cached results without rerunning callbacks or consuming pending edits.
#[test]
fn validity_queries_do_not_execute_callbacks_or_propagate() {
    let calls = Rc::new(Cell::new(0_usize));
    let mut sheet = Sheet::new();
    let input = sheet.add_source(-1_i32);
    let output = sheet.add_cell(0_i32);
    let count = calls.clone();
    let relationship = sheet
        .add_relationship(vec![Method::from_fn_1_1(input, output, move |v: &i32| {
            count.set(count.get() + 1);
            Ok(*v)
        })])
        .unwrap();
    let count = calls.clone();
    sheet
        .add_filter(
            output,
            Filter::from_fn_0(move |v: &i32| {
                count.set(count.get() + 1);
                Ok(*v)
            }),
        )
        .unwrap();
    let count = calls.clone();
    let failed = sheet
        .add_requirement(
            output,
            Requirement::from_fn_1(output, move |v: &i32| {
                count.set(count.get() + 1);
                Ok(*v > 0)
            }),
        )
        .unwrap();
    let count = calls.clone();
    sheet
        .add_conditional(
            MatchExpr::from_fn_1(input, move |v: &i32| {
                count.set(count.get() + 1);
                Ok(*v < 0)
            }),
            vec![(vec![true], vec![relationship])],
            vec![],
        )
        .unwrap();
    sheet.propagate().unwrap();
    let before = calls.get();
    assert!(before > 0);
    sheet.write(input, 1_i32).unwrap();
    assert_eq!(sheet.cell_validity()[&output].violations, [failed]);
    assert!(!sheet.cell_valid(output));
    assert_eq!(calls.get(), before);
    assert_eq!(*sheet.read::<i32>(input).unwrap(), 1);
    assert_eq!(*sheet.read::<i32>(output).unwrap(), -1);
}
