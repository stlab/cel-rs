//! Owns callback-free checking catalogs.
//!
//! Project host registrations once, or import a validated description, then borrow
//! the resulting environment for every expression:
//!
//! ```
//! use cel_parser::checking::{CheckingBuilder, CheckingEnvironment};
//! let environment = CheckingBuilder::new().finish().unwrap();
//! let imported = CheckingEnvironment::from_description(environment.description().clone()).unwrap();
//! assert!(imported.resolve_type("i32").is_some());
//! ```

use crate::{Expr, ExprSpan, OpLookup, ParseError, ResolvedLeafType, ResolvedType, Ty, TypeExpr};
use serde::{Deserialize, Serialize};
use std::{
    any::TypeId,
    collections::{HashMap, HashSet},
    fmt,
    sync::Arc,
};

/// Describes value operations without retaining their implementations.
///
/// # Examples
/// See the module example for catalog construction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// A default value is registered.
    pub default_available: bool,
    /// Values support argument cloning.
    pub cloneable: bool,
    /// Values support comparison.
    pub comparable: bool,
    /// Values support diagnostic formatting.
    pub debuggable: bool,
}

impl Capabilities {
    /// Copies host value capabilities without declaring default availability.
    fn from_host(leaf: &ResolvedLeafType) -> Self {
        Self {
            cloneable: leaf.element_type().can_clone_for_argument(),
            comparable: leaf.element_type().can_compare(),
            debuggable: leaf.element_type().can_debug(),
            default_available: false,
        }
    }
}

/// Distinguishes transient host identities from identities owned by one catalog.
#[derive(Clone, Debug)]
enum Identity {
    Host(TypeId),
    Catalog(Arc<()>, u32),
}

/// A nominal identity, diagnostic name, and callback-free capabilities.
///
/// Equality ignores aliases and capabilities. Independent catalogs never share identities.
/// Host leaves are rebound at the checking boundary; imported leaves have no runtime identity.
///
/// # Examples
/// See [`CheckingEnvironment::resolve_type`].
#[derive(Clone, Debug)]
pub struct NominalLeaf {
    identity: Identity,
    name: Arc<str>,
    /// Value capabilities retained by projection.
    pub capabilities: Capabilities,
}

impl PartialEq for NominalLeaf {
    /// Compares nominal identity, independently of diagnostic spelling.
    fn eq(&self, other: &Self) -> bool {
        match (&self.identity, &other.identity) {
            (Identity::Host(a), Identity::Host(b)) => a == b,
            (Identity::Catalog(a, i), Identity::Catalog(b, j)) => Arc::ptr_eq(a, b) && i == j,
            _ => false,
        }
    }
}
impl Eq for NominalLeaf {}

impl NominalLeaf {
    /// Copies semantic facts from a host leaf without retaining executable descriptors.
    ///
    /// - Complexity: O(l) for diagnostic name length l.
    pub(crate) fn from_host(leaf: &ResolvedLeafType) -> Self {
        Self {
            identity: Identity::Host(leaf.type_id()),
            name: Arc::from(leaf.type_name()),
            capabilities: Capabilities::from_host(leaf),
        }
    }

    /// Borrows the diagnostic name.
    ///
    /// # Examples
    /// See [`CheckingEnvironment::resolve_type`].
    pub fn type_name(&self) -> &str {
        &self.name
    }

    /// Returns a host binding identity, or `None` for catalog-owned leaves.
    ///
    /// # Examples
    /// See the module example; imported identities are catalog-local.
    pub fn type_id(&self) -> Option<TypeId> {
        match self.identity {
            Identity::Host(id) => Some(id),
            Identity::Catalog(..) => None,
        }
    }
}

/// Describes a recursive shape using catalog-local leaf references.
///
/// Structural nodes form owned trees; nominal record references may be recursive.
///
/// # Examples
/// See [`CheckingDescription`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CheckingType {
    /// A nominal catalog reference.
    Leaf(u32),
    /// A homogeneous array.
    Array(Box<CheckingType>),
    /// A source-ordered tuple.
    Tuple(Vec<CheckingType>),
    /// Ordered parameters and a result.
    Callable(Vec<CheckingType>, Box<CheckingType>),
}

/// Describes a nominal leaf and its source aliases.
///
/// # Examples
/// See [`CheckingDescription`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeDescription {
    /// The catalog-local identity.
    pub id: u32,
    /// The canonical diagnostic name.
    pub name: String,
    /// Declared source aliases and reserved builtin literal-kind names.
    pub aliases: Vec<String>,
    /// A language primitive name, when this is a primitive.
    pub primitive: Option<String>,
    /// Available value operations.
    pub capabilities: Capabilities,
    /// The element accepted by inclusive-range filtering.
    pub range_element: Option<u32>,
}

/// Describes an overload; member operands begin with the receiver.
///
/// # Examples
/// See [`CheckingBuilder::register_lookup`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationDescription {
    /// The callable operation name.
    pub name: String,
    /// Ordered operand shapes.
    pub operands: Vec<CheckingType>,
    /// The result shape.
    pub result: CheckingType,
}

/// Describes required record fields in canonical order.
///
/// # Examples
/// See [`CheckingBuilder::register_lookup`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordDescription {
    /// The constructor's source name.
    pub name: String,
    /// The constructed nominal identity.
    pub ty: u32,
    /// Required field names and complete shapes.
    pub fields: Vec<(String, CheckingType)>,
}

/// Describes a function-value marker and its dispatch name.
///
/// # Examples
/// See [`CheckingBuilder::register_lookup`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionDescription {
    /// The source callable name.
    pub name: String,
    /// The nominal function marker.
    pub marker: u32,
}

/// An owned serializable checking catalog without Rust identities or callbacks.
///
/// Leaf IDs are local references, not cross-environment equality.
///
/// # Examples
/// ```
/// let environment = cel_parser::checking::CheckingBuilder::new().finish().unwrap();
/// let description = environment.description().clone();
/// assert!(!description.types.is_empty());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckingDescription {
    /// The language builtin/checker contract.
    pub builtin_contract: u32,
    /// Nominal identities and aliases.
    pub types: Vec<TypeDescription>,
    /// Persistent operation overloads.
    pub operations: Vec<OperationDescription>,
    /// Record field contracts.
    pub records: Vec<RecordDescription>,
    /// Function marker contracts.
    pub functions: Vec<FunctionDescription>,
    /// Explicit nominal type-function overloads.
    pub type_functions: Vec<TypeFunctionDescription>,
}

/// A finite type-function overload using catalog-local structural identities.
///
/// The result is a nominal leaf; arguments preserve full recursive shapes.
///
/// # Examples
/// See [`CheckingBuilder::register_type_function`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeFunctionDescription {
    /// The source constructor identifier.
    pub name: String,
    /// Source-ordered complete argument shapes.
    pub arguments: Vec<CheckingType>,
    /// The nominal result identity.
    pub result: CheckingType,
}

/// Rejects invalid descriptions or registrations lacking checking metadata.
///
/// # Examples
/// See [`CheckingEnvironment::from_description`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataError(pub String);
impl fmt::Display for MetadataError {
    /// Formats the failing metadata condition.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for MetadataError {}

/// Records whether the catalog is authoritative for application declarations.
///
/// # Examples
/// See [`check_expr_with_environment`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataAvailability {
    /// Unknown declarations are errors.
    Complete,
    /// Missing host facts produce incomplete-check diagnostics.
    Unavailable,
}

/// Retains an inferred value, definite errors, and unavailable-metadata diagnostics.
///
/// # Examples
/// See [`check_expr_with_environment`].
pub struct CheckingReport<T> {
    /// The best-effort checking result.
    pub value: T,
    /// Definite source errors.
    pub diagnostics: Vec<ParseError>,
    /// Checks requiring unavailable host metadata.
    pub incomplete: Vec<ParseError>,
}

/// Owns validated nominal identities and indexed semantic contracts.
///
/// No environment contains executable descriptors or callbacks.
///
/// # Examples
/// See the module example.
pub struct CheckingEnvironment {
    owner: Arc<()>,
    description: CheckingDescription,
    types: HashMap<u32, Ty>,
    type_indices: HashMap<u32, usize>,
    names: HashMap<String, u32>,
    type_functions: HashMap<String, HashMap<Vec<CheckingType>, u32>>,
    operations: HashMap<String, Vec<SemanticOperation>>,
    records: HashMap<String, SemanticRecord>,
    functions: HashMap<String, Ty>,
    function_names: HashMap<u32, String>,
}

/// Stores a lowered operation shape for repeated checking.
pub(crate) struct SemanticOperation {
    pub(crate) operands: Vec<Ty>,
    pub(crate) result: Ty,
}
/// Stores a lowered required-field schema.
pub(crate) struct SemanticRecord {
    pub(crate) ty: Ty,
    pub(crate) fields: Vec<(String, Ty)>,
}

impl CheckingEnvironment {
    /// Validates and owns a description with fresh catalog-local nominal identities.
    ///
    /// - Complexity: Expected O(n) time and space for description size n,
    ///   including alias syntax and recursive argument shapes.
    ///
    /// # Errors
    /// Rejects incompatible builtin contracts, duplicate identities/names/signatures,
    /// unresolved references, invalid primitives, and shapes deeper than 128 nodes.
    ///
    /// # Examples
    /// See the module example.
    pub fn from_description(description: CheckingDescription) -> Result<Self, MetadataError> {
        validate(&description)?;
        Self::from_validated_description(description)
    }

    /// Lowers validated facts into indexed, freshly owned semantic identities.
    ///
    /// - Complexity: Expected O(n) time and space for description size n.
    fn from_validated_description(description: CheckingDescription) -> Result<Self, MetadataError> {
        let owner = Arc::new(());
        let types: HashMap<_, _> = description
            .types
            .iter()
            .map(|leaf| {
                let ty = leaf
                    .primitive
                    .as_deref()
                    .and_then(Ty::from_name)
                    .unwrap_or_else(|| {
                        Ty::Registered(NominalLeaf {
                            identity: Identity::Catalog(owner.clone(), leaf.id),
                            name: Arc::from(leaf.name.as_str()),
                            capabilities: leaf.capabilities,
                        })
                    });
                (leaf.id, ty)
            })
            .collect();
        let names = description
            .types
            .iter()
            .flat_map(|leaf| {
                leaf.aliases
                    .iter()
                    .map(move |alias| (alias.clone(), leaf.id))
            })
            .collect();
        let mut operations: HashMap<String, Vec<SemanticOperation>> = HashMap::new();
        for operation in &description.operations {
            operations
                .entry(operation.name.clone())
                .or_default()
                .push(SemanticOperation {
                    operands: operation
                        .operands
                        .iter()
                        .map(|ty| lower(ty, &types))
                        .collect(),
                    result: lower(&operation.result, &types),
                });
        }
        let mut records = HashMap::new();
        for record in &description.records {
            records.insert(
                record.name.clone(),
                SemanticRecord {
                    ty: types[&record.ty].clone(),
                    fields: record
                        .fields
                        .iter()
                        .map(|(name, ty)| (name.clone(), lower(ty, &types)))
                        .collect(),
                },
            );
        }
        let functions = description
            .functions
            .iter()
            .map(|function| (function.name.clone(), types[&function.marker].clone()))
            .collect();
        let function_names = description
            .functions
            .iter()
            .map(|function| (function.marker, function.name.clone()))
            .collect();
        let type_indices = description
            .types
            .iter()
            .enumerate()
            .map(|(index, ty)| (ty.id, index))
            .collect();
        let mut environment = Self {
            owner,
            description,
            types,
            type_indices,
            names,
            type_functions: HashMap::new(),
            operations,
            records,
            functions,
            function_names,
        };
        for signature in &environment.description.type_functions {
            let CheckingType::Leaf(result) = signature.result else {
                return Err(MetadataError("type-function result must be nominal".into()));
            };
            environment
                .type_functions
                .entry(signature.name.clone())
                .or_default()
                .insert(signature.arguments.clone(), result);
        }
        Ok(environment)
    }

    /// Borrows the validated wire description.
    ///
    /// # Examples
    /// See [`CheckingDescription`].
    pub fn description(&self) -> &CheckingDescription {
        &self.description
    }

    /// Resolves a registered source name, preserving aliases and catalog ownership.
    ///
    /// - Complexity: Expected O(l + t) for name bytes l and returned shape size t.
    ///
    /// # Examples
    /// ```
    /// let env = cel_parser::checking::CheckingBuilder::new().finish().unwrap();
    /// assert_eq!(env.resolve_type("i32"), Some(cel_parser::Ty::I32));
    /// ```
    pub fn resolve_type(&self, name: &str) -> Option<Ty> {
        self.names.get(name).map(|id| self.types[id].clone())
    }

    /// Returns value capabilities for a nominal or primitive type in this catalog.
    ///
    /// Structural and foreign-catalog types have no nominal capability entry.
    ///
    /// # Examples
    /// ```
    /// let env = cel_parser::checking::CheckingBuilder::new().finish().unwrap();
    /// assert!(env.capabilities(&cel_parser::Ty::I32).unwrap().cloneable);
    /// ```
    pub fn capabilities(&self, ty: &Ty) -> Option<Capabilities> {
        let id = self.nominal_id(ty)?;
        Some(self.description.types[self.type_indices[&id]].capabilities)
    }

    /// Returns the element accepted by a registered inclusive range.
    ///
    /// Types without range capability and foreign-catalog identities return `None`.
    ///
    /// # Examples
    /// ```
    /// let env = cel_parser::checking::CheckingBuilder::new().finish().unwrap();
    /// let range = env.resolve_type("RangeInclusive(i32)").unwrap();
    /// assert_eq!(env.range_element(&range), Some(cel_parser::Ty::I32));
    /// ```
    pub fn range_element(&self, ty: &Ty) -> Option<Ty> {
        let id = self.nominal_id(ty)?;
        self.description.types[self.type_indices[&id]]
            .range_element
            .map(|id| self.types[&id].clone())
    }

    /// Checks an annotation without constructing runtime descriptors.
    ///
    /// Missing host types follow `availability`; invalid language type syntax
    /// remains a definite diagnostic. Unresolved leaves become `Any` without
    /// erasing tuple, array, or callable siblings. Every independent finding is retained.
    /// - Complexity: O(n * (r + t)) for n annotation nodes, worst-case strict
    ///   resolution cost r and returned type area t.
    ///
    /// # Examples
    /// ```
    /// use cel_parser::checking::*;
    /// let environment = CheckingBuilder::new().finish().unwrap();
    /// let ty = cel_parser::CELParser::new(cel_parser::OpLookup::new())
    ///     .parse_type_expr_str("i32").unwrap();
    /// assert_eq!(environment.check_annotation(&ty, MetadataAvailability::Complete).value,
    ///     cel_parser::Ty::I32);
    /// let ty = cel_parser::CELParser::new(cel_parser::OpLookup::new())
    ///     .parse_type_expr_str("(Missing, bool)").unwrap();
    /// let report = environment.check_annotation(&ty, MetadataAvailability::Unavailable);
    /// assert_eq!(report.value,
    ///     cel_parser::Ty::Tuple(vec![cel_parser::Ty::Any, cel_parser::Ty::Bool]));
    /// assert!(report.diagnostics.is_empty());
    /// assert_eq!(report.incomplete.len(), 1);
    /// ```
    pub fn check_annotation(
        &self,
        expr: &TypeExpr,
        availability: MetadataAvailability,
    ) -> CheckingReport<Ty> {
        let (value, errors) = resolve_partial_annotation(expr, &|ty| self.resolve_annotation(ty));
        let (incomplete, diagnostics) = errors.into_iter().partition(|error| {
            availability == MetadataAvailability::Unavailable && is_missing(error)
        });
        CheckingReport {
            value,
            diagnostics,
            incomplete,
        }
    }

    /// Borrows all overloads for one name.
    pub(crate) fn operation_signatures(
        &self,
        name: &str,
    ) -> impl Iterator<Item = &SemanticOperation> {
        self.operations.get(name).into_iter().flatten()
    }
    /// Borrows the required-field contract for one record alias.
    pub(crate) fn record_schema(&self, name: &str) -> Option<&SemanticRecord> {
        self.records.get(name)
    }
    /// Copies the marker for a registered callable.
    pub(crate) fn registered_function_type(&self, name: &str) -> Option<Ty> {
        self.functions.get(name).cloned()
    }
    /// Borrows the dispatch name for a registered function marker.
    pub(crate) fn registered_function_name(&self, marker: &Ty) -> Option<&str> {
        self.function_names
            .get(&self.nominal_id(marker)?)
            .map(String::as_str)
    }

    /// Resolves complete structural annotations without constructing runtime descriptors.
    ///
    /// # Errors
    /// Returns the first unresolved or invalid type; never substitutes `Any`.
    ///
    /// - Complexity: O(n + b) for annotation nodes n and formatted name bytes b.
    pub(crate) fn resolve_annotation(&self, expr: &TypeExpr) -> Result<Ty, ParseError> {
        match expr {
            TypeExpr::Array { element, .. } => {
                Ok(Ty::Array(Box::new(self.resolve_annotation(element)?)))
            }
            TypeExpr::Tuple { elements, .. } => Ok(Ty::Tuple(
                elements
                    .iter()
                    .map(|ty| self.resolve_annotation(ty))
                    .collect::<Result<_, _>>()?,
            )),
            TypeExpr::Named { name, args, span } if name == "Fn" => {
                if let [parameters, result] = args.as_slice()
                    && let Ty::Tuple(parameters) = self.resolve_annotation(parameters)?
                {
                    return Ok(Ty::Callable(
                        parameters,
                        Box::new(self.resolve_annotation(result)?),
                    ));
                }
                Err(ParseError::new_range(
                    "Fn requires a parameter tuple and result type",
                    span.start,
                    span.end,
                ))
            }
            TypeExpr::Named { name, args, span } => {
                if args.is_empty()
                    && let Some(ty) = self.resolve_type(name)
                {
                    return Ok(ty);
                }
                let arguments = args
                    .iter()
                    .map(|arg| self.resolve_annotation(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                let keys = arguments
                    .iter()
                    .map(|ty| self.type_reference(ty))
                    .collect::<Option<Vec<_>>>();
                keys.and_then(|keys| self.type_functions.get(name)?.get(keys.as_slice()))
                    .map(|id| self.types[id].clone())
                    .ok_or_else(|| {
                        missing(
                            if args.is_empty() {
                                format!("unknown type `{name}`")
                            } else {
                                format!(
                                    "unknown concrete type `{name}({})`",
                                    arguments
                                        .iter()
                                        .map(Ty::name)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            },
                            *span,
                        )
                    })
            }
        }
    }

    /// Returns a local structural reference, or `None` for unknown or foreign types.
    ///
    /// - Complexity: O(n) time and result space for n shape nodes.
    ///
    /// # Examples
    /// ```
    /// use cel_parser::{Ty, checking::{CheckingBuilder, CheckingType}};
    /// let environment = CheckingBuilder::new().finish().unwrap();
    /// assert!(matches!(environment.type_reference(&Ty::I32), Some(CheckingType::Leaf(_))));
    /// ```
    pub fn type_reference(&self, ty: &Ty) -> Option<CheckingType> {
        Some(match ty {
            Ty::Array(element) => CheckingType::Array(Box::new(self.type_reference(element)?)),
            Ty::Tuple(elements) => CheckingType::Tuple(
                elements
                    .iter()
                    .map(|ty| self.type_reference(ty))
                    .collect::<Option<_>>()?,
            ),
            Ty::Callable(parameters, result) => CheckingType::Callable(
                parameters
                    .iter()
                    .map(|ty| self.type_reference(ty))
                    .collect::<Option<_>>()?,
                Box::new(self.type_reference(result)?),
            ),
            Ty::Any => return None,
            nominal => CheckingType::Leaf(self.nominal_id(nominal)?),
        })
    }

    /// Returns the local identity of a primitive or an owned nominal leaf.
    fn nominal_id(&self, ty: &Ty) -> Option<u32> {
        match ty {
            Ty::Registered(leaf) => {
                let Identity::Catalog(_, id) = leaf.identity else {
                    return None;
                };
                (self.types.get(&id) == Some(ty)).then_some(id)
            }
            Ty::Array(_) | Ty::Tuple(_) | Ty::Callable(..) | Ty::Any => None,
            primitive => self.names.get(primitive.name().as_ref()).copied(),
        }
    }
}

/// Builds an offline catalog by reading retained host registration facts.
///
/// Runtime descriptors remain in the caller's registrations, never in the finished environment.
///
/// # Examples
/// See the module example.
pub struct CheckingBuilder {
    description: CheckingDescription,
    bindings: HashMap<TypeId, u32>,
}

/// Binds host nominal identities explicitly to one checking catalog.
///
/// This object contains no executable descriptors and is never serialized.
/// A separately imported catalog requires a new binding, even with identical bytes.
///
/// # Examples
/// ```
/// use cel_parser::{Ty, checking::*};
/// let environment = CheckingBuilder::new().finish().unwrap();
/// let mut binding = HostTypeBinding::new(&environment);
/// binding.bind::<i32>(&environment, Ty::I32).unwrap();
/// assert_eq!(binding.resolve(&environment, std::any::TypeId::of::<i32>()), Some(Ty::I32));
/// ```
#[derive(Clone)]
pub struct HostTypeBinding {
    owner: Arc<()>,
    types: HashMap<TypeId, Ty>,
}

impl HostTypeBinding {
    /// Creates an empty binding owned by `environment`.
    ///
    /// # Examples
    /// See the [type example](Self).
    pub fn new(environment: &CheckingEnvironment) -> Self {
        Self {
            owner: environment.owner.clone(),
            types: HashMap::new(),
        }
    }

    /// Binds `T` to the explicitly selected nominal type.
    ///
    /// # Errors
    /// Rejects foreign catalogs, structural/unknown types, and conflicting bindings.
    /// - Complexity: Expected O(t) type comparison and retained type size t.
    ///
    /// # Examples
    /// See the [type example](Self).
    pub fn bind<T: 'static>(
        &mut self,
        environment: &CheckingEnvironment,
        ty: Ty,
    ) -> Result<(), MetadataError> {
        if !Arc::ptr_eq(&self.owner, &environment.owner) || environment.nominal_id(&ty).is_none() {
            return Err(MetadataError(
                "native binding requires a nominal type from its owning catalog".into(),
            ));
        }
        let id = TypeId::of::<T>();
        if self.types.get(&id).is_some_and(|prior| *prior != ty) {
            return Err(MetadataError("conflicting native type binding".into()));
        }
        self.types.insert(id, ty);
        Ok(())
    }

    /// Resolves a host identity only in this binding's owning catalog.
    ///
    /// - Complexity: Expected O(t) for returned type size t.
    ///
    /// # Examples
    /// See the [type example](Self).
    pub fn resolve(&self, environment: &CheckingEnvironment, id: TypeId) -> Option<Ty> {
        Arc::ptr_eq(&self.owner, &environment.owner)
            .then(|| self.types.get(&id).cloned())
            .flatten()
    }
}

impl Default for CheckingBuilder {
    /// Creates a builtin-seeded builder.
    fn default() -> Self {
        Self::new()
    }
}

impl CheckingBuilder {
    /// Projects one nominal overload without executing a host resolver or emitter.
    ///
    /// Repeated keys and result identities merge nominal descriptor facts.
    /// Exact repeats are idempotent.
    ///
    /// # Errors
    /// Rejects invalid constructor names, incomplete descriptors, conflicting results,
    /// and zero-operand names bound to a different source alias identity.
    ///
    /// - Complexity: O(n · m + k · s) time and O(n) retained space for incoming
    ///   descriptor area n, retained nominal metadata area m, k existing signatures,
    ///   and largest compared argument/name area s.
    ///
    /// # Examples
    /// ```
    /// use cel_parser::{ResolvedLeafType, checking::CheckingBuilder};
    /// let mut builder = CheckingBuilder::new();
    /// let argument = ResolvedLeafType::leaf::<i32>("Integer").unwrap().into();
    /// let result = ResolvedLeafType::leaf::<std::ops::Range<i32>>("Bounds").unwrap();
    /// builder.register_type_function("Bounds", &[argument], &result).unwrap();
    /// assert!(builder.finish().is_ok());
    /// ```
    pub fn register_type_function(
        &mut self,
        name: &str,
        arguments: &[ResolvedType],
        result: &ResolvedLeafType,
    ) -> Result<(), MetadataError> {
        if !crate::type_functions::valid_type_function_name(name) {
            return Err(MetadataError("invalid type-function name".into()));
        }
        for argument in arguments {
            argument
                .complete_value_type()
                .map_err(|error| MetadataError(error.to_string()))?;
        }
        result
            .complete_value_type()
            .map_err(|error| MetadataError(error.to_string()))?;
        let arguments = arguments
            .iter()
            .map(|argument| self.shape(argument))
            .collect::<Result<Vec<_>, _>>()?;
        let result = CheckingType::Leaf(self.intern(result)?);
        if arguments.is_empty()
            && self.description.types.iter().any(|ty| {
                ty.aliases.iter().any(|alias| alias == name) && result != CheckingType::Leaf(ty.id)
            })
        {
            return Err(MetadataError(
                "conflicting type alias and zero-operand type function".into(),
            ));
        }
        if let Some(previous) = self
            .description
            .type_functions
            .iter()
            .find(|signature| signature.name == name && signature.arguments == arguments)
        {
            return if previous.result == result {
                Ok(())
            } else {
                Err(MetadataError("conflicting type-function result".into()))
            };
        }
        self.description
            .type_functions
            .push(TypeFunctionDescription {
                name: name.into(),
                arguments,
                result,
            });
        Ok(())
    }

    /// Projects retained argument and result descriptors without invoking callbacks.
    ///
    /// # Errors
    /// Reports invalid or conflicting registrations as [`Self::register_type_function`].
    ///
    /// - Complexity: O(n · m + k² · s) time and O(n) retained space for incoming
    ///   descriptor area n, combined nominal metadata area m, combined signature
    ///   count k, and largest compared argument/name area s.
    ///
    /// # Examples
    /// ```
    /// let functions = cel_parser::type_functions::TypeFunctionRegistry::new();
    /// let mut builder = cel_parser::checking::CheckingBuilder::new();
    /// builder.register_type_functions(&functions).unwrap();
    /// ```
    pub fn register_type_functions(
        &mut self,
        functions: &crate::type_functions::TypeFunctionRegistry,
    ) -> Result<(), MetadataError> {
        for (name, arguments, result) in functions.descriptors() {
            self.register_type_function(name, arguments, result)?;
        }
        Ok(())
    }

    /// Creates a builder seeded with language primitive and range contracts.
    ///
    /// # Examples
    /// See the module example.
    pub fn new() -> Self {
        let mut builder = Self {
            description: CheckingDescription {
                builtin_contract: 1,
                types: vec![],
                operations: vec![],
                records: vec![],
                functions: vec![],
                type_functions: vec![],
            },
            bindings: HashMap::new(),
        };
        for name in crate::op_table::BUILTIN_SCALAR_NAMES {
            let scalar = crate::op_table::builtin_scalar_type(name).expect("builtin scalar");
            builder
                .register_type(
                    name,
                    &ResolvedLeafType::new(*name, (scalar.value_type)()),
                    true,
                )
                .expect("builtin metadata");
        }
        let functions = crate::type_functions::builtin_type_functions();
        builder
            .register_type_functions(functions)
            .expect("builtin type functions");
        for (name, arguments, result) in functions.descriptors() {
            builder
                .register_type(result.type_name(), result, false)
                .expect("builtin alias");
            if name == "RangeInclusive"
                && let [ResolvedType::Scalar(element)] = arguments
            {
                builder
                    .register_range(result, element)
                    .expect("builtin range element");
            }
        }
        builder
            .register_type(
                "char",
                &ResolvedLeafType::leaf::<char>("char").expect("char leaf"),
                false,
            )
            .expect("char metadata");
        let bytes = builder
            .intern(&ResolvedLeafType::leaf::<Vec<u8>>("byte string").expect("bytes leaf"))
            .expect("bytes metadata");
        builder.description.types[bytes as usize]
            .aliases
            .push("byte string".into());
        let cstring = builder
            .intern(
                &ResolvedLeafType::leaf::<std::ffi::CString>("C string").expect("C string leaf"),
            )
            .expect("C string metadata");
        builder.description.types[cstring as usize]
            .aliases
            .push("C string".into());
        builder
    }

    /// Registers a source alias and default availability for a concrete host leaf.
    ///
    /// - Complexity: Expected O(m + l) time for retained type and signature metadata
    ///   area m (including alias entries and name bytes) and incoming names' bytes l;
    ///   O(l) additional name storage.
    ///
    /// # Errors
    /// Rejects names exceeding metadata limits and conflicting source aliases or
    /// zero-operand type functions.
    /// [`Self::finish`] additionally validates source alias grammar.
    ///
    /// # Examples
    /// ```
    /// let mut builder = cel_parser::checking::CheckingBuilder::new();
    /// let leaf = cel_parser::ResolvedLeafType::leaf::<std::path::PathBuf>("Path").unwrap();
    /// builder.register_type("Path", &leaf, false).unwrap();
    /// ```
    pub fn register_type(
        &mut self,
        name: &str,
        leaf: &ResolvedLeafType,
        default_available: bool,
    ) -> Result<(), MetadataError> {
        if !valid_metadata_name(name) {
            return Err(MetadataError("invalid type alias".into()));
        }
        let id = self.intern(leaf)?;
        if self.description.type_functions.iter().any(|signature| {
            signature.name == name
                && signature.arguments.is_empty()
                && signature.result != CheckingType::Leaf(id)
        }) {
            return Err(MetadataError(
                "conflicting type alias and zero-operand type function".into(),
            ));
        }
        if self
            .description
            .types
            .iter()
            .any(|ty| ty.id != id && ty.aliases.iter().any(|alias| alias == name))
        {
            return Err(MetadataError(format!("duplicate type alias `{name}`")));
        }
        let ty = &mut self.description.types[id as usize];
        if !ty.aliases.iter().any(|alias| alias == name) {
            ty.aliases.push(name.into());
        }
        ty.capabilities.default_available |= default_available;
        Ok(())
    }

    /// Selects the effective host default availability for an already registered leaf.
    ///
    /// Unlike adding an alias, this replaces prior availability, including builtin
    /// defaults. It does not construct a value.
    ///
    /// # Errors
    /// Rejects leaves not registered in this builder.
    ///
    /// # Examples
    /// ```
    /// use cel_parser::{checking::*, ResolvedLeafType};
    /// let mut builder = CheckingBuilder::new();
    /// builder.set_default_available(&ResolvedLeafType::leaf::<i32>("i32").unwrap(), false).unwrap();
    /// let environment = builder.finish().unwrap();
    /// assert!(!environment.capabilities(&cel_parser::Ty::I32).unwrap().default_available);
    /// ```
    pub fn set_default_available(
        &mut self,
        leaf: &ResolvedLeafType,
        available: bool,
    ) -> Result<(), MetadataError> {
        let id = self.bindings.get(&leaf.type_id()).ok_or_else(|| {
            MetadataError("default availability requires a registered leaf".into())
        })?;
        self.description.types[*id as usize]
            .capabilities
            .default_available = available;
        Ok(())
    }

    /// Registers an inclusive range's accepted element identity and both source names.
    ///
    /// - Complexity: Expected O(m + l) time for retained type metadata size m
    ///   (including alias entries and name bytes) and incoming names' bytes l;
    ///   O(l) additional name storage.
    ///
    /// # Errors
    /// Rejects conflicting range element identities.
    ///
    /// # Examples
    /// See [`Self::register_type`] for creating host leaves.
    pub fn register_range(
        &mut self,
        range: &ResolvedLeafType,
        element: &ResolvedLeafType,
    ) -> Result<(), MetadataError> {
        self.register_type(range.type_name(), range, false)?;
        self.register_type(element.type_name(), element, false)?;
        let range = self.intern(range)?;
        let element = self.intern(element)?;
        let slot = &mut self.description.types[range as usize].range_element;
        if slot.is_some_and(|previous| previous != element) {
            return Err(MetadataError("conflicting range element".into()));
        }
        *slot = Some(element);
        Ok(())
    }

    /// Projects persistent operation, function, and record metadata without invoking callbacks.
    ///
    /// - Complexity: O(n · (r + n)) time and O(r + n) peak space for new
    ///   registration metadata area n and previously accumulated description area r,
    ///   including names, aliases, and recursive shapes.
    ///
    /// # Errors
    /// Rejects callback-only scopes, legacy tuple registrations, and conflicting metadata.
    ///
    /// # Examples
    /// ```
    /// let mut builder = cel_parser::checking::CheckingBuilder::new();
    /// builder.register_lookup(&cel_parser::OpLookup::new()).unwrap();
    /// ```
    pub fn register_lookup(&mut self, lookup: &OpLookup) -> Result<(), MetadataError> {
        if let Some(category) = lookup.unsupported_checking_metadata() {
            return Err(MetadataError(format!(
                "{category} lacks complete checking metadata"
            )));
        }
        self.project_lookup(lookup)
    }

    /// Projects retained metadata while allowing executing legacy callers to retain opaque scopes.
    ///
    /// - Complexity: O(n · (r + n)) time and O(r + n) peak space for new
    ///   registration metadata area n and previously accumulated description area r,
    ///   including names, aliases, and recursive shapes.
    pub(crate) fn project_lookup(&mut self, lookup: &OpLookup) -> Result<(), MetadataError> {
        for operation in &lookup.registered.operations {
            let operands = operation
                .operands
                .iter()
                .map(|ty| self.shape(ty))
                .collect::<Result<_, _>>()?;
            let result = self.shape(&operation.result)?;
            if self
                .description
                .operations
                .iter()
                .any(|previous| previous.name == operation.name && previous.operands == operands)
            {
                return Err(MetadataError(format!(
                    "duplicate operation signature `{}`",
                    operation.name
                )));
            }
            self.description.operations.push(OperationDescription {
                name: operation.name.into(),
                operands,
                result,
            });
        }
        for record in &lookup.registered.records {
            if self
                .description
                .records
                .iter()
                .any(|previous| previous.name == record.ty.type_name())
            {
                return Err(MetadataError(format!(
                    "duplicate record constructor `{}`",
                    record.ty.type_name()
                )));
            }
            let ty = self.intern(&record.ty)?;
            let fields = record
                .fields
                .iter()
                .map(|field| Ok((field.name.into(), self.shape(&field.ty)?)))
                .collect::<Result<_, MetadataError>>()?;
            let name = record.ty.type_name();
            if !self.description.types[ty as usize]
                .aliases
                .iter()
                .any(|alias| alias == name)
            {
                self.description.types[ty as usize]
                    .aliases
                    .push(name.into());
            }
            self.description.records.push(RecordDescription {
                name: name.into(),
                ty,
                fields,
            });
        }
        for function in &lookup.registered.functions {
            if self
                .description
                .functions
                .iter()
                .any(|previous| previous.name == function.name)
            {
                return Err(MetadataError(format!(
                    "duplicate function name `{}`",
                    function.name
                )));
            }
            let marker = self.intern(&function.marker)?;
            self.description.functions.push(FunctionDescription {
                name: function.name.into(),
                marker,
            });
        }
        Ok(())
    }

    /// Validates and transfers the accumulated description into a fresh environment.
    ///
    /// Ordering ignores registration and hash iteration order for unchanged runtime
    /// identities. Host-only `TypeId` ordering breaks ties between identical
    /// diagnostic names and alias lists; no raw `TypeId` is serialized.
    /// Catalog-local nominal IDs are not stable application identifiers across
    /// builds. A rebuild may reorder IDs and change description bytes without
    /// changing checking semantics.
    ///
    /// - Complexity: O(n log n · m) time and O(n) space for description size n
    ///   and largest compared name or shape size m.
    ///
    /// # Errors
    /// Returns the description-validation errors documented by that method.
    ///
    /// # Examples
    /// See the module example.
    pub fn finish(self) -> Result<CheckingEnvironment, MetadataError> {
        self.finish_with_bindings()
            .map(|(environment, _)| environment)
    }

    /// Finalizes a catalog and its explicit, nonserializable host identity binding.
    ///
    /// # Errors
    /// Reports the same invalid-registration conditions as [`Self::finish`].
    /// - Complexity: Catalog finalization plus expected O(n) host bindings.
    ///
    /// # Examples
    /// ```
    /// let (environment, binding) = cel_parser::checking::CheckingBuilder::new()
    ///     .finish_with_host_binding().unwrap();
    /// assert_eq!(binding.resolve(&environment, std::any::TypeId::of::<i32>()),
    ///     Some(cel_parser::Ty::I32));
    /// ```
    pub fn finish_with_host_binding(
        self,
    ) -> Result<(CheckingEnvironment, HostTypeBinding), MetadataError> {
        let (environment, ids) = self.finish_with_bindings()?;
        let mut binding = HostTypeBinding::new(&environment);
        binding.types.extend(
            ids.into_iter()
                .map(|(host, local)| (host, environment.types[&local].clone())),
        );
        Ok((environment, binding))
    }

    /// Finalizes one deterministic projection together with its host-side identity binding.
    ///
    /// - Complexity: O(n log n · m) for description size n and largest compared name or shape m.
    pub(crate) fn finish_with_bindings(
        mut self,
    ) -> Result<(CheckingEnvironment, HashMap<TypeId, u32>), MetadataError> {
        validate(&self.description)?;
        self.canonicalize();
        let environment = CheckingEnvironment::from_validated_description(self.description)?;
        Ok((environment, self.bindings))
    }

    /// Orders validated records and reassigns all local references consistently.
    ///
    /// - Complexity: O(n log n · m) for description size n and largest compared name or shape m.
    fn canonicalize(&mut self) {
        let mut host_ids = vec![None; self.description.types.len()];
        for (&host, &local) in &self.bindings {
            host_ids[local as usize] = Some(host);
        }
        debug_assert!(host_ids.iter().all(Option::is_some));
        for ty in &mut self.description.types {
            ty.aliases.sort();
        }
        self.description.types.sort_by(|left, right| {
            (&left.name, &left.aliases)
                .cmp(&(&right.name, &right.aliases))
                .then_with(|| host_ids[left.id as usize].cmp(&host_ids[right.id as usize]))
        });
        let identities: HashMap<_, _> = self
            .description
            .types
            .iter()
            .enumerate()
            .map(|(index, ty)| (ty.id, u32::try_from(index).expect("validated catalog size")))
            .collect();
        for ty in &mut self.description.types {
            ty.id = identities[&ty.id];
            ty.range_element = ty.range_element.map(|id| identities[&id]);
        }
        for id in self.bindings.values_mut() {
            *id = identities[id];
        }
        for operation in &mut self.description.operations {
            for operand in &mut operation.operands {
                remap_shape(operand, &identities);
            }
            remap_shape(&mut operation.result, &identities);
        }
        for signature in &mut self.description.type_functions {
            for argument in &mut signature.arguments {
                remap_shape(argument, &identities);
            }
            remap_shape(&mut signature.result, &identities);
        }
        self.description.type_functions.sort_by(|left, right| {
            (&left.name, &left.arguments).cmp(&(&right.name, &right.arguments))
        });
        self.description.operations.sort_by(|left, right| {
            (&left.name, &left.operands).cmp(&(&right.name, &right.operands))
        });
        for record in &mut self.description.records {
            record.ty = identities[&record.ty];
            for (_, field) in &mut record.fields {
                remap_shape(field, &identities);
            }
        }
        self.description
            .records
            .sort_by(|left, right| left.name.cmp(&right.name));
        for function in &mut self.description.functions {
            function.marker = identities[&function.marker];
        }
        self.description
            .functions
            .sort_by(|left, right| left.name.cmp(&right.name));
    }

    /// Interns concrete identity and capabilities without declaring source aliases.
    ///
    /// Selects the lexicographically least retained descriptor name for diagnostics.
    ///
    /// - Complexity: O(t + l) for types t and name bytes l.
    fn intern(&mut self, leaf: &ResolvedLeafType) -> Result<u32, MetadataError> {
        if !valid_metadata_name(leaf.type_name()) {
            return Err(MetadataError("invalid nominal diagnostic name".into()));
        }
        let capabilities = Capabilities::from_host(leaf);
        if let Some(&id) = self.bindings.get(&leaf.type_id()) {
            let ty = &mut self.description.types[id as usize];
            if leaf.type_name() < ty.name.as_str() {
                ty.name = leaf.type_name().into();
            }
            // Metadata can add capabilities through a complete descriptor.
            ty.capabilities.cloneable |= capabilities.cloneable;
            ty.capabilities.comparable |= capabilities.comparable;
            ty.capabilities.debuggable |= capabilities.debuggable;
            return Ok(id);
        }
        let id = u32::try_from(self.description.types.len())
            .map_err(|_| MetadataError("too many nominal types".into()))?;
        let primitive = Ty::from_type_id(leaf.type_id());
        self.description.types.push(TypeDescription {
            id,
            name: leaf.type_name().into(),
            aliases: vec![],
            primitive: (primitive != Ty::Any).then(|| primitive.name().into_owned()),
            capabilities,
            range_element: None,
        });
        self.bindings.insert(leaf.type_id(), id);
        Ok(id)
    }

    /// Projects a complete runtime shape into catalog-local references.
    ///
    /// - Complexity: O(n · t) for shape nodes n and catalog types t.
    fn shape(&mut self, ty: &ResolvedType) -> Result<CheckingType, MetadataError> {
        Ok(match ty {
            ResolvedType::Scalar(leaf) => CheckingType::Leaf(self.intern(leaf)?),
            ResolvedType::Array { element } => CheckingType::Array(Box::new(self.shape(element)?)),
            ResolvedType::Tuple { elements } => CheckingType::Tuple(
                elements
                    .iter()
                    .map(|ty| self.shape(ty))
                    .collect::<Result<_, _>>()?,
            ),
            ResolvedType::Callable { parameters, result } => CheckingType::Callable(
                parameters
                    .iter()
                    .map(|ty| self.shape(ty))
                    .collect::<Result<_, _>>()?,
                Box::new(self.shape(result)?),
            ),
        })
    }
}

/// Reassigns leaf references in one validated structural shape.
///
/// - Complexity: O(n) time and O(d) stack space for nodes n at depth d.
fn remap_shape(shape: &mut CheckingType, identities: &HashMap<u32, u32>) {
    match shape {
        CheckingType::Leaf(id) => *id = identities[id],
        CheckingType::Array(element) => remap_shape(element, identities),
        CheckingType::Tuple(elements) => {
            for element in elements {
                remap_shape(element, identities);
            }
        }
        CheckingType::Callable(parameters, result) => {
            for parameter in parameters {
                remap_shape(parameter, identities);
            }
            remap_shape(result, identities);
        }
    }
}

/// Lowers one validated shape, preserving nominal references without record expansion.
///
/// - Complexity: O(n) time and result space for shape nodes n.
fn lower(shape: &CheckingType, types: &HashMap<u32, Ty>) -> Ty {
    match shape {
        CheckingType::Leaf(id) => types[id].clone(),
        CheckingType::Array(element) => Ty::Array(Box::new(lower(element, types))),
        CheckingType::Tuple(elements) => {
            Ty::Tuple(elements.iter().map(|ty| lower(ty, types)).collect())
        }
        CheckingType::Callable(parameters, result) => Ty::Callable(
            parameters.iter().map(|ty| lower(ty, types)).collect(),
            Box::new(lower(result, types)),
        ),
    }
}

/// Validates external nominal references and structural depth before lowering.
///
/// - Complexity: Expected O(n) time and space for description size n, including shapes.
fn validate(description: &CheckingDescription) -> Result<(), MetadataError> {
    let fail = |message: &str| MetadataError(message.into());
    if description.builtin_contract != 1 {
        return Err(fail("unsupported builtin checking contract"));
    }
    let mut ids = HashSet::new();
    let mut names = HashMap::new();
    let mut primitives = HashSet::new();
    let mut alias_parser = crate::CELParser::new(OpLookup::new());
    for leaf in &description.types {
        if !ids.insert(leaf.id) {
            return Err(fail("duplicate nominal identity"));
        }
        if !valid_metadata_name(&leaf.name) {
            return Err(fail("invalid canonical type name"));
        }
        for alias in &leaf.aliases {
            if !valid_metadata_name(alias) || names.insert(alias.as_str(), leaf).is_some() {
                return Err(fail("duplicate or invalid type alias"));
            }
            if !matches!(alias.as_str(), "byte string" | "C string") {
                let syntax = alias_parser.parse_type_expr_str(alias).map_err(|error| {
                    MetadataError(format!("invalid type alias `{alias}`: {error}"))
                })?;
                if !matches!(syntax, TypeExpr::Named { name, .. } if name != "Fn") {
                    return Err(fail("type alias must name a nominal type"));
                }
            }
        }
        if let Some(primitive) = &leaf.primitive
            && (Ty::from_name(primitive).is_none()
                || !primitives.insert(primitive)
                || !leaf.aliases.contains(primitive))
        {
            return Err(fail("invalid or duplicate primitive identity"));
        }
    }
    validate_builtins(&names)?;
    for leaf in &description.types {
        if leaf.range_element.is_some_and(|id| !ids.contains(&id)) {
            return Err(fail("unresolved range element"));
        }
    }
    let mut shapes = Vec::new();
    for signature in &description.type_functions {
        if !crate::type_functions::valid_type_function_name(&signature.name)
            || !matches!(signature.result, CheckingType::Leaf(_))
        {
            return Err(fail("invalid or duplicate type-function signature"));
        }
        shapes.extend(signature.arguments.iter().map(|ty| (ty, 0usize)));
        shapes.push((&signature.result, 0));
    }
    for operation in &description.operations {
        if !valid_metadata_name(&operation.name) {
            return Err(fail("invalid operation name"));
        }
        shapes.extend(operation.operands.iter().map(|ty| (ty, 0usize)));
        shapes.push((&operation.result, 0));
    }
    let mut records = HashSet::new();
    for record in &description.records {
        if !ids.contains(&record.ty)
            || !records.insert(&record.name)
            || names
                .get(record.name.as_str())
                .is_none_or(|ty| ty.id != record.ty)
        {
            return Err(fail(
                "unresolved record identity or duplicate constructor name",
            ));
        }
        let mut fields = HashSet::new();
        for (name, ty) in &record.fields {
            if !valid_metadata_name(name) || !fields.insert(name) {
                return Err(fail("duplicate or invalid field name"));
            }
            shapes.push((ty, 0));
        }
    }
    let mut functions = HashSet::new();
    let mut markers = HashSet::new();
    for function in &description.functions {
        if !valid_metadata_name(&function.name)
            || !functions.insert(&function.name)
            || !markers.insert(function.marker)
            || !ids.contains(&function.marker)
        {
            return Err(fail("invalid function identity or name"));
        }
    }
    while let Some((shape, depth)) = shapes.pop() {
        if depth > 128 {
            return Err(fail("checking shape exceeds maximum depth 128"));
        }
        match shape {
            CheckingType::Leaf(id) if !ids.contains(id) => {
                return Err(fail("unresolved shape leaf"));
            }
            CheckingType::Leaf(_) => {}
            CheckingType::Array(element) => shapes.push((element, depth + 1)),
            CheckingType::Tuple(elements) => {
                shapes.extend(elements.iter().map(|ty| (ty, depth + 1)))
            }
            CheckingType::Callable(parameters, result) => {
                shapes.extend(parameters.iter().map(|ty| (ty, depth + 1)));
                shapes.push((result, depth + 1));
            }
        }
    }
    let mut signatures = HashSet::new();
    let mut type_functions = HashSet::new();
    for signature in &description.type_functions {
        if !type_functions.insert((signature.name.as_str(), signature.arguments.as_slice())) {
            return Err(fail("duplicate type-function signature"));
        }
        if signature.arguments.is_empty()
            && names
                .get(signature.name.as_str())
                .is_some_and(|alias| signature.result != CheckingType::Leaf(alias.id))
        {
            return Err(fail(
                "conflicting type alias and zero-operand type function",
            ));
        }
    }
    for operation in &description.operations {
        if !signatures.insert((operation.name.as_str(), operation.operands.as_slice())) {
            return Err(fail("duplicate operation signature"));
        }
    }
    validate_builtin_type_functions(description, &names)?;
    Ok(())
}

/// Verifies explicit builtin signatures against their declared catalog roles.
///
/// - Complexity: O(n) time for signature metadata area n and the fixed builtin vocabulary.
fn validate_builtin_type_functions(
    description: &CheckingDescription,
    names: &HashMap<&str, &TypeDescription>,
) -> Result<(), MetadataError> {
    let fail = || MetadataError("missing or inconsistent builtin type-function signature".into());
    for (name, arguments, result) in crate::type_functions::builtin_type_functions().descriptors() {
        let argument = match arguments {
            [] => None,
            [ResolvedType::Scalar(argument)] => Some(CheckingType::Leaf(
                names.get(argument.type_name()).ok_or_else(fail)?.id,
            )),
            _ => return Err(fail()),
        };
        let result = CheckingType::Leaf(names.get(result.type_name()).ok_or_else(fail)?.id);
        if !description.type_functions.iter().any(|signature| {
            signature.name == name
                && signature.arguments == argument.as_slice()
                && signature.result == result
        }) {
            return Err(fail());
        }
    }
    Ok(())
}

/// Verifies that serialized builtin facts agree with the supported language contract.
///
/// - Complexity: Expected O(1), since the builtin vocabulary is fixed.
fn validate_builtins(names: &HashMap<&str, &TypeDescription>) -> Result<(), MetadataError> {
    let fail = |message: &str| MetadataError(message.into());
    let mut identities = HashSet::new();
    let mut role = |name: &str| {
        let leaf = names
            .get(name)
            .copied()
            .ok_or_else(|| fail("missing builtin identity"))?;
        if !identities.insert(leaf.id) {
            return Err(fail("distinct builtin roles share one nominal identity"));
        }
        Ok(leaf)
    };
    for name in crate::op_table::BUILTIN_SCALAR_NAMES {
        let leaf = role(name)?;
        if leaf.primitive.as_deref() != Some(*name)
            || !leaf.capabilities.cloneable
            || !leaf.capabilities.comparable
            || !leaf.capabilities.debuggable
            || leaf.range_element.is_some()
        {
            return Err(fail(
                "inconsistent builtin primitive capabilities or identity",
            ));
        }
    }
    for name in ["char", "byte string", "C string", "RangeFull"] {
        if role(name)?.primitive.is_some() {
            return Err(fail("missing or inconsistent builtin nominal identity"));
        }
    }
    for range in [
        "Range",
        "RangeInclusive",
        "RangeFrom",
        "RangeTo",
        "RangeToInclusive",
    ] {
        for element in crate::op_table::BUILTIN_SCALAR_NAMES
            .iter()
            .filter(|name| !matches!(**name, "bool" | "String"))
        {
            let name = format!("{range}({element})");
            let leaf = role(&name)?;
            let expected = (range == "RangeInclusive").then_some(names[element].id);
            if leaf.primitive.is_some() || leaf.range_element != expected {
                return Err(fail("inconsistent builtin range capability"));
            }
        }
    }
    Ok(())
}

/// Bounds metadata name storage and syntax nesting before invoking the type parser.
///
/// - Complexity: O(l) for name bytes l.
fn valid_metadata_name(name: &str) -> bool {
    if name.trim().is_empty() || name.len() > 4096 {
        return false;
    }
    let mut depth = 0usize;
    for byte in name.bytes() {
        if matches!(byte, b'(' | b'[') {
            depth += 1;
            if depth > 64 {
                return false;
            }
        } else if matches!(byte, b')' | b']') {
            depth = depth.saturating_sub(1);
        }
    }
    true
}

/// Identifies a missing semantic fact without classifying unrelated errors as incomplete.
#[derive(Debug)]
struct MissingMetadata {
    legacy_ignored: bool,
}
impl fmt::Display for MissingMetadata {
    /// Formats the missing-fact category.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("missing checking metadata")
    }
}
impl std::error::Error for MissingMetadata {}

/// Creates a source diagnostic carrying the unavailable-metadata category.
pub(crate) fn missing(message: String, span: ExprSpan) -> ParseError {
    ParseError::new_range(message, span.start, span.end).with_cause(MissingMetadata {
        legacy_ignored: false,
    })
}

/// Marks an unknown name accepted by the older best-effort checking entry points.
pub(crate) fn optional_missing(message: String, span: ExprSpan) -> ParseError {
    ParseError::new_range(message, span.start, span.end).with_cause(MissingMetadata {
        legacy_ignored: true,
    })
}

/// Checks an expression using only catalog facts and lexical declarations.
///
/// `Some(Ty::Any)` declares an unresolved value; `None` permits function-name lookup.
/// Closure bodies remain noncapturing. Unavailable host facts do not erase definite
/// errors in children. No host emitter, constructor, or value operation is invoked.
/// The returned type retains independently known result shapes even when diagnostics
/// are present: logical results are Boolean and resolved casts retain their target.
/// Invalid operations whose results cannot be inferred return [`Ty::Any`], including
/// within compound shapes. A known result type does not imply a valid expression
/// or complete checking; callers must retain both diagnostic collections.
///
/// - Complexity: Matches [`crate::ty::check_expr_with_type_resolver`], excluding projection.
///
/// # Examples
/// ```
/// use cel_parser::{AstContext, OpLookup, Parser, Ty};
/// use cel_parser::checking::*;
/// let expr = Parser::<AstContext>::new(OpLookup::new()).parse_str_ast("1i32 + 2i32").unwrap();
/// let env = CheckingBuilder::new().finish().unwrap();
/// let report = check_expr_with_environment(&expr, &|_| None, &env, MetadataAvailability::Complete);
/// assert_eq!(report.value, Ty::I32);
/// assert!(report.diagnostics.is_empty());
/// let expr = Parser::<AstContext>::new(OpLookup::new())
///     .parse_str_ast("missing && true").unwrap();
/// let report = check_expr_with_environment(&expr, &|_| None, &env, MetadataAvailability::Complete);
/// assert_eq!(report.value, Ty::Bool);
/// assert_eq!(report.diagnostics.len(), 1);
/// ```
pub fn check_expr_with_environment(
    expr: &Expr,
    resolve_ident: &dyn Fn(&str) -> Option<Ty>,
    environment: &CheckingEnvironment,
    availability: MetadataAvailability,
) -> CheckingReport<Ty> {
    let (value, errors) = crate::ty::check_semantic_expr(
        expr,
        resolve_ident,
        &|ty| resolve_partial_annotation(ty, &|ty| environment.resolve_annotation(ty)),
        environment,
    );
    let (incomplete, diagnostics) = errors
        .into_iter()
        .partition(|error| availability == MetadataAvailability::Unavailable && is_missing(error));
    CheckingReport {
        value,
        diagnostics,
        incomplete,
    }
}

/// Resolves annotation shapes, replacing only unresolved subtrees with `Any`.
///
/// Accumulates independent leaf and malformed-callable findings. Nominal generic
/// applications remain unresolved if an argument is unresolved; they never become
/// complete nominal types containing `Any`. `resolve` requires complete types.
///
/// - Complexity: O(n * (r + t)) time and result storage for n annotation nodes,
///   worst-case strict resolver cost r and returned type area t; O(n) traversal stack.
pub(crate) fn resolve_partial_annotation(
    expr: &TypeExpr,
    resolve: &dyn Fn(&TypeExpr) -> crate::Result<Ty>,
) -> (Ty, Vec<ParseError>) {
    let mut errors = Vec::new();
    let value = partial_annotation_type(expr, resolve, &mut errors);
    (value, errors)
}

/// Retains annotation shape and appends each independent finding once.
///
/// - Complexity: Matches [`resolve_partial_annotation`], excluding its result tuple.
fn partial_annotation_type(
    expr: &TypeExpr,
    resolve: &dyn Fn(&TypeExpr) -> crate::Result<Ty>,
    errors: &mut Vec<ParseError>,
) -> Ty {
    let mut child = |expr: &TypeExpr| partial_annotation_type(expr, resolve, errors);
    match expr {
        TypeExpr::Array { element, .. } => Ty::Array(Box::new(child(element))),
        TypeExpr::Tuple { elements, .. } => Ty::Tuple(elements.iter().map(&mut child).collect()),
        TypeExpr::Named { name, args, span } if name == "Fn" => {
            if let [parameters, result] = args.as_slice() {
                let parameters = child(parameters);
                let result = child(result);
                if let Ty::Tuple(parameters) = parameters {
                    return Ty::Callable(parameters, Box::new(result));
                }
            } else {
                args.iter().for_each(|arg| {
                    child(arg);
                });
            }
            errors.push(ParseError::new_range(
                "Fn requires a parameter tuple and result type",
                span.start,
                span.end,
            ));
            Ty::Any
        }
        TypeExpr::Named { args, .. } => {
            let mut complete = true;
            // Visit every argument to retain independent annotation findings.
            for arg in args {
                complete &= !child(arg).contains_any();
            }
            if !complete {
                Ty::Any
            } else {
                match resolve(expr) {
                    Ok(ty) => ty,
                    Err(error) => {
                        errors.push(error);
                        Ty::Any
                    }
                }
            }
        }
    }
}

/// Reports whether an error specifically requires absent host metadata.
pub(crate) fn is_missing(error: &ParseError) -> bool {
    use std::error::Error;
    error
        .source()
        .is_some_and(|cause| cause.is::<MissingMetadata>())
}

/// Reports an unresolved value or operation tolerated by legacy checker contracts.
pub(crate) fn legacy_ignored(error: &ParseError) -> bool {
    use std::error::Error;
    error
        .source()
        .and_then(|cause| cause.downcast_ref::<MissingMetadata>())
        .is_some_and(|missing| missing.legacy_ignored)
}

/// Restores transient host identities for legacy runtime-oriented checker callers.
///
/// - Complexity: Expected O(n) for result nodes n.
pub(crate) fn unbind(
    ty: Ty,
    bindings: &HashMap<u32, TypeId>,
    environment: &CheckingEnvironment,
) -> Ty {
    let local_id = environment.nominal_id(&ty);
    match ty {
        Ty::Registered(mut leaf) => {
            if let Some(id) = local_id
                && let Some(host) = bindings.get(&id)
            {
                leaf.identity = Identity::Host(*host);
            }
            Ty::Registered(leaf)
        }
        Ty::Array(element) => Ty::Array(Box::new(unbind(*element, bindings, environment))),
        Ty::Tuple(elements) => Ty::Tuple(
            elements
                .into_iter()
                .map(|ty| unbind(ty, bindings, environment))
                .collect(),
        ),
        Ty::Callable(parameters, result) => Ty::Callable(
            parameters
                .into_iter()
                .map(|ty| unbind(ty, bindings, environment))
                .collect(),
            Box::new(unbind(*result, bindings, environment)),
        ),
        ty => ty,
    }
}

/// Rebinds transient host leaf identities into the projected catalog recursively.
///
/// - Complexity: O(n) for shape nodes n.
pub(crate) fn bind(
    ty: Ty,
    bindings: &HashMap<TypeId, u32>,
    environment: &CheckingEnvironment,
) -> Ty {
    match ty {
        Ty::Registered(ref leaf) => {
            if let Some(id) = leaf.type_id().and_then(|id| bindings.get(&id)) {
                environment.types[id].clone()
            } else {
                ty
            }
        }
        Ty::Array(element) => Ty::Array(Box::new(bind(*element, bindings, environment))),
        Ty::Tuple(elements) => Ty::Tuple(
            elements
                .into_iter()
                .map(|ty| bind(ty, bindings, environment))
                .collect(),
        ),
        Ty::Callable(parameters, result) => Ty::Callable(
            parameters
                .into_iter()
                .map(|ty| bind(ty, bindings, environment))
                .collect(),
            Box::new(bind(*result, bindings, environment)),
        ),
        ty => ty,
    }
}

#[cfg(test)]
mod host_binding_tests {
    use super::*;

    /// Retains explicit default removal through data-only import and rejects unknown leaves.
    #[test]
    fn default_selection_replaces_seeded_facts() {
        let mut builder = CheckingBuilder::new();
        let unregistered = ResolvedLeafType::leaf::<std::path::PathBuf>("Path").unwrap();
        assert!(builder.set_default_available(&unregistered, true).is_err());
        builder
            .set_default_available(&ResolvedLeafType::leaf::<i32>("i32").unwrap(), false)
            .unwrap();
        let environment = builder.finish().unwrap();
        let imported =
            CheckingEnvironment::from_description(environment.description().clone()).unwrap();
        assert!(!imported.capabilities(&Ty::I32).unwrap().default_available);
    }

    /// Rejects foreign owners, nonnominal shapes, and conflicting explicit selections.
    #[test]
    fn binding_checks_ownership_shape_and_conflicts() {
        let environment = CheckingBuilder::new().finish().unwrap();
        let imported =
            CheckingEnvironment::from_description(environment.description().clone()).unwrap();
        let mut binding = HostTypeBinding::new(&environment);
        assert!(binding.bind::<i32>(&imported, Ty::I32).is_err());
        assert!(binding.bind::<i32>(&environment, Ty::Any).is_err());
        assert!(
            binding
                .bind::<i32>(&environment, Ty::Array(Box::new(Ty::I32)))
                .is_err()
        );
        let foreign = imported.resolve_type("char").unwrap();
        assert!(binding.bind::<char>(&environment, foreign).is_err());
        binding.bind::<i32>(&environment, Ty::I32).unwrap();
        binding.bind::<i32>(&environment, Ty::I32).unwrap();
        assert!(binding.bind::<i32>(&environment, Ty::F64).is_err());
        assert_eq!(
            binding.resolve(&environment, TypeId::of::<i32>()),
            Some(Ty::I32)
        );
        assert_eq!(binding.resolve(&imported, TypeId::of::<i32>()), None);
        assert_eq!(binding.resolve(&environment, TypeId::of::<bool>()), None);
    }
}
