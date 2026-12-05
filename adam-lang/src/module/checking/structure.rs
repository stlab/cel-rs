//! Composes value-free structural summaries without expanding component occurrences.
//!
//! Intern each definition and formal source mask, build its children iteratively,
//! then project the compact local graph onto formals and a synthetic write entry.
//! The write entry reaches surviving writes, including child-private writes.
//! Witnesses share flat arena nodes; neither traversal nor destruction recurses.

use super::{Body, Kind, ModuleCheckingReport, ModuleDiagnostic, Plan, SourceLabel};
use adam_rs::dependency::{DependencyGraph, DependencyHop};
use std::collections::{HashMap, HashSet};

/// Identifies a definition specialized by its formal source flags.
///
/// Parsed calls, typed native includes, and native `SheetTemplate::bind` reject
/// aliased actuals. Thus supported bindings have the identity formal partition;
/// private cells cannot alias formals or another use's private cells.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    definition: usize,
    sources: Vec<bool>,
}

/// Retains shared explanation fragments without owning expanded inclusion paths.
enum Witness<'a> {
    Site(&'a SourceLabel),
    Join(Vec<usize>),
}

/// One projected boundary dependency with its shared authored explanation.
struct Edge {
    from: usize,
    to: usize,
    guarded: bool,
    witness: usize,
}

/// One independently decidable structural finding.
struct Issue {
    message: &'static str,
    witness: usize,
}

/// Owns immutable boundary facts and direct invocation references for one specialization.
struct Summary<'a> {
    edges: Vec<Edge>,
    issues: Vec<Issue>,
    uses: Vec<(usize, &'a SourceLabel)>,
    blocked: bool,
    guard_cycle: bool,
}

/// Owns interned specializations and an acyclic, flat witness arena.
struct Builder<'a, 's> {
    plans: &'a [Plan<'s>],
    cache: HashMap<Key, usize>,
    keys: Vec<Key>,
    summaries: Vec<Option<Summary<'a>>>,
    witnesses: Vec<Witness<'a>>,
}

impl<'a, 's> Builder<'a, 's> {
    /// Interns one specialization, retaining no occurrence-specific identities.
    ///
    /// - Complexity: Expected O(F) time and storage for F formal source flags.
    fn intern(&mut self, key: Key) -> usize {
        if let Some(&id) = self.cache.get(&key) {
            return id;
        }
        let id = self.keys.len();
        self.cache.insert(key.clone(), id);
        self.keys.push(key);
        self.summaries.push(None);
        id
    }

    /// Retains one authored source site.
    ///
    /// - Complexity: Amortized O(1) time and storage.
    fn site(&mut self, site: &'a SourceLabel) -> usize {
        let id = self.witnesses.len();
        self.witnesses.push(Witness::Site(site));
        id
    }

    /// Joins shared fragments without copying their reachable labels.
    ///
    /// - Precondition: Each child already belongs to this witness arena.
    /// - Complexity: Amortized O(n) time and storage for n child references.
    fn join(&mut self, children: Vec<usize>) -> usize {
        debug_assert!(children.iter().all(|id| *id < self.witnesses.len()));
        let id = self.witnesses.len();
        self.witnesses.push(Witness::Join(children));
        id
    }

    /// Returns local source flags after formal substitution.
    ///
    /// - Complexity: O(C) time and storage for C authored cells.
    fn sources(&self, id: usize) -> Vec<bool> {
        let key = &self.keys[id];
        self.plans[key.definition]
            .cells
            .iter()
            .enumerate()
            .map(|(cell, value)| {
                key.sources
                    .get(cell)
                    .copied()
                    .unwrap_or(value.kind == Kind::Source)
            })
            .collect()
    }

    /// Interns direct child specializations in authored traversal order.
    ///
    /// - Complexity: Expected O(N + A) time and storage for local body nodes N
    ///   and direct-use argument endpoints A.
    fn children(&mut self, id: usize, sources: &[bool]) -> Vec<(usize, &'a SourceLabel)> {
        let plan = &self.plans[self.keys[id].definition];
        let mut pending: Vec<_> = plan.body.iter().rev().collect();
        let mut children = Vec::new();
        while let Some(item) = pending.pop() {
            match item {
                Body::Use {
                    target,
                    bindings,
                    label,
                } => {
                    let key = Key {
                        definition: *target,
                        sources: bindings.iter().map(|cell| sources[*cell]).collect(),
                    };
                    children.push((self.intern(key), label));
                }
                Body::Conditional { body, .. } => pending.extend(body.iter().rev()),
                _ => {}
            }
        }
        children
    }

    /// Builds every reachable specialization in iterative dependency order.
    ///
    /// - Complexity: Sum of compact local build costs over distinct reachable
    ///   specializations, plus their direct-use argument endpoints.
    fn build(&mut self, root: usize) {
        let mut pending = vec![(root, false)];
        while let Some((id, ready)) = pending.pop() {
            if self.summaries[id].is_some() {
                continue;
            }
            let sources = self.sources(id);
            let children = self.children(id, &sources);
            if ready {
                let summary = self.local(id, &sources, children);
                self.summaries[id] = Some(summary);
            } else {
                pending.push((id, true));
                pending.extend(children.iter().rev().map(|(id, _)| (*id, false)));
            }
        }
    }

    /// Builds and projects a specialization using only local cells and direct-use boundaries.
    ///
    /// - Complexity: Expected O(B(V + E) + B² + N + A) time and O(BV + B² +
    ///   E + N + A) retained/auxiliary storage for B exposed entries, V compact
    ///   vertices, E local/child-summary edges, N body nodes and authored
    ///   method/guard endpoints, and A use arguments.
    ///   Witness prefixes share storage rather than enumerating paths.
    fn local(
        &mut self,
        id: usize,
        sources: &[bool],
        uses: Vec<(usize, &'a SourceLabel)>,
    ) -> Summary<'a> {
        let plan = &self.plans[self.keys[id].definition];
        let written = plan.cells.len();
        let mut cells: Vec<_> = plan
            .cells
            .iter()
            .map(|cell| self.site(&cell.label))
            .collect();
        cells.push(self.site(&plan.label));
        cells.extend(uses.iter().map(|(_, label)| self.site(label)));
        let mut local = Local {
            graph: DependencyGraph::new(0..cells.len()),
            guards: HashMap::new(),
            cells,
            frontier: Vec::new(),
        };
        let mut issues = Vec::new();
        let mut blocked = plan.blocked;
        let mut inherited_cycle = false;
        let mut use_index = 0;
        let mut pending: Vec<_> = plan.body.iter().rev().map(Action::Item).collect();
        while let Some(action) = pending.pop() {
            let item = match action {
                Action::Item(item) => item,
                Action::Guard {
                    inputs,
                    first,
                    witness,
                } => {
                    for &input in inputs {
                        for index in first..local.frontier.len() {
                            local.edge(input, local.frontier[index], true, witness);
                        }
                    }
                    continue;
                }
            };
            match item {
                Body::Relationship { methods, label } => {
                    let mut survived = false;
                    for method in methods {
                        if !adam_rs::template::method_survives_sources(&method.outputs, |id| {
                            sources[*id]
                        }) {
                            continue;
                        }
                        survived = true;
                        let witness = self.site(&method.label);
                        local
                            .graph
                            .add_method(witness, &method.inputs, &method.outputs);
                        for &output in &method.outputs {
                            local.edge(written, output, false, witness);
                            local.frontier.push(output);
                        }
                    }
                    if !survived && !methods.is_empty() {
                        issues.push(Issue {
                            message: "source specialization leaves an empty relationship",
                            witness: self.site(label),
                        });
                    }
                }
                Body::Filter {
                    cell,
                    inputs,
                    label,
                } => {
                    let witness = self.site(label);
                    for &input in inputs {
                        local.edge(input, *cell, true, witness);
                    }
                }
                Body::Conditional {
                    inputs,
                    body,
                    label,
                } => {
                    pending.push(Action::Guard {
                        inputs,
                        first: local.frontier.len(),
                        witness: self.site(label),
                    });
                    pending.extend(body.iter().rev().map(Action::Item));
                }
                Body::Use {
                    target,
                    bindings,
                    label,
                } => {
                    let child = uses[use_index].0;
                    let entry = written + 1 + use_index;
                    use_index += 1;
                    let site = self.site(label);
                    let summary = self.summaries[child].as_ref().expect("child postorder");
                    blocked |= summary.blocked;
                    inherited_cycle |= summary.guard_cycle;
                    let formals = self.plans[*target].formals;
                    for index in 0..summary.edges.len() {
                        let edge = &self.summaries[child].as_ref().unwrap().edges[index];
                        let from = if edge.from == formals {
                            entry
                        } else {
                            bindings[edge.from]
                        };
                        let to = if edge.to == formals {
                            entry
                        } else {
                            bindings[edge.to]
                        };
                        let guarded = edge.guarded;
                        let witness = self.join(vec![site, edge.witness]);
                        local.edge(from, to, guarded, witness);
                    }
                    local.edge(written, entry, false, site);
                    local.frontier.push(entry);
                }
            }
        }
        let cycle = local.graph.analyze().err();
        let guard_cycle = inherited_cycle || cycle.is_some();
        // [knowledge] An inherited cycle already supplies the representative
        // rejection. Do not rediagnose that same cycle in every containing graph.
        // Independent source-specialization/body findings remain retained.
        if !inherited_cycle && let Some(path) = cycle {
            let start = path.cells[0];
            let end = *path.cells.last().unwrap();
            let mut witness = vec![local.cells[start], local.guards[&(end, start)]];
            for (index, hop) in path.hops.iter().enumerate() {
                witness.push(local.hop(path.cells[index], path.cells[index + 1], *hop));
                witness.push(local.cells[path.cells[index + 1]]);
            }
            issues.push(Issue {
                message: "guard dependency cycle: governed cell reaches its guard input",
                witness: self.join(witness),
            });
        }
        let mut boundaries: Vec<_> = (0..plan.formals).collect();
        boundaries.push(written);
        let projection = local.graph.project(&boundaries);
        let mut paths: Vec<usize> = Vec::with_capacity(projection.steps.len());
        for step in &projection.steps {
            let witness = match step.previous {
                None => local.cells[step.cell],
                Some((previous, hop)) => self.join(vec![
                    paths[previous],
                    local.hop(projection.steps[previous].cell, step.cell, hop),
                    local.cells[step.cell],
                ]),
            };
            paths.push(witness);
        }
        let edges = projection
            .edges
            .into_iter()
            .map(|edge| Edge {
                from: if edge.from == written {
                    plan.formals
                } else {
                    edge.from
                },
                to: if edge.to == written {
                    plan.formals
                } else {
                    edge.to
                },
                guarded: edge.guarded,
                witness: paths[edge.path],
            })
            .collect();
        Summary {
            edges,
            issues,
            uses,
            blocked,
            guard_cycle,
        }
    }

    /// Materializes representative labels, visiting each shared fragment once.
    ///
    /// - Complexity: Expected O(W + L) traversal/storage for reachable witness
    ///   references W and authored label bytes L; repeated source labels are deduplicated.
    fn labels(&self, roots: impl IntoIterator<Item = usize>) -> Vec<SourceLabel> {
        let mut pending: Vec<_> = roots.into_iter().collect();
        pending.reverse();
        let mut visited = HashSet::new();
        let mut sites = HashSet::new();
        let mut labels = Vec::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            match &self.witnesses[id] {
                Witness::Join(children) => pending.extend(children.iter().rev().copied()),
                Witness::Site(label) => {
                    let location = label.location.as_ref().map(|site| {
                        (
                            &site.source,
                            site.span.start.line,
                            site.span.start.column,
                            site.span.end.line,
                            site.span.end.column,
                        )
                    });
                    if sites.insert((location, label.label.as_str())) {
                        labels.push((*label).clone());
                    }
                }
            }
        }
        labels
    }

    /// Emits each specialization's findings once with its first representative invocation chain.
    ///
    /// - Complexity: Summary/use traversal plus materialized diagnostic witness
    ///   traversal and output bytes; no expanded occurrence paths are visited.
    fn report(&mut self, roots: &[usize], report: &mut ModuleCheckingReport) {
        let mut visited = HashSet::new();
        let mut pending: Vec<_> = roots.iter().rev().map(|id| (*id, None)).collect();
        while let Some((id, chain)) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            let summary = self.summaries[id].as_ref().unwrap();
            let use_count = summary.uses.len();
            for issue in &summary.issues {
                report.diagnostics.push(ModuleDiagnostic {
                    message: issue.message.into(),
                    labels: self.labels(std::iter::once(issue.witness).chain(chain)),
                    cause: None,
                });
            }
            if summary.blocked {
                let site = &self.plans[self.keys[id].definition].label;
                let defining = self.site(site);
                report.incomplete.push(ModuleDiagnostic {
                    message: "incomplete checking: failed prerequisites prevent complete dependency validation".into(),
                    labels: self.labels(std::iter::once(defining).chain(chain)),
                    cause: None,
                });
            }
            for index in (0..use_count).rev() {
                let (child, site) = self.summaries[id].as_ref().unwrap().uses[index];
                let site = self.site(site);
                let chain = self.join(chain.into_iter().chain([site]).collect());
                pending.push((child, Some(chain)));
            }
        }
    }
}

/// Owns one compact graph and its edge/cell witness identities.
struct Local {
    graph: DependencyGraph<usize, usize>,
    guards: HashMap<(usize, usize), usize>,
    cells: Vec<usize>,
    frontier: Vec<usize>,
}

impl Local {
    /// Adds an already resolved edge, retaining the first authored guard explanation.
    ///
    /// - Complexity: Expected amortized O(1).
    fn edge(&mut self, from: usize, to: usize, guarded: bool, witness: usize) {
        let hop = if guarded {
            self.guards.entry((from, to)).or_insert(witness);
            DependencyHop::Guard
        } else {
            DependencyHop::Method(witness)
        };
        self.graph.add_dependency(from, to, hop);
    }

    /// Returns the shared explanation for one dependency hop.
    ///
    /// - Precondition: The edge belongs to this local graph.
    /// - Complexity: Expected O(1).
    fn hop(&self, from: usize, to: usize, hop: DependencyHop<usize>) -> usize {
        debug_assert!(from < self.cells.len() && to < self.cells.len());
        match hop {
            DependencyHop::Method(witness) => witness,
            DependencyHop::Guard => self.guards[&(from, to)],
        }
    }
}

/// Suspends local traversal until a conditional's surviving write frontier is known.
enum Action<'a> {
    Item(&'a Body),
    Guard {
        inputs: &'a [usize],
        first: usize,
        witness: usize,
    },
}

/// Validates roots through a shared cache of compact structural specializations.
///
/// Root order selects representative invocation provenance. A specialization's
/// key includes all formal source flags; supported bindings prohibit aliases.
///
/// - Complexity: Sum of compact local projection costs over S distinct reachable
///   specializations, plus emitted witness traversals. S can be exponential in
///   formal source flags, but does not count equivalent expanded occurrences.
pub(super) fn validate(
    plans: &[Plan<'_>],
    roots: impl IntoIterator<Item = usize>,
    report: &mut ModuleCheckingReport,
) {
    let mut builder = Builder {
        plans,
        cache: HashMap::new(),
        keys: Vec::new(),
        summaries: Vec::new(),
        witnesses: Vec::new(),
    };
    let roots: Vec<_> = roots
        .into_iter()
        .map(|definition| {
            builder.intern(Key {
                definition,
                sources: vec![false; plans[definition].formals],
            })
        })
        .collect();
    for &root in &roots {
        builder.build(root);
    }
    builder.report(&roots, report);
}
