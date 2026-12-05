//! Static dependency-graph checks backing `Sheet`'s guard-independence invariant.
//!
//! The static dependency graph has one node per cell and three kinds of edge:
//! every method's `input -> output` edges (a self-referencing input adds none), each
//! filter's `argument -> filtered` *guard* edges, and each conditional's
//! `match cell -> output` *guard* edges for every method output of its branch and
//! default relationships. The invariant is that no guard edge `g -> t` lies on a cycle,
//! including the single-node case `g == t`. Cycles made only of method edges are
//! ordinary multi-way relationships and are allowed.
//!
//! `Sheet::validate` adapts its structure to the value-free
//! [`DependencyGraph`] and converts guard depths to conditional batches.

use std::collections::HashSet;

use crate::cell::CellId;
use crate::conditional::ConditionalId;
use crate::dependency::{DependencyGraph, DependencyHop, DependencyPath};
use crate::error::ErrorSite;
use crate::relationship::RelationshipId;

use super::Sheet;

/// Conditionals whose effective inputs settle at the same dependency depth.
#[derive(Debug, Default)]
pub(super) struct GuardBatch {
    /// Conditionals in registration order.
    pub(super) conditionals: Vec<ConditionalId>,
    /// Distinct match inputs in their first declared order.
    pub(super) inputs: Vec<CellId>,
}

/// Validated conditional batches in increasing dependency order.
///
/// Each conditional occurs once, after every batch that can produce its inputs.
/// The schedule remains valid until the sheet's dependency structure changes.
#[derive(Debug, Default)]
pub(super) struct GuardSchedule {
    /// Nonempty batches sharing no unresolved upstream guard dependencies.
    pub(super) batches: Vec<GuardBatch>,
}

impl DependencyPath<CellId, RelationshipId> {
    /// Returns the path as `Error::DependencyCycle` sites.
    ///
    /// Each cell appears as `Cell`, each method hop appears as `Relationship`, and each
    /// guard hop appears as no extra site, leaving two consecutive `Cell` entries.
    ///
    /// - Precondition: The path contains at least one cell and one fewer hop.
    /// - Complexity: O(n) in the path length.
    pub(super) fn into_sites(self) -> Vec<ErrorSite> {
        debug_assert!(!self.cells.is_empty() && self.cells.len() == self.hops.len() + 1);
        let mut sites = Vec::with_capacity(self.cells.len() + self.hops.len());
        sites.push(ErrorSite::Cell(self.cells[0]));
        for (hop, &cell) in self.hops.iter().zip(&self.cells[1..]) {
            if let DependencyHop::Method(relationship) = *hop {
                sites.push(ErrorSite::Relationship(relationship));
            }
            sites.push(ErrorSite::Cell(cell));
        }
        sites
    }
}

impl Sheet {
    /// Validates guard independence and returns dependency-ordered conditional batches.
    ///
    /// - Complexity: Expected O(V + P + S) time and space for V cells, P candidate
    ///   method/guard endpoint pairs before overlap exclusion, and S declared
    ///   relationship, method, and conditional structure, including endpoint,
    ///   match-input, and branch/default output occurrences.
    ///
    /// # Errors
    ///
    /// Returns a shortest governed-cell-to-guard path when a guard closes a cycle.
    /// Filters precede conditionals in deterministic registration order; the first
    /// violated guard supplies the path.
    pub(super) fn analyze_guard_dependencies(
        &self,
    ) -> Result<GuardSchedule, DependencyPath<CellId, RelationshipId>> {
        let order = self.static_dependency_graph().analyze()?;
        if self.conditionals.is_empty() {
            return Ok(GuardSchedule::default());
        }

        // Constant producers have no input cells from which to draw a guard edge.
        // Activate them before any batch can consume their outputs.
        let constant_frontier = usize::from(self.conditionals.values().any(|conditional| {
            conditional.match_cells().is_empty()
                && self.governed_outputs(conditional).next().is_some()
        }));
        let mut batches: Vec<(GuardBatch, HashSet<CellId>)> = Vec::new();
        for (id, conditional) in &self.conditionals {
            let depth = conditional
                .match_cells()
                .iter()
                .map(|&cell| order.guard_depth(cell))
                .max()
                .map_or(0, |depth| depth + constant_frontier);
            batches.resize_with(batches.len().max(depth + 1), Default::default);
            let (batch, inputs) = &mut batches[depth];
            batch.conditionals.push(id);
            for &input in conditional.match_cells() {
                if inputs.insert(input) {
                    batch.inputs.push(input);
                }
            }
        }
        Ok(GuardSchedule {
            batches: batches
                .into_iter()
                .map(|(batch, _)| batch)
                .filter(|batch| !batch.conditionals.is_empty())
                .collect(),
        })
    }

    /// Returns the static dependency graph and guard-edge list for this sheet.
    ///
    /// - Complexity: Expected O(V + P + S) time and space for V cells, P candidate
    ///   method/guard endpoint pairs before overlap exclusion, and S declared
    ///   relationship, method, and conditional structure, including endpoint,
    ///   match-input, and branch/default output occurrences.
    fn static_dependency_graph(&self) -> DependencyGraph<CellId, RelationshipId> {
        let mut graph = DependencyGraph::new(self.cells.keys());

        for (relationship, data) in &self.relationships {
            for method in &data.methods {
                graph.add_method(relationship, &method.inputs, &method.outputs);
            }
        }

        for (cell, data) in &self.cells {
            if let Some(filter) = &data.filter {
                for &arg in &filter.args {
                    graph.add_guard(arg, cell);
                }
            }
        }

        for conditional in self.conditionals.values() {
            let governed: Vec<CellId> = self.governed_outputs(conditional).collect();
            for &match_cell in conditional.match_cells() {
                for &output in &governed {
                    graph.add_guard(match_cell, output);
                }
            }
        }

        graph
    }

    /// Returns every method output of `conditional`'s branch and default relationships,
    /// possibly with repeats.
    ///
    /// - Complexity: O(R * M * K) over the governed relationships' methods and outputs.
    fn governed_outputs<'a>(
        &'a self,
        conditional: &'a crate::conditional::ConditionalData,
    ) -> impl Iterator<Item = CellId> + 'a {
        conditional
            .branches
            .iter()
            .flat_map(|branch| branch.relationships.iter())
            .chain(conditional.default.iter())
            .flat_map(move |&rel| self.relationships[rel].methods.iter())
            .flat_map(|method| method.outputs.iter().copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Filter, MatchExpr, Method};

    /// Registers an integer copy selected when its guard equals one.
    fn conditional_copy(
        sheet: &mut Sheet,
        guard: CellId,
        input: CellId,
        output: CellId,
    ) -> crate::ConditionalId {
        let relationship = sheet
            .add_relationship(vec![Method::from_fn_1_1(input, output, |v: &i32| Ok(*v))])
            .unwrap();
        sheet
            .add_conditional(
                MatchExpr::cell(guard),
                vec![(vec![1_i32], vec![relationship])],
                vec![],
            )
            .unwrap()
    }

    /// Orders dependent guards after their producers regardless of registration order.
    #[test]
    fn guard_batches_follow_dependencies_not_registration() {
        let mut sheet = Sheet::new();
        let mode = sheet.add_cell(0_i32);
        let driven = sheet.add_cell(0_i32);
        let output = sheet.add_cell(0_i32);
        let independent = sheet.add_cell(0_i32);
        let independent_output = sheet.add_cell(0_i32);
        let downstream = conditional_copy(&mut sheet, driven, driven, output);
        let sibling = conditional_copy(&mut sheet, independent, independent, independent_output);
        let upstream = conditional_copy(&mut sheet, mode, mode, driven);

        let schedule = sheet.analyze_guard_dependencies().unwrap();

        assert_eq!(schedule.batches.len(), 2);
        assert_eq!(schedule.batches[0].conditionals, [sibling, upstream]);
        assert_eq!(schedule.batches[0].inputs, [independent, mode]);
        assert_eq!(schedule.batches[1].conditionals, [downstream]);
        assert_eq!(schedule.batches[1].inputs, [driven]);
    }

    /// Waits for every computed input and deduplicates inputs shared by guards.
    #[test]
    fn computed_guard_waits_for_all_upstream_decisions() {
        let mut sheet = Sheet::new();
        let mode = sheet.add_cell(0_i32);
        let left = sheet.add_cell(0_i32);
        let right = sheet.add_cell(0_i32);
        let output = sheet.add_cell(0_i32);
        let relationship = sheet
            .add_relationship(vec![Method::from_fn_1_1(right, output, |v: &i32| Ok(*v))])
            .unwrap();
        let downstream = sheet
            .add_conditional(
                MatchExpr::from_fn_2([left, right], |a: &i32, b: &i32| Ok(a == b)),
                vec![(vec![true], vec![relationship])],
                vec![],
            )
            .unwrap();
        let observer = sheet
            .add_conditional::<bool>(
                MatchExpr::from_fn_2([right, left], |a: &i32, b: &i32| Ok(a == b)),
                vec![],
                vec![],
            )
            .unwrap();
        let middle = conditional_copy(&mut sheet, left, left, right);
        let upstream = conditional_copy(&mut sheet, mode, mode, left);

        let schedule = sheet.analyze_guard_dependencies().unwrap();

        assert_eq!(schedule.batches.len(), 3);
        assert_eq!(schedule.batches[0].conditionals, [upstream]);
        assert_eq!(schedule.batches[1].conditionals, [middle]);
        assert_eq!(schedule.batches[2].conditionals, [downstream, observer]);
        assert_eq!(schedule.batches[2].inputs, [left, right]);
    }

    /// Schedules constant and output-free conditionals even without guard edges.
    #[test]
    fn empty_output_conditionals_are_still_scheduled() {
        let mut sheet = Sheet::new();
        let value = sheet.add_cell(0_i32);
        let constant = sheet
            .add_conditional::<i32>(
                MatchExpr::new(
                    vec![],
                    vec![],
                    std::any::TypeId::of::<i32>(),
                    |a, b| a.downcast_ref::<i32>() == b.downcast_ref::<i32>(),
                    |_| Ok(Box::new(0_i32)),
                ),
                vec![],
                vec![],
            )
            .unwrap();
        let direct = sheet
            .add_conditional::<i32>(MatchExpr::cell(value), vec![], vec![])
            .unwrap();

        let schedule = sheet.analyze_guard_dependencies().unwrap();

        assert_eq!(schedule.batches.len(), 1);
        assert_eq!(schedule.batches[0].conditionals, [constant, direct]);
        assert_eq!(schedule.batches[0].inputs, [value]);
    }

    /// Includes filter arguments when ordering dependent conditional batches.
    #[test]
    fn filter_argument_dependencies_order_guard_batches() {
        let mut sheet = Sheet::new();
        let mode = sheet.add_cell(0_i32);
        let bound = sheet.add_cell(0_i32);
        let subject = sheet.add_cell(20_i32);
        let output = sheet.add_cell(0_i32);
        sheet
            .add_filter(
                subject,
                Filter::from_fn_1(bound, |v: &i32, hi: &i32| Ok((*v).min(*hi))),
            )
            .unwrap();
        let downstream = conditional_copy(&mut sheet, subject, subject, output);
        let upstream = conditional_copy(&mut sheet, mode, mode, bound);

        let schedule = sheet.analyze_guard_dependencies().unwrap();

        assert_eq!(schedule.batches.len(), 2);
        assert_eq!(schedule.batches[0].conditionals, [upstream]);
        assert_eq!(schedule.batches[0].inputs, [mode]);
        assert_eq!(schedule.batches[1].conditionals, [downstream]);
        assert_eq!(schedule.batches[1].inputs, [subject]);
    }

    #[test]
    /// Checks that an unguarded graph has no guard-dependency violation.
    fn guard_violation_is_none_for_a_sheet_without_guards() {
        let mut sheet = Sheet::new();
        let a = sheet.add_cell(0_i32);
        let b = sheet.add_cell(0_i32);
        sheet
            .add_relationship(vec![
                Method::from_fn_1_1(a, b, |x: &i32| Ok(*x)),
                Method::from_fn_1_1(b, a, |x: &i32| Ok(*x)),
            ])
            .unwrap();
        assert!(
            sheet
                .analyze_guard_dependencies()
                .unwrap()
                .batches
                .is_empty()
        );
    }

    #[test]
    /// Checks acceptance of a filter argument upstream of its governed cell.
    fn guard_violation_is_none_for_an_upstream_filter_argument() {
        let mut sheet = Sheet::new();
        let a = sheet.add_cell(0_i32);
        let b = sheet.add_cell(0_i32);
        sheet
            .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
            .unwrap();
        sheet
            .add_filter(
                b,
                Filter::from_fn_1(a, |v: &i32, lo: &i32| Ok((*v).max(*lo))),
            )
            .unwrap();
        assert!(
            sheet
                .analyze_guard_dependencies()
                .unwrap()
                .batches
                .is_empty()
        );
    }

    #[test]
    /// Checks that a dependency path renders method hops as relationship sites.
    fn into_sites_renders_method_hops_as_relationships() {
        let mut sheet = Sheet::new();
        let a = sheet.add_cell(0_i32);
        let b = sheet.add_cell(0_i32);
        let c = sheet.add_cell(0_i32);
        let r = sheet
            .add_relationship(vec![Method::from_fn_1_1(a, b, |x: &i32| Ok(*x))])
            .unwrap();
        let path = DependencyPath {
            cells: vec![a, b, c],
            hops: vec![DependencyHop::Method(r), DependencyHop::Guard],
        };
        assert_eq!(
            path.into_sites(),
            vec![
                ErrorSite::Cell(a),
                ErrorSite::Relationship(r),
                ErrorSite::Cell(b),
                ErrorSite::Cell(c),
            ]
        );
    }

    #[test]
    /// Checks acceptance of a branch that reads but cannot derive its match cell.
    fn guard_violation_is_none_for_a_conditional_whose_branch_only_reads_its_match_cell() {
        let mut sheet = Sheet::new();
        let mode = sheet.add_cell(0_i32);
        let out = sheet.add_cell(0_i32);
        let r = sheet
            .add_relationship(vec![Method::from_fn_1_1(mode, out, |x: &i32| Ok(*x))])
            .unwrap();
        sheet
            .add_conditional(MatchExpr::cell(mode), vec![(vec![0_i32], vec![r])], vec![])
            .unwrap();
        assert_eq!(sheet.analyze_guard_dependencies().unwrap().batches.len(), 1);
    }
}
