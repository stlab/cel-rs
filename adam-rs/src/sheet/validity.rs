//! Traces failed requirements through current value and requirement dependencies.
//!
//! The queries use the last successful selected plan and recorded predicate results;
//! they never invoke user callbacks. Passing predicates still make their attached
//! cells depend on the validity of every declared input.
//!
//! ```
//! use adam_rs::{Requirement, Sheet};
//! let mut sheet = Sheet::new();
//! let input = sheet.add_cell(-1_i32);
//! let output = sheet.add_cell(0_i32);
//! sheet.add_requirement(output, Requirement::from_fn_1(input, |_: &i32| Ok(true)))?;
//! let failed = sheet.add_requirement(
//!     input, Requirement::from_fn_1(input, |v: &i32| Ok(*v >= 0)),
//! )?;
//! sheet.propagate()?;
//! assert!(sheet.cell_requirements_valid(output));
//! assert!(!sheet.cell_valid(output));
//! assert_eq!(sheet.cell_validity()[&output].violations, [failed]);
//! # Ok::<(), adam_rs::Error>(())
//! ```

use std::collections::{HashMap, HashSet};

use crate::{CellId, RequirementId, planner::Plan, planner::PlanStep};

use super::Sheet;

/// A cell's transitive requirement status and distinct failed requirement witnesses.
///
/// Query results list witnesses in requirement registration order. Before successful
/// propagation, cells are invalid with no evaluated witnesses.
///
/// # Examples
///
/// ```
/// use adam_rs::{CellValidity, Sheet};
/// let mut sheet = Sheet::new();
/// let cell = sheet.add_cell(1_i32);
/// assert_eq!(
///     sheet.cell_validity()[&cell],
///     CellValidity { valid: false, violations: vec![] },
/// );
/// sheet.propagate()?;
/// assert!(sheet.cell_validity()[&cell].valid);
/// # Ok::<(), adam_rs::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellValidity {
    /// Whether propagation has succeeded and no reachable requirement failed.
    pub valid: bool,
    /// Distinct reachable failures in requirement registration order.
    pub violations: Vec<RequirementId>,
}

impl Sheet {
    /// Returns transitive requirement validity for every live cell.
    ///
    /// Dependencies include selected producer inputs, intermediate outputs,
    /// selectors governing selected outputs or absent producers, conforming filter
    /// arguments, and every attached requirement's inputs, even when it passed.
    /// Unselected method inputs, inactive branch values, and diagnostic-only filter
    /// arguments do not contribute unless another dependency explicitly reads them.
    /// The query does not invoke callbacks or propagate pending writes.
    ///
    /// Before successful propagation, every entry is invalid with no evaluated
    /// violations. Otherwise witnesses use the last successful predicate results
    /// and selected plan, together with the current declarations.
    ///
    /// - Complexity: Expected O(G + E + F(V + E)) time for declaration size G,
    ///   V live cells, E dependency edges (including repeats), and F failed
    ///   requirements. Adjacency is built once; each failure uses a visited DFS.
    ///   Auxiliary space is O(V + E + F), plus O(V + W) result space for W witnesses.
    ///
    /// # Examples
    ///
    /// See [`CellValidity`] and [`Sheet::cell_valid`].
    pub fn cell_validity(&self) -> HashMap<CellId, CellValidity> {
        let mut validity: HashMap<_, _> = self
            .cells
            .keys()
            .map(|cell| {
                (
                    cell,
                    CellValidity {
                        valid: self.last_plan.is_some(),
                        violations: Vec::new(),
                    },
                )
            })
            .collect();
        let Some(prepared) = &self.last_plan else {
            return validity;
        };
        if self.last_requirement_violations.is_empty() {
            return validity;
        }
        let dependents = self.validity_dependents(&prepared.plan);
        let failed: HashSet<_> = self
            .last_requirement_violations
            .values()
            .flatten()
            .copied()
            .collect();
        let mut visited = HashSet::new();
        let mut pending = Vec::new();
        // Registration order fixes witness order independently of traversal order.
        for (id, requirement) in &self.requirements {
            if failed.contains(&id) {
                invalidate_dependents(
                    &dependents,
                    requirement.cell,
                    id,
                    &mut validity,
                    &mut visited,
                    &mut pending,
                );
            }
        }
        validity
    }

    /// Returns whether `id` has valid transitive requirements.
    ///
    /// Returns `false` before successful propagation. Uses the same callback-free
    /// analysis as [`Sheet::cell_validity`].
    ///
    /// - Precondition: `id` belongs to this sheet.
    /// - Complexity: The same time and space bounds as [`Sheet::cell_validity`].
    ///   For multiple cells, query the map once instead.
    ///
    /// # Examples
    ///
    /// ```
    /// use adam_rs::{Requirement, Sheet};
    /// let mut sheet = Sheet::new();
    /// let input = sheet.add_cell(-1_i32);
    /// let output = sheet.add_cell(0_i32);
    /// sheet.add_requirement(output,
    ///     Requirement::from_fn_1(input, |_: &i32| Ok(true)))?;
    /// sheet.add_requirement(input,
    ///     Requirement::from_fn_1(input, |v: &i32| Ok(*v >= 0)))?;
    /// sheet.propagate()?;
    /// assert!(sheet.cell_requirements_valid(output));
    /// assert!(!sheet.cell_valid(output));
    /// # Ok::<(), adam_rs::Error>(())
    /// ```
    pub fn cell_valid(&self, id: CellId) -> bool {
        debug_assert!(self.cells.contains_key(id));
        self.cell_validity()[&id].valid
    }

    /// Returns reverse validity dependencies for `plan` and current declarations.
    ///
    /// - Complexity: Expected O(G + E) time and O(V + E) space for declaration
    ///   size G, V cells, and E emitted dependency edges, including repeats.
    fn validity_dependents(&self, plan: &Plan) -> HashMap<CellId, Vec<CellId>> {
        let mut dependents: HashMap<CellId, Vec<CellId>> = HashMap::new();
        let mut claimed = HashSet::new();
        let mut selected = HashMap::new();
        for step in &plan.execution_order {
            if let PlanStep::Method(relationship, index) = *step {
                let method = &self.relationships[relationship].methods[index];
                selected.insert(relationship, index);
                claimed.extend(method.outputs.iter().copied());
                for &input in &method.inputs {
                    dependents
                        .entry(input)
                        .or_default()
                        .extend(method.outputs.iter().copied());
                }
            }
        }
        // Only unclaimed cells have filters that conform, rather than diagnose.
        for (id, cell) in &self.cells {
            if !claimed.contains(&id)
                && let Some(filter) = &cell.filter
            {
                for &input in &filter.args {
                    dependents.entry(input).or_default().push(id);
                }
            }
        }
        // Active producers use their selected direction; absent producers have no selection.
        for conditional in self.conditionals.values() {
            for relationship in conditional
                .branches
                .iter()
                .flat_map(|branch| &branch.relationships)
                .chain(&conditional.default)
            {
                let methods = &self.relationships[*relationship].methods;
                let candidates = selected
                    .get(relationship)
                    .map_or(methods.as_slice(), |&index| {
                        std::slice::from_ref(&methods[index])
                    });
                for method in candidates {
                    for &selector in conditional.match_cells() {
                        dependents
                            .entry(selector)
                            .or_default()
                            .extend(method.outputs.iter().copied());
                    }
                }
            }
        }
        for requirement in self.requirements.values() {
            for &input in &requirement.inputs {
                dependents.entry(input).or_default().push(requirement.cell);
            }
        }
        dependents
    }
}

/// Adds `failed` once to each cell transitively depending on `root`, including itself.
///
/// - Precondition: `validity` contains every node of `dependents` and `root`;
///   no entry already contains `failed`, and `pending` is empty.
/// - Complexity: Expected amortized O(V + E) time and O(V) auxiliary space for graph
///   cells V and dependency edges E. Reuses traversal storage.
fn invalidate_dependents(
    dependents: &HashMap<CellId, Vec<CellId>>,
    root: CellId,
    failed: RequirementId,
    validity: &mut HashMap<CellId, CellValidity>,
    visited: &mut HashSet<CellId>,
    pending: &mut Vec<CellId>,
) {
    debug_assert!(pending.is_empty());
    visited.clear();
    visited.insert(root);
    pending.push(root);
    while let Some(cell) = pending.pop() {
        let status = validity.get_mut(&cell).expect("dependency cell is live");
        status.valid = false;
        status.violations.push(failed);
        for &dependent in dependents.get(&cell).into_iter().flatten() {
            if visited.insert(dependent) {
                pending.push(dependent);
            }
        }
    }
}
