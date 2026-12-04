//! Value-free guard dependency analysis for runtime and symbolic cell graphs.
//!
//! Register all cell keys, add every authored method direction, then add guard
//! dependencies in diagnostic priority order. Method-only cycles are legal; a
//! guard must not depend on a cell it governs. No values or callbacks are needed.
//! Validate imported references before inserting trusted edges here. Validate
//! ordinary relationship structure with
//! [`check_relationship_edges`](crate::template::check_relationship_edges).
//!
//! # Examples
//! ```
//! use adam_rs::dependency::{DependencyGraph, DependencyHop};
//!
//! let mut graph = DependencyGraph::new(["input", "output"]);
//! graph.add_method("copy", &["input"], &["output"]);
//! assert_eq!(graph.analyze().unwrap().guard_depth("output"), 0);
//! graph.add_guard("output", "input");
//! let path = graph.analyze().unwrap_err();
//! assert_eq!(path.cells, ["input", "output"]);
//! assert_eq!(path.hops, [DependencyHop::Method("copy")]);
//! ```

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

/// The provenance of one dependency edge.
///
/// # Examples
/// See the [module example](self).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyHop<R> {
    /// A method edge belonging to the identified relationship.
    Method(R),
    /// A filter or conditional guard edge.
    Guard,
}

/// An ordered governed-cell-to-guard path that witnesses a guard cycle.
///
/// Paths returned by [`DependencyGraph::analyze`] contain one more cell than
/// hop; each hop connects the cells on either side. A self-guard has one cell
/// and no hops. The offending guard's closing edge is not included.
///
/// # Examples
/// See the [module example](self).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyPath<C, R> {
    /// Cells in traversal order, from the governed cell to its guard.
    pub cells: Vec<C>,
    /// Edge provenance in traversal order.
    pub hops: Vec<DependencyHop<R>>,
}

/// A shared forest of nonempty boundary paths returned by [`DependencyGraph::project`].
///
/// Every edge indexes its terminal step; following predecessors reaches a root.
/// Predecessors always have smaller indices, so traversal and destruction need
/// no recursive calls. Paths distinguish ordinary-only and guard-bearing reachability.
///
/// # Examples
/// See [`DependencyGraph::project`].
#[derive(Debug)]
pub struct DependencyProjection<C, R> {
    /// Boundary reachability in supplied boundary order, ordinary before guarded.
    pub edges: Vec<ProjectedDependency<C>>,
    /// Shared path prefixes owned by this projection.
    pub steps: Vec<DependencyStep<C, R>>,
}

/// One nonempty boundary dependency and its representative path.
///
/// # Examples
/// See [`DependencyGraph::project`].
#[derive(Debug)]
pub struct ProjectedDependency<C> {
    /// The starting boundary cell.
    pub from: C,
    /// The ending boundary cell.
    pub to: C,
    /// Whether this representative path contains a guard.
    pub guarded: bool,
    /// The terminal index in the owning projection's steps.
    pub path: usize,
}

/// One cell and its optional incoming edge in a projection's shared path forest.
///
/// # Examples
/// See [`DependencyGraph::project`].
#[derive(Debug)]
pub struct DependencyStep<C, R> {
    /// The cell reached by this step.
    pub cell: C,
    /// The preceding step index and incoming hop, or `None` at a path root.
    pub previous: Option<(usize, DependencyHop<R>)>,
}

/// An owned snapshot of each cell's longest dependency path measured in guard edges.
///
/// Method-only strongly connected components share a depth. Cells unreachable
/// from guard edges have depth zero. Constant methods add no dependency edges.
///
/// # Examples
/// See [`DependencyOrder::guard_depth`].
#[derive(Debug)]
pub struct DependencyOrder<C> {
    components: HashMap<C, usize>,
    depths: Vec<usize>,
}

impl<C: Copy + Eq + Hash> DependencyOrder<C> {
    /// Returns the cell's longest incoming dependency path measured in guard edges.
    ///
    /// - Precondition: `cell` belongs to the graph that produced this order.
    /// - Complexity: Expected O(1) time, excluding key hashing and equality costs.
    ///
    /// # Examples
    /// ```
    /// use adam_rs::dependency::DependencyGraph;
    /// let mut graph = DependencyGraph::<_, ()>::new([0, 1, 2]);
    /// graph.add_guard(0, 1);
    /// graph.add_guard(1, 2);
    /// let order = graph.analyze().unwrap();
    /// assert_eq!(order.guard_depth(0), 0);
    /// assert_eq!(order.guard_depth(2), 2);
    /// ```
    pub fn guard_depth(&self, cell: C) -> usize {
        debug_assert!(self.components.contains_key(&cell));
        self.depths[self.components[&cell]]
    }
}

/// One static dependency edge.
#[derive(Debug, Clone, Copy)]
struct DependencyEdge<C, R> {
    to: C,
    hop: DependencyHop<R>,
}

/// An owning graph of cell identities, method dependencies, and ordered guards.
///
/// Every edge connects registered cells. Relationship keys provide provenance,
/// not runtime relationships; callers validate relationship structure separately.
/// An input that also occurs in a method's outputs contributes no outgoing edges.
/// Repeated edges are retained, and guard insertion order sets diagnostic priority.
///
/// # Examples
/// See the [module example](self).
pub struct DependencyGraph<C, R> {
    nodes: Vec<C>,
    adjacency: HashMap<C, Vec<DependencyEdge<C, R>>>,
    guard_edges: Vec<(C, C)>,
}

/// One suspended depth-first-search frame for iterative Tarjan SCC.
struct TarjanFrame<C> {
    node: C,
    next_successor: usize,
    entered: bool,
}

impl<C: Copy + Eq + Hash, R: Copy + Eq + Hash> DependencyGraph<C, R> {
    /// Creates a graph owning the supplied cell identities without dependencies.
    ///
    /// Repeated keys identify the same cell; first occurrence determines node order.
    ///
    /// - Complexity: Expected O(n) time and O(V) space for n supplied keys and V
    ///   distinct cells, excluding key hashing and equality costs.
    ///
    /// # Examples
    /// ```
    /// use adam_rs::dependency::DependencyGraph;
    /// let graph = DependencyGraph::<_, ()>::new([0, 1]);
    /// assert_eq!(graph.analyze().unwrap().guard_depth(1), 0);
    /// ```
    pub fn new(cells: impl IntoIterator<Item = C>) -> Self {
        let mut nodes = Vec::new();
        let mut adjacency = HashMap::new();
        for cell in cells {
            if let std::collections::hash_map::Entry::Vacant(entry) = adjacency.entry(cell) {
                entry.insert(Vec::new());
                nodes.push(cell);
            }
        }
        Self {
            nodes,
            adjacency,
            guard_edges: Vec::new(),
        }
    }

    /// Adds one authored method direction with relationship provenance.
    ///
    /// Each input outside the output set contributes an edge to every output.
    /// Empty inputs contribute no edges, as required for constant producers.
    /// This operation records dependencies without validating relationship groups;
    /// [`check_relationship_edges`](crate::template::check_relationship_edges)
    /// remains the ordinary relationship validator.
    ///
    /// - Precondition: Every input and output belongs to this graph.
    /// - Complexity: Expected amortized O(I + O + E) time and O(O) temporary space
    ///   for I inputs, O outputs, and E added edges, excluding key operation costs.
    ///   Stores E additional edges.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn add_method(&mut self, relationship: R, inputs: &[C], outputs: &[C]) {
        debug_assert!(
            inputs
                .iter()
                .chain(outputs)
                .all(|cell| self.adjacency.contains_key(cell))
        );
        let output_set: HashSet<C> = outputs.iter().copied().collect();
        for &input in inputs {
            if output_set.contains(&input) {
                continue;
            }
            for &output in outputs {
                self.adjacency
                    .get_mut(&input)
                    .expect("registered input")
                    .push(DependencyEdge {
                        to: output,
                        hop: DependencyHop::Method(relationship),
                    });
            }
        }
    }

    /// Adds a guard dependency from `input` to the cell it governs.
    ///
    /// - Precondition: Both keys belong to this graph.
    /// - Complexity: Expected amortized O(1) time, excluding key operation costs.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn add_guard(&mut self, input: C, governed: C) {
        self.add_dependency(input, governed, DependencyHop::Guard);
    }

    /// Adds an already resolved dependency, including an ordinary self-edge.
    ///
    /// Unlike [`Self::add_method`], this operation does not apply read/write
    /// overlap exclusion: callers have already resolved method semantics.
    ///
    /// - Precondition: Both keys belong to this graph.
    /// - Complexity: Expected amortized O(1), excluding key operation costs.
    ///
    /// # Examples
    /// See [`Self::project`].
    pub fn add_dependency(&mut self, input: C, governed: C, hop: DependencyHop<R>) {
        debug_assert!(self.adjacency.contains_key(&input));
        debug_assert!(self.adjacency.contains_key(&governed));
        self.adjacency
            .get_mut(&input)
            .expect("registered input")
            .push(DependencyEdge { to: governed, hop });
        if matches!(hop, DependencyHop::Guard) {
            self.guard_edges.push((input, governed));
        }
    }

    /// Projects both kinds of nonempty reachability onto the supplied boundary cells.
    ///
    /// Retains one deterministic representative per pair and kind, using outgoing
    /// edge order to break traversal ties. Ordinary self-reachability requires
    /// a nonempty cycle; an isolated boundary contributes no path.
    ///
    /// - Precondition: Every boundary belongs to this graph.
    /// - Complexity: Expected O(B(V + E) + B²) time and O(BV + B²) result and
    ///   auxiliary space for B supplied boundaries, V cells and E stored edges,
    ///   excluding key operation costs. Shared prefixes are not expanded.
    ///
    /// # Examples
    /// ```
    /// use adam_rs::dependency::{DependencyGraph, DependencyHop};
    /// let mut graph = DependencyGraph::new([0, 1, 2]);
    /// graph.add_dependency(0, 1, DependencyHop::Method("copy"));
    /// graph.add_guard(1, 2);
    /// let projection = graph.project(&[0, 2]);
    /// assert_eq!(projection.edges.len(), 1);
    /// assert!(projection.edges[0].guarded);
    /// assert_eq!(projection.steps[projection.edges[0].path].cell, 2);
    /// ```
    pub fn project(&self, boundaries: &[C]) -> DependencyProjection<C, R> {
        debug_assert!(
            boundaries
                .iter()
                .all(|cell| self.adjacency.contains_key(cell))
        );
        let mut projection = DependencyProjection {
            edges: Vec::new(),
            steps: Vec::new(),
        };
        for &start in boundaries {
            let root = projection.steps.len();
            projection.steps.push(DependencyStep {
                cell: start,
                previous: None,
            });
            let mut reached = HashMap::from([((start, false), root)]);
            let mut queue = VecDeque::from([(root, false)]);
            let mut ordinary_cycle = None;
            while let Some((previous, guarded)) = queue.pop_front() {
                let cell = projection.steps[previous].cell;
                for edge in self.successors(cell) {
                    let guarded = guarded || matches!(edge.hop, DependencyHop::Guard);
                    let state = (edge.to, guarded);
                    let cycle = state == (start, false) && ordinary_cycle.is_none();
                    if reached.contains_key(&state) && !cycle {
                        continue;
                    }
                    let next = projection.steps.len();
                    projection.steps.push(DependencyStep {
                        cell: edge.to,
                        previous: Some((previous, edge.hop)),
                    });
                    if cycle {
                        ordinary_cycle = Some(next);
                    } else {
                        reached.insert(state, next);
                        queue.push_back((next, guarded));
                    }
                }
            }
            for &to in boundaries {
                for guarded in [false, true] {
                    let path = if to == start && !guarded {
                        ordinary_cycle
                    } else {
                        reached.get(&(to, guarded)).copied()
                    };
                    if let Some(path) = path {
                        projection.edges.push(ProjectedDependency {
                            from: start,
                            to,
                            guarded,
                            path,
                        });
                    }
                }
            }
        }
        projection
    }

    /// Validates guard independence and returns each cell's guard depth.
    ///
    /// Ordinary method-only cycles are legal. Equal-length diagnostic paths
    /// follow outgoing edge insertion order.
    ///
    /// - Complexity: Expected O(V + E) time and auxiliary space for V cells and E
    ///   stored edges, excluding key hashing and equality costs.
    ///
    /// # Errors
    ///
    /// Returns a shortest governed-cell-to-guard path for the first inserted
    /// guard that closes a cycle, including self-guards.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn analyze(&self) -> Result<DependencyOrder<C>, DependencyPath<C, R>> {
        let components = self.strongly_connected_components();
        for &(guard, target) in &self.guard_edges {
            if guard == target {
                return Err(DependencyPath {
                    cells: vec![target],
                    hops: Vec::new(),
                });
            }
            if components.get(&guard) == components.get(&target) {
                return Err(self
                    .shortest_path_within_component(target, guard, &components)
                    .expect("nodes in one component have a connecting path"));
            }
        }
        let depths = self.component_guard_depths(&components);
        Ok(DependencyOrder { components, depths })
    }

    /// Returns the outgoing dependency edges for a registered cell.
    ///
    /// - Complexity: Expected O(1) time, excluding key operation costs.
    fn successors(&self, cell: C) -> &[DependencyEdge<C, R>] {
        debug_assert!(self.adjacency.contains_key(&cell));
        &self.adjacency[&cell]
    }

    /// Returns each component's longest incoming path measured in guard edges.
    ///
    /// Uses Kahn's topological traversal of the component DAG.
    ///
    /// - Precondition: `components` describes every node's strongly connected component.
    /// - Precondition: No guard edge remains inside one component.
    /// - Complexity: Expected O(V + E) time and O(V + E) auxiliary space,
    ///   excluding key operation costs.
    fn component_guard_depths(&self, components: &HashMap<C, usize>) -> Vec<usize> {
        debug_assert!(self.nodes.iter().all(|node| components.contains_key(node)));
        let count = components
            .values()
            .max()
            .map_or(0, |component| component + 1);
        let mut successors = vec![Vec::new(); count];
        let mut indegrees = vec![0; count];
        for &node in &self.nodes {
            let from = components[&node];
            for edge in self.successors(node) {
                let to = components[&edge.to];
                if from == to {
                    debug_assert!(!matches!(edge.hop, DependencyHop::Guard));
                    continue;
                }
                successors[from].push((to, usize::from(matches!(edge.hop, DependencyHop::Guard))));
                indegrees[to] += 1;
            }
        }
        let mut ready: VecDeque<_> = (0..count)
            .filter(|&component| indegrees[component] == 0)
            .collect();
        let mut depths = vec![0; count];
        let mut visited = 0;
        while let Some(component) = ready.pop_front() {
            visited += 1;
            for &(successor, guard_edges) in &successors[component] {
                depths[successor] = depths[successor].max(depths[component] + guard_edges);
                indegrees[successor] -= 1;
                if indegrees[successor] == 0 {
                    ready.push_back(successor);
                }
            }
        }
        debug_assert_eq!(visited, count);
        depths
    }

    /// Returns the strongly connected component id for each graph node.
    ///
    /// Uses iterative Tarjan's algorithm so large graphs do not consume call stack.
    ///
    /// - Complexity: Expected O(V + E) time and O(V) auxiliary space,
    ///   excluding key operation costs.
    fn strongly_connected_components(&self) -> HashMap<C, usize> {
        let mut next_index = 0usize;
        let mut next_component = 0usize;
        let mut indices: HashMap<C, usize> = HashMap::new();
        let mut lowlinks: HashMap<C, usize> = HashMap::new();
        let mut stack = Vec::new();
        let mut on_stack = HashSet::new();
        let mut components = HashMap::new();

        for &start in &self.nodes {
            if indices.contains_key(&start) {
                continue;
            }
            let mut frames = vec![TarjanFrame {
                node: start,
                next_successor: 0,
                entered: false,
            }];
            while !frames.is_empty() {
                let frame_index = frames.len() - 1;
                if !frames[frame_index].entered {
                    let node = frames[frame_index].node;
                    indices.insert(node, next_index);
                    lowlinks.insert(node, next_index);
                    next_index += 1;
                    stack.push(node);
                    on_stack.insert(node);
                    frames[frame_index].entered = true;
                }
                let node = frames[frame_index].node;
                let successors = self.successors(node);
                if frames[frame_index].next_successor < successors.len() {
                    let successor = successors[frames[frame_index].next_successor].to;
                    frames[frame_index].next_successor += 1;
                    if !indices.contains_key(&successor) {
                        frames.push(TarjanFrame {
                            node: successor,
                            next_successor: 0,
                            entered: false,
                        });
                    } else if on_stack.contains(&successor) {
                        let successor_index = indices[&successor];
                        let lowlink = lowlinks
                            .get_mut(&node)
                            .expect("entered nodes have a lowlink");
                        *lowlink = (*lowlink).min(successor_index);
                    }
                    continue;
                }
                let completed = frames.pop().expect("frame exists").node;
                if lowlinks[&completed] == indices[&completed] {
                    while let Some(member) = stack.pop() {
                        on_stack.remove(&member);
                        components.insert(member, next_component);
                        if member == completed {
                            break;
                        }
                    }
                    next_component += 1;
                }
                if let Some(parent) = frames.last() {
                    let child_lowlink = lowlinks[&completed];
                    let parent_lowlink = lowlinks
                        .get_mut(&parent.node)
                        .expect("entered parent nodes have a lowlink");
                    *parent_lowlink = (*parent_lowlink).min(child_lowlink);
                }
            }
        }
        components
    }

    /// Returns a shortest path from `start` to `target` inside their shared SCC.
    ///
    /// Returns `None` if no path exists, which indicates inconsistent component data.
    ///
    /// - Precondition: `components` describes this graph's SCCs and
    ///   `components[start] == components[target]`.
    /// - Complexity: Expected O(V + E) time and O(V) auxiliary space for V graph
    ///   cells and E stored edges, excluding key operation costs.
    fn shortest_path_within_component(
        &self,
        start: C,
        target: C,
        components: &HashMap<C, usize>,
    ) -> Option<DependencyPath<C, R>> {
        debug_assert!(components.get(&start) == components.get(&target));
        let component = components[&start];
        let mut parent: HashMap<C, Option<(C, DependencyHop<R>)>> = HashMap::new();
        let mut queue = VecDeque::from([start]);
        parent.insert(start, None);
        while let Some(cell) = queue.pop_front() {
            if cell == target {
                return Some(Self::rebuild_path(cell, &parent));
            }
            for edge in self.successors(cell) {
                if components.get(&edge.to) != Some(&component) {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(e) = parent.entry(edge.to) {
                    e.insert(Some((cell, edge.hop)));
                    queue.push_back(edge.to);
                }
            }
        }
        None
    }

    /// Returns the path ending at `end`, following `parent` links back to a root.
    ///
    /// - Precondition: `parent` links from `end` terminate at a `None` root.
    /// - Complexity: Expected O(n) time and result space for n path cells,
    ///   excluding key operation costs.
    fn rebuild_path(
        end: C,
        parent: &HashMap<C, Option<(C, DependencyHop<R>)>>,
    ) -> DependencyPath<C, R> {
        debug_assert!(parent.contains_key(&end));
        let mut cells = vec![end];
        let mut hops = Vec::new();
        let mut cursor = end;
        while let Some(&Some((prev, hop))) = parent.get(&cursor) {
            cells.push(prev);
            hops.push(hop);
            cursor = prev;
        }
        cells.reverse();
        hops.reverse();
        DependencyPath { cells, hops }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Preserves both path kinds, nonempty cycles, and deterministic shared witnesses.
    #[test]
    fn projection_retains_ordinary_and_guarded_reachability() {
        let mut graph = DependencyGraph::new([0, 1, 2, 3]);
        graph.add_dependency(0, 1, DependencyHop::Method('a'));
        graph.add_dependency(1, 2, DependencyHop::Method('b'));
        graph.add_guard(0, 2);
        graph.add_dependency(2, 0, DependencyHop::Method('c'));
        graph.add_dependency(3, 3, DependencyHop::Method('d'));
        let projection = graph.project(&[0, 2, 3]);
        let facts: Vec<_> = projection
            .edges
            .iter()
            .map(|edge| (edge.from, edge.to, edge.guarded))
            .collect();
        assert_eq!(
            facts,
            [
                (0, 0, false),
                (0, 0, true),
                (0, 2, false),
                (0, 2, true),
                (2, 0, false),
                (2, 0, true),
                (2, 2, false),
                (2, 2, true),
                (3, 3, false),
            ]
        );
        let ordinary = projection
            .edges
            .iter()
            .find(|edge| (edge.from, edge.to, edge.guarded) == (0, 2, false))
            .unwrap();
        let mut cursor = ordinary.path;
        let mut cells = Vec::new();
        while let Some(step) = projection.steps.get(cursor) {
            cells.push(step.cell);
            let Some((previous, hop)) = step.previous else {
                break;
            };
            assert!(previous < cursor);
            assert!(matches!(hop, DependencyHop::Method(_)));
            cursor = previous;
        }
        assert_eq!(cells, [2, 1, 0]);
        let empty = DependencyGraph::<_, ()>::new([0]).project(&[0]);
        assert!(empty.edges.is_empty());
        assert!(graph.project(&[]).steps.is_empty());
    }

    /// Preserves method cycles, overlap exclusion, and deterministic guard-cycle paths.
    #[test]
    fn value_free_guard_graph_preserves_cycle_rules_and_paths() {
        let empty = DependencyGraph::<&str, &str>::new([]);
        assert!(empty.analyze().is_ok());

        let mut graph = DependencyGraph::new(["a", "b", "c", "isolated", "constant", "isolated"]);
        graph.add_method("forward", &["a"], &["b"]);
        graph.add_method("reverse", &["b"], &["a"]);
        graph.add_method("forward", &["a"], &["b"]);
        graph.add_method("constant", &[], &["constant"]);
        let order = graph.analyze().unwrap();
        for cell in ["a", "b", "c", "isolated", "constant"] {
            assert_eq!(order.guard_depth(cell), 0);
        }
        graph.add_method("downstream", &["b"], &["c"]);
        graph.add_guard("c", "a");
        graph.add_guard("isolated", "isolated");
        let path = graph.analyze().unwrap_err();
        assert_eq!(path.cells, ["a", "b", "c"]);
        assert_eq!(
            path.hops,
            [
                DependencyHop::Method("forward"),
                DependencyHop::Method("downstream")
            ]
        );

        let mut self_guard = DependencyGraph::<_, ()>::new([1]);
        self_guard.add_guard(1, 1);
        let path = self_guard.analyze().unwrap_err();
        assert_eq!(path.cells, [1]);
        assert!(path.hops.is_empty());

        let mut overlap = DependencyGraph::new([0, 1, 2]);
        overlap.add_method("read-write", &[0, 1], &[1, 2]);
        overlap.add_guard(2, 1);
        let order = overlap.analyze().unwrap();
        assert_eq!(order.guard_depth(0), 0);
        assert_eq!(order.guard_depth(2), 0);
        assert_eq!(order.guard_depth(1), 1);
    }

    /// Retains guard provenance, shortest-path tie order, and repeated guard depths.
    #[test]
    fn value_free_guard_graph_orders_guards_and_shortest_paths() {
        let mut graph = DependencyGraph::new([0, 1, 2, 3, 4, 5, 6, 7]);
        graph.add_guard(0, 1);
        graph.add_guard(0, 1);
        graph.add_method('d', &[1], &[6]);
        graph.add_method('e', &[6], &[7]);
        graph.add_method('f', &[7], &[4]);
        graph.add_method('a', &[1], &[2]);
        graph.add_method('b', &[1], &[3]);
        graph.add_guard(2, 4);
        graph.add_guard(3, 4);
        graph.add_method('c', &[4], &[5]);
        let order = graph.analyze().unwrap();
        for (cell, depth) in [
            (0, 0),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 2),
            (5, 2),
            (6, 1),
            (7, 1),
        ] {
            assert_eq!(order.guard_depth(cell), depth);
        }
        graph.add_guard(5, 0);
        let path = graph.analyze().unwrap_err();
        // The first guard is 0 -> 1; method insertion order chooses 1 -> 2.
        assert_eq!(path.cells, [1, 2, 4, 5, 0]);
        assert_eq!(
            path.hops,
            [
                DependencyHop::Method('a'),
                DependencyHop::Guard,
                DependencyHop::Method('c'),
                DependencyHop::Guard
            ]
        );
    }
}
