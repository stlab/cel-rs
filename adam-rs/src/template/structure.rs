//! Projects native recipe structure without constructing values or calling factories.
//!
//! ```
//! let template = adam_rs::TemplateBuilder::new().finish().unwrap();
//! let structure = template.structure();
//! assert!(structure.definitions[0].cells.is_empty());
//! ```

use super::*;

/// Owns the distinct definitions of a native recipe DAG; definition zero is the root.
///
/// No structure retains a factory or a live sheet. See the [module example](self).
pub struct Structure {
    /// Definitions indexed by first discovery in authored relationship order.
    pub definitions: Vec<DefinitionStructure>,
}

/// Retains one native definition's local cells, relationships, and policies.
///
/// Local ordinals refer only to this definition. See [`Structure`].
pub struct DefinitionStructure {
    /// Identifies the immutable native owner.
    pub id: TemplateId,
    /// Cells in native declaration order.
    pub cells: Vec<CellStructure>,
    /// Relationship groups in native declaration order.
    pub relationships: Vec<RelationshipStructure>,
    /// Filters and requirements in attachment order.
    pub policies: Vec<PolicyStructure>,
    /// Conditional branch/default group membership in declaration order.
    pub conditionals: Vec<ConditionalStructure>,
}

/// Describes a native cell without retaining its initializer.
///
/// See [`DefinitionStructure`].
pub struct CellStructure {
    /// Identifies the owning local declaration for diagnostic metadata.
    pub slot: CellSlot,
    /// The local declaration or parameter name.
    pub name: String,
    /// The native cell kind before formal substitution.
    pub kind: CellKind,
    /// Whether this cell aliases a caller-owned parameter.
    pub parameter: bool,
}

/// Describes an ordinary relationship, output writer, or included definition.
///
/// See [`DefinitionStructure`].
pub enum RelationshipStructure {
    /// Authored alternatives before whole-method source specialization.
    Methods(Vec<MethodStructure>),
    /// A single private output writer.
    Out(MethodStructure),
    /// An included definition and its formal-to-actual local cell bindings.
    Include {
        /// The child index in the enclosing [`Structure`].
        definition: usize,
        /// Child formal/local cell ordinal paired with caller local ordinal.
        bindings: Vec<(usize, usize)>,
    },
}

/// Retains the declared edges of one method without its factory.
///
/// See [`RelationshipStructure`].
pub struct MethodStructure {
    /// Read cell ordinals in declared order.
    pub inputs: Vec<usize>,
    /// Written cell ordinals in declared order.
    pub outputs: Vec<usize>,
}

/// Distinguishes guard-producing filters from nonguard requirements.
///
/// See [`DefinitionStructure`].
pub struct PolicyStructure {
    /// The local governed cell.
    pub cell: usize,
    /// Declared dynamic dependencies, excluding the filter candidate.
    pub inputs: Vec<usize>,
    /// Whether this policy is a filter.
    pub is_filter: bool,
}

/// Retains every conditional branch/default group without evaluating keys.
///
/// See [`DefinitionStructure`].
pub struct ConditionalStructure {
    /// Local match-input cells.
    pub inputs: Vec<usize>,
    /// Branch relationship-group ordinals, preserving branch boundaries.
    pub branches: Vec<Vec<usize>>,
    /// Default relationship-group ordinals.
    pub default: Vec<usize>,
}

/// Copies method edge ordinals without accessing the factory.
///
/// - Complexity: O(i + o) copied input and output ordinals.
fn method(method: &MethodRecipe) -> MethodStructure {
    MethodStructure {
        inputs: method.inputs.iter().map(|slot| slot.index).collect(),
        outputs: method.outputs.iter().map(|slot| slot.index).collect(),
    }
}

impl SheetTemplate {
    /// Copies the value-free structure of each distinct native definition once.
    ///
    /// No initializer, policy, key, method, or conditional factory executes.
    /// - Complexity: Expected O(n + e log(e + 1) + b) time and O(n + e + b)
    ///   space for distinct recipe declarations n, retained endpoints e, and
    ///   copied name bytes b; include bindings are sorted by formal ordinal.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn structure(&self) -> Structure {
        let mut pending = vec![self];
        let mut ids = HashMap::from([(self.id(), 0)]);
        let mut definitions = Vec::new();
        let mut next = 0;
        while next < pending.len() {
            let recipe = pending[next];
            next += 1;
            let relationships = recipe
                .relationships
                .iter()
                .map(|relationship| match relationship {
                    RelationshipRecipe::Methods(methods) => {
                        RelationshipStructure::Methods(methods.iter().map(method).collect())
                    }
                    RelationshipRecipe::Out(writer) => RelationshipStructure::Out(method(writer)),
                    RelationshipRecipe::Include { child, bindings } => {
                        let definition = *ids.entry(child.id()).or_insert_with(|| {
                            let id = pending.len();
                            pending.push(child);
                            id
                        });
                        let mut bindings: Vec<_> = bindings
                            .iter()
                            .map(|(formal, actual)| (*formal, actual.index))
                            .collect();
                        bindings.sort_unstable();
                        RelationshipStructure::Include {
                            definition,
                            bindings,
                        }
                    }
                })
                .collect();
            definitions.push(DefinitionStructure {
                id: recipe.id(),
                cells: recipe
                    .cells
                    .iter()
                    .enumerate()
                    .map(|(index, cell)| CellStructure {
                        slot: CellSlot {
                            owner: recipe.owner.clone(),
                            index,
                        },
                        name: cell.name.clone(),
                        kind: cell.kind,
                        parameter: cell.make.is_none(),
                    })
                    .collect(),
                relationships,
                policies: recipe
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::Policy(policy) => Some(PolicyStructure {
                            cell: policy.cell.index,
                            inputs: policy.inputs.iter().map(|slot| slot.index).collect(),
                            is_filter: policy.is_filter,
                        }),
                        _ => None,
                    })
                    .collect(),
                conditionals: recipe
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::Conditional(conditional) => Some(ConditionalStructure {
                            inputs: conditional.inputs.iter().map(|slot| slot.index).collect(),
                            branches: conditional
                                .branches
                                .iter()
                                .map(|branch| branch.iter().map(|group| group.index).collect())
                                .collect(),
                            default: conditional
                                .default
                                .iter()
                                .map(|group| group.index)
                                .collect(),
                        }),
                        _ => None,
                    })
                    .collect(),
            });
        }
        Structure { definitions }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Preserves policy kinds, branch/default groups and shared DAG owners without factories.
    #[test]
    fn snapshot_preserves_structure_without_factories() {
        let child = Rc::new(TemplateBuilder::new().finish().unwrap());
        let mut builder = TemplateBuilder::new();
        let a = builder.parameter::<i32>("a").unwrap();
        let b = builder.parameter::<i32>("b").unwrap();
        let private = builder
            .cell::<i32, _>("private", || panic!("initializer"))
            .unwrap();
        builder
            .filter(&private, std::slice::from_ref(&a), |_, _| panic!("filter"))
            .unwrap();
        builder
            .require(&private, std::slice::from_ref(&b), |_| {
                panic!("requirement")
            })
            .unwrap();
        let branch = builder
            .relationship(vec![
                MethodRecipe::new(
                    std::slice::from_ref(&a),
                    std::slice::from_ref(&b),
                    |_, _| panic!("method"),
                )
                .unwrap(),
            ])
            .unwrap();
        let default = builder
            .relationship(vec![
                MethodRecipe::new(
                    std::slice::from_ref(&b),
                    std::slice::from_ref(&a),
                    |_, _| panic!("method"),
                )
                .unwrap(),
            ])
            .unwrap();
        builder
            .conditional_factory::<i32, _, _>(
                std::slice::from_ref(&a),
                |_| panic!("match"),
                || panic!("keys"),
                vec![vec![branch]],
                vec![default],
            )
            .unwrap();
        builder.include(child.clone(), &[]).unwrap();
        builder.include(child, &[]).unwrap();
        let template = builder.finish().unwrap();
        let snapshot = template.structure();
        drop(template);
        assert_eq!(snapshot.definitions.len(), 2);
        let root = &snapshot.definitions[0];
        assert_eq!(
            root.cells
                .iter()
                .map(|cell| cell.parameter)
                .collect::<Vec<_>>(),
            [true, true, false]
        );
        assert!(root.policies[0].is_filter);
        assert!(!root.policies[1].is_filter);
        assert_eq!(root.policies[0].inputs, [0]);
        assert_eq!(root.policies[1].inputs, [1]);
        assert_eq!(root.conditionals[0].inputs, [0]);
        assert_eq!(root.conditionals[0].branches, [vec![0]]);
        assert_eq!(root.conditionals[0].default, [1]);
        for group in &root.relationships[2..] {
            assert!(
                matches!(group, RelationshipStructure::Include { definition: 1, bindings } if bindings.is_empty())
            );
        }
    }
}
