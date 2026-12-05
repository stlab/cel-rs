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
/// Equal registrations are idempotent. Descriptors remain available for host
/// binding and data-only projection; no resolver or emitter is retained.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Default)]
pub struct TypeFunctionRegistry {
    registrations: HashMap<String, HashMap<Vec<TypeIdentity>, Registration>>,
}

impl TypeFunctionRegistry {
    /// Creates an empty overload set.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a nominal result for the name and ordered argument identities.
    ///
    /// # Errors
    /// Rejects non-identifiers, names exceeding 4096 bytes, reserved `Fn`,
    /// incomplete descriptors, and a different result identity for an existing key.
    ///
    /// - Complexity: Expected O(n) time and retained space for descriptor and name size n.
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
        let overloads = self.registrations.entry(name.into()).or_default();
        if let Some(previous) = overloads.get(identities.as_slice()) {
            if previous.signature.result != result_id {
                return Err(TypeFunctionError("conflicting type-function result".into()));
            }
            return Ok(());
        }
        overloads.insert(
            identities.clone(),
            Registration {
                signature: TypeFunctionSignature {
                    name: name.into(),
                    arguments: identities,
                    result: result_id,
                },
                arguments: arguments.to_vec(),
                result,
            },
        );
        Ok(())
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
