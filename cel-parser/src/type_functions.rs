//! Registers finite nominal type applications without executing host callbacks.
//!
//! ```
//! use cel_parser::{ResolvedLeafType, ResolvedType};
//! use cel_parser::type_functions::TypeFunctionRegistry;
//! let argument = ResolvedType::from(ResolvedLeafType::leaf::<i32>("Integer")?);
//! let result = ResolvedLeafType::leaf::<std::ops::Range<i32>>("Bounds")?;
//! let mut functions = TypeFunctionRegistry::new();
//! functions.register("Bounds", std::slice::from_ref(&argument), result.clone())?;
//! assert_eq!(functions.resolve("Bounds", &[argument.identity()]), Some(result));
//! assert_eq!(functions.signatures().count(), 1);
//! assert!(functions.register("Bounds", &[argument],
//!     ResolvedLeafType::leaf::<bool>("bool")?).is_err());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::{ResolvedLeafType, ResolvedType, TypeIdentity};
use std::{any::TypeId, collections::HashMap, fmt};

/// A constructor name, ordered argument identities, and nominal result identity.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeFunctionSignature {
    /// The source constructor identifier.
    pub name: String,
    /// The complete, source-ordered argument identities.
    pub arguments: Vec<TypeIdentity>,
    /// The nominal result's native identity.
    pub result: TypeId,
}

/// An invalid constructor name, incomplete descriptor, or conflicting result.
///
/// # Examples
/// See [`TypeFunctionRegistry::register`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeFunctionError(pub String);

impl fmt::Display for TypeFunctionError {
    /// Formats the registration failure.
    ///
    /// - Complexity: O(n) for message length n.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for TypeFunctionError {}

/// Retains one signature and its concrete descriptors for callback-free projection.
#[derive(Clone)]
struct Registration {
    signature: TypeFunctionSignature,
    arguments: Vec<ResolvedType>,
    result: ResolvedLeafType,
}

/// A finite overload set selected by name and complete argument identity.
///
/// Exact repeats are idempotent. Registrations merge each nominal identity's
/// capabilities and least diagnostic name across all recursive operands and
/// results. Descriptors remain available for host binding and data-only
/// projection; no resolver or emitter is retained.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Default)]
pub struct TypeFunctionRegistry {
    registrations: HashMap<String, HashMap<Vec<TypeIdentity>, Registration>>,
    leaves: HashMap<TypeId, ResolvedLeafType>,
}

impl TypeFunctionRegistry {
    /// Creates an empty overload set.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an overload set containing the builtin signatures and descriptor facts.
    ///
    /// - Complexity: O(n) time and result space for builtin metadata area n.
    ///
    /// # Examples
    /// ```
    /// let functions = cel_parser::type_functions::TypeFunctionRegistry::with_builtins();
    /// assert!(functions.resolve("RangeFull", &[]).is_some());
    /// ```
    pub fn with_builtins() -> Self {
        builtin_type_functions().clone()
    }

    /// Retains nominal descriptor facts for existing and future overloads.
    ///
    /// Unions optional capabilities and selects the least retained diagnostic name
    /// per identity, including occurrences in recursive argument shapes.
    /// This does not declare a source alias or a type-function signature.
    ///
    /// # Errors
    /// Rejects unavailable descriptors and incompatible nominal layouts.
    ///
    /// - Complexity: Expected O(n + r) time and peak space for new descriptor
    ///   area n and combined old/new retained descriptor area r.
    ///
    /// # Examples
    /// ```
    /// use cel_parser::{ResolvedLeafType, type_functions::TypeFunctionRegistry};
    /// let mut functions = TypeFunctionRegistry::new();
    /// functions.register_descriptor(ResolvedLeafType::leaf::<i32>("Integer").unwrap()).unwrap();
    /// assert_eq!(functions.descriptor(std::any::TypeId::of::<i32>()).unwrap().type_name(), "Integer");
    /// assert_eq!(functions.signatures().count(), 0);
    /// ```
    pub fn register_descriptor(&mut self, leaf: ResolvedLeafType) -> Result<(), TypeFunctionError> {
        Self::retain_leaf(&mut self.leaves, &leaf)?;
        self.refresh_descriptors();
        Ok(())
    }

    /// Borrows the effective retained descriptor for a nominal identity, if registered.
    ///
    /// # Examples
    /// See [`Self::register_descriptor`].
    pub fn descriptor(&self, identity: TypeId) -> Option<&ResolvedLeafType> {
        self.leaves.get(&identity)
    }

    /// Registers a nominal result for the name and ordered argument identities.
    ///
    /// Repeating a key with the same result identity merges descriptor facts:
    /// each nominal identity retains the union of optional capabilities and its
    /// least diagnostic name across arguments and results. Exact repeats are idempotent.
    ///
    /// # Errors
    /// Rejects non-identifiers, names exceeding 4096 bytes, reserved `Fn`,
    /// incomplete descriptors, and a different result identity for an existing key.
    ///
    /// - Complexity: Expected O(n + r) time and peak space for new descriptor/name
    ///   area n and combined old/new retained descriptor area r.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn register(
        &mut self,
        name: &str,
        arguments: &[ResolvedType],
        result: ResolvedLeafType,
    ) -> Result<(), TypeFunctionError> {
        if !valid_type_function_name(name) {
            return Err(TypeFunctionError("invalid type-function name".into()));
        }
        for argument in arguments {
            argument
                .complete_value_type()
                .map_err(|error| TypeFunctionError(error.to_string()))?;
        }
        result
            .complete_value_type()
            .map_err(|error| TypeFunctionError(error.to_string()))?;
        let identities: Vec<_> = arguments.iter().map(ResolvedType::identity).collect();
        let result_id = result.element_type().type_id();
        if let Some(previous) = self
            .registrations
            .get(name)
            .and_then(|overloads| overloads.get(identities.as_slice()))
            && previous.signature.result != result_id
        {
            return Err(TypeFunctionError("conflicting type-function result".into()));
        }
        for argument in arguments {
            Self::retain_type(&mut self.leaves, argument)?;
        }
        Self::retain_leaf(&mut self.leaves, &result)?;
        self.registrations
            .entry(name.into())
            .or_default()
            .entry(identities.clone())
            .or_insert_with(|| Registration {
                signature: TypeFunctionSignature {
                    name: name.into(),
                    arguments: identities,
                    result: result_id,
                },
                arguments: arguments.to_vec(),
                result,
            });
        self.refresh_descriptors();
        Ok(())
    }

    /// Rebinds every retained occurrence to its effective nominal descriptor.
    ///
    /// - Complexity: O(n) time and replacement space for retained descriptor area n.
    fn refresh_descriptors(&mut self) {
        for registration in self
            .registrations
            .values_mut()
            .flat_map(HashMap::values_mut)
        {
            registration.result = self.leaves[&registration.signature.result].clone();
            for argument in &mut registration.arguments {
                Self::rebind_type(argument, &self.leaves);
            }
        }
    }

    /// Returns the registered result, or `None` for an unknown name or argument key.
    ///
    /// - Complexity: Expected O(n + r) time and O(r) result space for name and
    ///   identity shape size n and returned descriptor name size r.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn resolve(&self, name: &str, arguments: &[TypeIdentity]) -> Option<ResolvedLeafType> {
        self.registrations
            .get(name)?
            .get(arguments)
            .map(|entry| entry.result.clone())
    }

    /// Retains all nominal facts in one recursive source descriptor.
    ///
    /// # Errors
    /// Rejects unavailable descriptors and incompatible nominal layouts.
    ///
    /// - Complexity: Expected O(n + r) time and peak space for incoming descriptor
    ///   area n and affected retained nominal descriptor area r.
    fn retain_type(
        leaves: &mut HashMap<TypeId, ResolvedLeafType>,
        ty: &ResolvedType,
    ) -> Result<(), TypeFunctionError> {
        match ty {
            ResolvedType::Scalar(leaf) => Self::retain_leaf(leaves, leaf),
            ResolvedType::Array { element } => Self::retain_type(leaves, element),
            ResolvedType::Tuple { elements } => elements
                .iter()
                .try_for_each(|element| Self::retain_type(leaves, element)),
            ResolvedType::Callable { parameters, result } => {
                parameters
                    .iter()
                    .try_for_each(|parameter| Self::retain_type(leaves, parameter))?;
                Self::retain_type(leaves, result)
            }
        }
    }

    /// Combines facts about one concrete nominal leaf.
    ///
    /// # Errors
    /// Rejects unavailable descriptors and incompatible nominal layouts.
    ///
    /// - Complexity: Expected O(n) time and retained space for combined descriptor name size n.
    fn retain_leaf(
        leaves: &mut HashMap<TypeId, ResolvedLeafType>,
        leaf: &ResolvedLeafType,
    ) -> Result<(), TypeFunctionError> {
        leaf.complete_value_type()
            .map_err(|error| TypeFunctionError(error.to_string()))?;
        if let Some(previous) = leaves.get(&leaf.type_id())
            && previous.type_name() <= leaf.type_name()
            && (!leaf.element_type().can_clone_for_argument()
                || previous.element_type().can_clone_for_argument())
            && (!leaf.element_type().can_compare() || previous.element_type().can_compare())
            && (!leaf.element_type().can_debug() || previous.element_type().can_debug())
        {
            return Ok(());
        }
        let merged = match leaves.get(&leaf.type_id()) {
            Some(previous) => previous
                .merge_descriptor(leaf)
                .map_err(|error| TypeFunctionError(error.to_string()))?,
            None => leaf.clone(),
        };
        leaves.insert(leaf.type_id(), merged);
        Ok(())
    }

    /// Rebinds one recursive argument to already retained effective nominal facts.
    ///
    /// - Complexity: O(n) time and replacement space for descriptor area n.
    fn rebind_type(ty: &mut ResolvedType, leaves: &HashMap<TypeId, ResolvedLeafType>) {
        match ty {
            ResolvedType::Scalar(leaf) => *leaf = leaves[&leaf.type_id()].clone(),
            ResolvedType::Array { element } => Self::rebind_type(element, leaves),
            ResolvedType::Tuple { elements } => elements
                .iter_mut()
                .for_each(|element| Self::rebind_type(element, leaves)),
            ResolvedType::Callable { parameters, result } => {
                parameters
                    .iter_mut()
                    .for_each(|parameter| Self::rebind_type(parameter, leaves));
                Self::rebind_type(result, leaves);
            }
        }
    }

    /// Borrows signatures in unspecified order.
    ///
    /// - Complexity: O(n) to traverse n signatures.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn signatures(&self) -> impl Iterator<Item = &TypeFunctionSignature> {
        self.registrations
            .values()
            .flat_map(HashMap::values)
            .map(|entry| &entry.signature)
    }

    /// Borrows retained descriptors without reconstructing source spellings.
    ///
    /// - Complexity: O(n) to traverse n registrations.
    pub(crate) fn descriptors(
        &self,
    ) -> impl Iterator<Item = (&str, &[ResolvedType], &ResolvedLeafType)> {
        self.registrations
            .values()
            .flat_map(HashMap::values)
            .map(|entry| {
                (
                    entry.signature.name.as_str(),
                    entry.arguments.as_slice(),
                    &entry.result,
                )
            })
    }
}

/// Reports whether a name is a nonreserved source identifier.
///
/// - Complexity: O(n) time for name length n.
pub(crate) fn valid_type_function_name(name: &str) -> bool {
    name.len() <= 4096
        && name != "Fn"
        && syn::parse_str::<syn::Ident>(name).is_ok_and(|identifier| identifier == name)
}

/// Borrows the declarative builtin overload set, initialized once.
pub(crate) fn builtin_type_functions() -> &'static TypeFunctionRegistry {
    static FUNCTIONS: std::sync::OnceLock<TypeFunctionRegistry> = std::sync::OnceLock::new();
    FUNCTIONS.get_or_init(crate::op_table::builtin_type_functions)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Retains every optional result capability and canonical name across repeated identity keys.
    #[test]
    fn repeated_identity_registration_merges_descriptor_facts() {
        use cel_runtime::{ValueType, value_type::Leaf};
        for reverse in [false, true] {
            let cloneable = ResolvedLeafType::new("Alpha", ValueType::cloneable_leaf::<String>());
            let comparable = ResolvedLeafType::new(
                "Zeta",
                ValueType::leaf::<String>()
                    .with_equality::<Leaf<String>>()
                    .unwrap()
                    .with_debug::<Leaf<String>>()
                    .unwrap(),
            );
            let descriptors = [cloneable, comparable];
            let mut functions = TypeFunctionRegistry::new();
            for index in if reverse { [1, 0] } else { [0, 1] } {
                functions
                    .register("Make", &[], descriptors[index].clone())
                    .unwrap();
            }
            assert_eq!(functions.signatures().count(), 1);
            let result = functions.resolve("Make", &[]).unwrap();
            assert_eq!(result.type_name(), "Alpha");
            assert!(result.element_type().can_clone_for_argument());
            assert!(result.element_type().can_compare());
            assert!(result.element_type().can_debug());
            let owner = cel_runtime::OwnedValue::new::<Leaf<String>>("value".into())
                .with_value_type(result.element_type().clone())
                .unwrap();
            let copy = owner.try_clone().unwrap();
            assert!(owner.try_eq(&copy).unwrap());
            assert!(owner.try_debug().is_ok());
        }
    }

    /// Preserves alias equality, nominal distinctions, recursive shapes, and finite arity.
    #[test]
    fn type_function_identity_and_overload_contract() {
        let integer = ResolvedType::from(ResolvedLeafType::leaf::<i32>("Integer").unwrap());
        let alias = ResolvedType::from(ResolvedLeafType::leaf::<i32>("Alias").unwrap());
        let distinct = ResolvedType::from(ResolvedLeafType::leaf::<u32>("Integer").unwrap());
        let array = ResolvedType::Array {
            element: Box::new(integer.clone()),
        };
        let other_array = ResolvedType::Array {
            element: Box::new(distinct.clone()),
        };
        let tuple = ResolvedType::Tuple {
            elements: vec![array.clone(), integer.clone()],
        };
        let callable = ResolvedType::Callable {
            parameters: vec![tuple.clone()],
            result: Box::new(array.clone()),
        };
        let result = ResolvedLeafType::leaf::<std::ops::Range<i32>>("Bounds").unwrap();
        let other_result = ResolvedLeafType::leaf::<std::ops::Range<u32>>("Bounds").unwrap();
        let mut functions = TypeFunctionRegistry::new();
        for arguments in [
            vec![],
            vec![integer.clone()],
            vec![array.clone()],
            vec![tuple.clone()],
            vec![callable.clone()],
            vec![integer.clone(), distinct.clone()],
            vec![result.clone().into()],
        ] {
            functions
                .register("Apply", &arguments, result.clone())
                .unwrap();
            functions
                .register("Apply", &arguments, result.clone())
                .unwrap();
            let identities = arguments
                .iter()
                .map(ResolvedType::identity)
                .collect::<Vec<_>>();
            assert_eq!(
                functions.resolve("Apply", &identities),
                Some(result.clone())
            );
            assert!(
                functions
                    .register("Apply", &arguments, other_result.clone())
                    .is_err()
            );
        }
        assert_eq!(functions.signatures().count(), 7);
        functions
            .register(
                "Apply",
                std::slice::from_ref(&distinct),
                other_result.clone(),
            )
            .unwrap();
        assert_eq!(
            functions.resolve("Apply", &[alias.identity()]),
            Some(result)
        );
        assert_eq!(
            functions.resolve("Apply", &[distinct.identity()]),
            Some(other_result)
        );
        for (name, arguments) in [
            ("Missing", vec![]),
            ("Apply", vec![other_array.identity()]),
            ("Apply", vec![integer.identity(), integer.identity()]),
            (
                "Apply",
                vec![tuple.identity(), callable.identity(), array.identity()],
            ),
        ] {
            assert!(functions.resolve(name, &arguments).is_none());
        }
        assert_eq!(integer.identity(), alias.identity());
        assert_ne!(integer.identity(), distinct.identity());
        assert_ne!(array.identity(), other_array.identity());
        assert_ne!(array.identity(), tuple.identity());
        assert_ne!(tuple.identity(), callable.identity());
    }

    /// Rejects names outside the source constructor grammar and missing persistent metadata.
    #[test]
    fn invalid_type_function_registrations() {
        let mut functions = TypeFunctionRegistry::new();
        let result = ResolvedLeafType::leaf::<i32>("Integer").unwrap();
        let error = functions.register("Fn", &[], result.clone()).unwrap_err();
        assert!(error.to_string().contains("invalid type-function name"));
        for name in ["", "Fn", "Apply(i32)", "two words", "a::b", "1a"] {
            assert!(
                functions.register(name, &[], result.clone()).is_err(),
                "{name}"
            );
        }
        assert!(
            functions
                .register(&"A".repeat(4097), &[], result.clone())
                .is_err()
        );
        let incomplete = ResolvedLeafType::new(
            "Incomplete",
            cel_runtime::ValueType::leaf::<cel_runtime::OwnedValue>(),
        );
        assert!(functions.register_descriptor(incomplete.clone()).is_err());
        assert!(
            functions
                .register("Apply", &[], incomplete.clone())
                .is_err()
        );
        assert!(
            functions
                .register("Apply", &[incomplete.into()], result)
                .is_err()
        );
        assert_eq!(functions.signatures().count(), 0);
    }
}
