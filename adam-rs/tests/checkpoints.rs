//! Exercises reusable editable-state checkpoints without replay or propagation.

use adam_rs::{
    CellId, Filter, FilterViolation, MatchExpr, Method, RelationshipId, Requirement, Sheet,
};
use std::{cell::Cell, rc::Rc};

/// Restores selected producer dependencies and their transitive violation witnesses.
#[test]
fn checkpoint_restores_transitive_validity_and_witnesses() {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    let failed = sheet
        .add_requirement(b, Requirement::from_fn_1(b, |v: &i32| Ok(*v > 0)))
        .unwrap();
    sheet.write(b, -1_i32).unwrap();
    sheet.propagate().unwrap();
    let saved = sheet.checkpoint();
    let validity = sheet.cell_validity();
    assert_eq!(validity[&a].violations, [failed]);
    assert_eq!(validity[&b].violations, [failed]);
    sheet.write(a, 3_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.cell_valid(a));
    assert!(sheet.cell_valid(b));
    sheet.restore(&saved);
    assert_eq!(sheet.cell_validity(), validity);
    assert!(!sheet.cell_valid(a));
    sheet.write(a, -2_i32).unwrap();
    sheet.propagate().unwrap();
    assert!(sheet.cell_valid(a));
    assert!(!sheet.cell_valid(b));
    sheet.restore(&saved);
    assert_eq!(sheet.cell_validity(), validity);
}

/// Restores independent nested values before any propagation, repeatedly.
#[test]
fn checkpoint_copies_nested_pending_values() {
    let mut sheet = Sheet::new();
    let value = sheet.add_cell(vec![vec![1_i32]]);
    let saved = sheet.checkpoint();
    sheet.write(value, vec![vec![2_i32]]).unwrap();
    sheet.restore(&saved);
    assert_eq!(sheet.read::<Vec<Vec<i32>>>(value).unwrap(), &vec![vec![1]]);
    sheet.write(value, vec![vec![3_i32]]).unwrap();
    sheet.restore(&saved.clone());
    assert_eq!(sheet.read::<Vec<Vec<i32>>>(value).unwrap(), &vec![vec![1]]);
}

/// Builds a settled reversible equality with an unrelated editable input.
fn equality() -> (Sheet, [CellId; 3], RelationshipId) {
    let mut sheet = Sheet::new();
    let a = sheet.add_cell(1_i32);
    let b = sheet.add_cell(2_i32);
    let unrelated = sheet.add_source(0_i32);
    let relationship = sheet
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    sheet.write(a, 7_i32).unwrap();
    sheet.propagate().unwrap();
    (sheet, [a, b, unrelated], relationship)
}

/// Restores edit priority even when an intervening write changes no effective value.
#[test]
fn checkpoint_restores_priority_only_edit() {
    let (mut sheet, [a, b, unrelated], relationship) = equality();
    let (mut control, [ca, cb, cu], cr) = equality();
    let saved = sheet.checkpoint();
    sheet.write(b, 7_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(sheet.selected_method(relationship), Some(1));
    sheet.restore(&saved);
    assert_eq!(sheet.selected_method(relationship), Some(0));
    sheet.write(unrelated, 1_i32).unwrap();
    control.write(cu, 1_i32).unwrap();
    sheet.propagate().unwrap();
    control.propagate().unwrap();
    assert_eq!(
        sheet.read::<i32>(a).unwrap(),
        control.read::<i32>(ca).unwrap()
    );
    assert_eq!(
        sheet.read::<i32>(b).unwrap(),
        control.read::<i32>(cb).unwrap()
    );
    assert_eq!(
        sheet.selected_method(relationship),
        control.selected_method(cr)
    );
}

/// Builds conditional forcing followed by a reversible spring-back branch.
fn spring_back() -> (Sheet, [CellId; 4], [RelationshipId; 2]) {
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
    (sheet, [mode, input, a, b], [force, reversible])
}

/// Restores selected conditionals, aspirations, and remembered edit strength.
#[test]
fn checkpoint_restores_remembered_strength_and_selected_conditionals() {
    let (mut sheet, [mode, _, a, b], [force, reversible]) = spring_back();
    let saved = sheet.checkpoint();
    sheet.write(a, 99_i32).unwrap();
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.restore(&saved);
    assert!(sheet.is_forced(a));
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 30);
    assert_eq!(*sheet.source::<i32>(a).unwrap(), 11);
    assert_eq!(sheet.selected_method(force), Some(0));
    assert_eq!(sheet.selected_method(reversible), None);
    sheet.write(mode, 2_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(a).unwrap(), 11);
    assert_eq!(*sheet.read::<i32>(b).unwrap(), 11);
    assert_eq!(sheet.selected_method(reversible), Some(0));
}

/// Restores a conformed override without losing its spring-back aspiration.
#[test]
fn checkpoint_restores_conformed_source_and_spring_back() {
    let mut sheet = Sheet::new();
    let limit = sheet.add_source(10_i32);
    let input = sheet.add_source(100_i32);
    sheet
        .add_filter(
            input,
            Filter::from_fn_1(limit, |v: &i32, max: &i32| Ok((*v).min(*max))),
        )
        .unwrap();
    sheet.propagate().unwrap();
    let saved = sheet.checkpoint();
    sheet.write(limit, 200_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(input).unwrap(), 100);
    sheet.restore(&saved.clone());
    assert_eq!(*sheet.read::<i32>(limit).unwrap(), 10);
    assert_eq!(*sheet.read::<i32>(input).unwrap(), 10);
    assert_eq!(*sheet.source::<i32>(input).unwrap(), 100);
    sheet.write(limit, 200_i32).unwrap();
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(input).unwrap(), 100);
}

/// Restores conformed overrides, raw pending inputs, changed cells, and diagnostics.
#[test]
fn checkpoint_restores_filters_requirements_and_pending_observations() {
    let mut sheet = Sheet::new();
    let input = sheet.add_source(100_i32);
    let output = sheet.add_cell(0_i32);
    sheet
        .add_filter(input, Filter::from_fn_0(|v: &i32| Ok((*v).min(10))))
        .unwrap();
    sheet
        .add_filter(output, Filter::from_fn_0(|v: &i32| Ok((*v).min(5))))
        .unwrap();
    let requirement = sheet
        .add_requirement(output, Requirement::from_fn_1(output, |v: &i32| Ok(*v < 5)))
        .unwrap();
    sheet
        .add_relationship(vec![Method::from_fn_1_1(input, output, |v: &i32| Ok(*v))])
        .unwrap();
    sheet.propagate().unwrap();
    sheet.write(input, 3_i32).unwrap();
    let changed = sheet.changed().collect::<Vec<_>>();
    let saved = sheet.checkpoint();
    sheet.propagate().unwrap();
    sheet.clear_changed();
    assert!(sheet.filter_violation(output).is_none());
    assert!(sheet.cell_requirements_valid(output));
    sheet.restore(&saved);
    assert_eq!(*sheet.read::<i32>(input).unwrap(), 3);
    assert_eq!(*sheet.read::<i32>(output).unwrap(), 10);
    assert_eq!(sheet.changed().collect::<Vec<_>>(), changed);
    assert!(matches!(
        sheet.filter_violation(output),
        Some(FilterViolation::NotConformed)
    ));
    assert_eq!(
        sheet.violated_requirements(output).collect::<Vec<_>>(),
        [requirement]
    );
    sheet.propagate().unwrap();
    assert_eq!(*sheet.read::<i32>(output).unwrap(), 3);
    assert!(sheet.cell_requirements_valid(output));
    sheet.restore(&saved);
    sheet.clear_changed();
    assert_eq!(sheet.changed().count(), 0);
}

/// Retains typed filter errors and their context without formatting replacements.
#[test]
fn checkpoint_preserves_filter_error_identity() {
    let mut sheet = Sheet::new();
    let input = sheet.add_source(-1_i32);
    sheet
        .add_filter(
            input,
            Filter::from_fn_0(|v: &i32| {
                if *v < 0 {
                    Err(anyhow::Error::new(std::io::Error::other("negative")).context("filter"))
                } else {
                    Ok(*v)
                }
            }),
        )
        .unwrap();
    sheet.propagate().unwrap();
    let saved = sheet.checkpoint().clone();
    sheet.write(input, 1_i32).unwrap();
    sheet.propagate().unwrap();
    sheet.restore(&saved);
    let Some(FilterViolation::Failed(error)) = sheet.filter_violation(input) else {
        panic!("saved filter failure is restored");
    };
    assert_eq!(error.to_string(), "filter");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().to_string(),
        "negative"
    );
}

/// Executes no method, filter, conditional expression, or requirement during restore.
#[test]
fn restore_executes_no_callbacks() {
    let calls = Rc::new(Cell::new(0_usize));
    let mut sheet = Sheet::new();
    let input = sheet.add_source(1_i32);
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
    sheet
        .add_requirement(
            output,
            Requirement::from_fn_1(output, move |_: &i32| {
                count.set(count.get() + 1);
                Ok(true)
            }),
        )
        .unwrap();
    let count = calls.clone();
    sheet
        .add_conditional(
            MatchExpr::from_fn_1(input, move |v: &i32| {
                count.set(count.get() + 1);
                Ok(*v)
            }),
            vec![(vec![1_i32], vec![relationship])],
            vec![],
        )
        .unwrap();
    sheet.propagate().unwrap();
    let before = calls.get();
    let saved = sheet.checkpoint();
    let copy = saved.clone();
    sheet.write(input, 2_i32).unwrap();
    sheet.restore(&copy);
    sheet.restore(&saved);
    assert!(before > 0);
    assert_eq!(calls.get(), before);
}

/// Restores and reuses an empty sheet checkpoint.
#[test]
fn empty_checkpoint_is_reusable() {
    let mut sheet = Sheet::new();
    let saved = sheet.checkpoint();
    sheet.propagate().unwrap();
    sheet.restore(&saved.clone());
    assert_eq!(sheet.cells().count(), 0);
    assert_eq!(sheet.changed().count(), 0);
    sheet.propagate().unwrap();
    sheet.restore(&saved);
    assert_eq!(sheet.source_cells(&[]).count(), 0);
}
