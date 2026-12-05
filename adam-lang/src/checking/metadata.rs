//! Exports and imports an application's whole, callback-free checking environment.
//!
//! The host explicitly exports after registration. Save the returned UTF-8 JSON
//! using your application's file-replacement policy; no editor launches the host.
//! Pin both identity fields when importing, and regenerate the saved artifact and
//! update its revision whenever the checking contract changes. An offline reader
//! cannot detect an unexported registration change under an unchanged revision.
//!
//! ```rust
//! use adam_lang::{TypeRegistry, checking::metadata::{
//!     EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
//! }};
//! let identity = EnvironmentIdentity {
//!     application: "my.application".into(),
//!     revision: "1".into(),
//! };
//! let text = export_checking_metadata(
//!     &TypeRegistry::new(), &cel_parser::OpLookup::new(), &identity,
//! )?;
//! let environment = import_checking_metadata(&text, &identity)?;
//! assert!(environment.cel().resolve_type("i32").is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Imports replace, rather than extend, bundled library environments. Artifacts
//! contain catalog-local IDs, never native bindings, callbacks, or runtime type
//! descriptors. Nominal record recursion is valid; structural shapes are trees.
//! Artifacts require schema version 2, checker contract `cel-adam-checking/2`,
//! and `environment: { cel: ..., cellTypes: [...] }`. The CEL description requires
//! explicit `typeFunctions` signatures; `cellTypes` lists Adam-registered leaf
//! IDs from that catalog. Regenerate older artifacts; import never infers type
//! applications or storage membership.

use crate::{TypeRegistry, checking::AdamCheckingEnvironment, checking_environment};
use cel_parser::{
    OpLookup,
    checking::{
        Capabilities, CheckingDescription, CheckingEnvironment, CheckingType, FunctionDescription,
        MetadataError, OperationDescription, RecordDescription, TypeDescription,
        TypeFunctionDescription,
    },
};
use serde::{Deserialize, Serialize};

/// The supported whole-environment schema version.
const SCHEMA_VERSION: u32 = 2;
/// The compatible CEL and Adam static-checking contract.
const CHECKER_CONTRACT: &str = "cel-adam-checking/2";
/// The maximum UTF-8 artifact size, in bytes.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The maximum JSON container nesting, including the envelope.
const MAX_DEPTH: usize = 64;

/// An application-owned, nonempty identity and checking-contract revision.
///
/// Import compares both strings exactly. Whitespace-only identities are invalid.
///
/// # Examples
/// See the [module example](self).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentIdentity {
    /// The stable application identifier.
    pub application: String,
    /// The application-supplied checking-contract revision.
    pub revision: String,
}

/// Exports effective registrations without invoking application callbacks.
///
/// Identical effective registrations in the same process produce identical bytes.
/// The catalog's documented host-identity tie-break does not promise identical
/// bytes across independently built executables.
///
/// # Errors
/// Rejects empty identities, opaque registrations lacking complete metadata,
/// invalid descriptions, and artifacts exceeding 8 MiB or 64 JSON containers
/// of nesting. Errors identify the category and a corrective action.
///
/// - Complexity: Environment projection costs plus O(n) time and space for
///   description and JSON size n.
///
/// # Examples
/// See the [module example](self).
pub fn export_checking_metadata(
    types: &TypeRegistry,
    lookup: &OpLookup,
    identity: &EnvironmentIdentity,
) -> Result<String, MetadataError> {
    validate_identity(identity)?;
    let environment = checking_environment(types, lookup).map_err(|error| {
        MetadataError(format!(
            "environment registration: {error}; use complete persistent type, operation, \
             function and record registrations, then regenerate metadata"
        ))
    })?;
    let artifact = Artifact {
        schema_version: SCHEMA_VERSION,
        checker_contract: CHECKER_CONTRACT.into(),
        application: Application {
            id: identity.application.clone(),
            revision: identity.revision.clone(),
        },
        environment: WireAdamEnvironment {
            cel: WireEnvironment::from(environment.cel().description()),
            cell_types: environment.cell_types().to_vec(),
        },
    };
    let text = serde_json::to_string_pretty(&artifact).map_err(|error| json_error(&error))?;
    validate_bounds(&text)?;
    Ok(text)
}

/// Imports a fully validated environment pinned to the expected application contract.
///
/// The result contains no executable registrations and supplies the whole
/// effective environment, without adding standard or geometry libraries.
/// Unknown fields, duplicate fields, and incomplete shapes are errors.
///
/// # Errors
/// Rejects malformed JSON, artifacts exceeding 8 MiB or 64 nested JSON
/// containers, unsupported schema/checker contracts, empty or mismatched
/// application identities/revisions, and invalid shared checking descriptions.
/// No environment is published on failure.
///
/// - Complexity: Expected O(n + m log m) time and O(n) space for combined
///   artifact/expected-identity size n and m cell membership IDs.
///
/// # Examples
/// See the [module example](self).
pub fn import_checking_metadata(
    text: &str,
    expected: &EnvironmentIdentity,
) -> Result<AdamCheckingEnvironment, MetadataError> {
    validate_identity(expected)?;
    validate_bounds(text)?;
    let artifact: Artifact = serde_json::from_str(text).map_err(|error| json_error(&error))?;
    if artifact.schema_version != SCHEMA_VERSION {
        return Err(MetadataError(format!(
            "schemaVersion: expected {SCHEMA_VERSION}, received {}; regenerate metadata \
             or use a compatible server",
            artifact.schema_version
        )));
    }
    if artifact.checker_contract != CHECKER_CONTRACT {
        return Err(MetadataError(format!(
            "checkerContract: expected {CHECKER_CONTRACT:?}, received {:?}; regenerate \
             metadata or use a compatible server",
            artifact.checker_contract
        )));
    }
    if artifact.application.id.trim().is_empty() || artifact.application.id != expected.application
    {
        return Err(MetadataError(format!(
            "application.id: expected {:?}, received {:?}; correct the expected application \
             setting or regenerate metadata",
            expected.application, artifact.application.id
        )));
    }
    if artifact.application.revision.trim().is_empty()
        || artifact.application.revision != expected.revision
    {
        return Err(MetadataError(format!(
            "application.revision: expected {:?}, received {:?}; correct the expected revision \
             setting or regenerate stale metadata",
            expected.revision, artifact.application.revision
        )));
    }
    let cel = CheckingEnvironment::from_description(artifact.environment.cel.into()).map_err(|error| {
        MetadataError(format!(
            "environment description: {error}; correct host registrations and regenerate metadata"
        ))
    })?;
    AdamCheckingEnvironment::from_parts(cel, artifact.environment.cell_types).map_err(|error| {
        MetadataError(format!(
            "environment membership: {error}; correct host registrations and regenerate metadata"
        ))
    })
}

/// Rejects empty application identity settings.
///
/// - Complexity: O(n) time for the identity's n bytes.
fn validate_identity(identity: &EnvironmentIdentity) -> Result<(), MetadataError> {
    for (field, value) in [
        ("application", identity.application.as_str()),
        ("revision", identity.revision.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(MetadataError(format!(
                "expected.{field}: must be nonempty; correct the identity setting and regenerate metadata"
            )));
        }
    }
    Ok(())
}

/// Formats JSON schema failures with the decoder's field and line information.
///
/// - Complexity: O(n) time and result space for n error-message bytes.
fn json_error(error: &serde_json::Error) -> MetadataError {
    MetadataError(format!(
        "JSON/schema: {error}; correct the artifact or regenerate metadata with a compatible exporter"
    ))
}

/// Bounds input before recursive JSON decoding, ignoring delimiters inside strings.
///
/// Syntax validity remains the JSON decoder's responsibility.
///
/// - Complexity: O(n) time and O(1) space for n text bytes.
fn validate_bounds(text: &str) -> Result<(), MetadataError> {
    if text.len() > MAX_BYTES {
        return Err(MetadataError(format!(
            "JSON size: exceeds {MAX_BYTES} bytes; reduce registrations and regenerate metadata"
        )));
    }
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    // Count JSON containers before allowing the recursive decoder to allocate.
    for byte in text.bytes() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return Err(MetadataError(format!(
                            "JSON depth: exceeds {MAX_DEPTH} containers; simplify shapes and regenerate metadata"
                        )));
                    }
                }
                b'}' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Owns the strict versioned whole-environment wire envelope.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Artifact {
    schema_version: u32,
    checker_contract: String,
    application: Application,
    environment: WireAdamEnvironment,
}

/// Owns the artifact header's application identity.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Application {
    id: String,
    revision: String,
}

/// Encodes the required CEL catalog and explicit Adam storage membership.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireAdamEnvironment {
    cel: WireEnvironment,
    #[serde(rename = "cellTypes")]
    cell_types: Vec<u32>,
}

/// Encodes shared descriptions with explicit shape tags and strict field checking.
///
/// This transport representation has no checking or type-resolution semantics.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEnvironment {
    builtin_contract: u32,
    types: Vec<WireLeaf>,
    operations: Vec<WireOperation>,
    records: Vec<WireRecord>,
    functions: Vec<WireFunction>,
    #[serde(rename = "typeFunctions")]
    type_functions: Vec<WireTypeFunction>,
}

/// Encodes an explicit nominal type application with complete argument shapes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireTypeFunction {
    name: String,
    arguments: Vec<WireShape>,
    result: WireShape,
}

/// Encodes one nominal identity and its shared capabilities.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireLeaf {
    id: u32,
    name: String,
    aliases: Vec<String>,
    #[serde(deserialize_with = "required_option")]
    primitive: Option<String>,
    capabilities: WireCapabilities,
    #[serde(deserialize_with = "required_option")]
    range_element: Option<u32>,
}

/// Decodes an explicit nullable fact without accepting an omitted field.
///
/// - Complexity: The held type's deserialization time and space.
fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

/// Encodes callback-free value capabilities without defaulting missing facts.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireCapabilities {
    default_available: bool,
    cloneable: bool,
    comparable: bool,
    debuggable: bool,
}

/// Encodes an ordered overload, including receiver-first member operands.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireOperation {
    name: String,
    operands: Vec<WireShape>,
    result: WireShape,
}

/// Encodes the required fields and nominal result of a record constructor.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRecord {
    name: String,
    ty: u32,
    fields: Vec<(String, WireShape)>,
}

/// Encodes a named function value's nominal marker.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireFunction {
    name: String,
    marker: u32,
}

/// Encodes only complete owned shapes, never `Any` or runtime descriptors.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum WireShape {
    Leaf {
        id: u32,
    },
    Array {
        element: Box<WireShape>,
    },
    Tuple {
        elements: Vec<WireShape>,
    },
    Callable {
        parameters: Vec<WireShape>,
        result: Box<WireShape>,
    },
}

impl From<&CheckingType> for WireShape {
    /// Copies a shared shape into its explicitly tagged transport representation.
    ///
    /// - Complexity: O(n) time and result space for n shape nodes.
    fn from(shape: &CheckingType) -> Self {
        match shape {
            CheckingType::Leaf(id) => Self::Leaf { id: *id },
            CheckingType::Array(element) => Self::Array {
                element: Box::new(Self::from(element.as_ref())),
            },
            CheckingType::Tuple(elements) => Self::Tuple {
                elements: elements.iter().map(Self::from).collect(),
            },
            CheckingType::Callable(parameters, result) => Self::Callable {
                parameters: parameters.iter().map(Self::from).collect(),
                result: Box::new(Self::from(result.as_ref())),
            },
        }
    }
}

impl From<WireShape> for CheckingType {
    /// Transfers a transport shape to the shared validator without assigning runtime identity.
    ///
    /// - Complexity: O(n) time and result space for n shape nodes.
    fn from(shape: WireShape) -> Self {
        match shape {
            WireShape::Leaf { id } => Self::Leaf(id),
            WireShape::Array { element } => Self::Array(Box::new(Self::from(*element))),
            WireShape::Tuple { elements } => {
                Self::Tuple(elements.into_iter().map(Self::from).collect())
            }
            WireShape::Callable { parameters, result } => Self::Callable(
                parameters.into_iter().map(Self::from).collect(),
                Box::new(Self::from(*result)),
            ),
        }
    }
}

impl From<&CheckingDescription> for WireEnvironment {
    /// Copies shared facts into an independently owned wire document.
    ///
    /// - Complexity: O(n) time and space for description size n.
    fn from(description: &CheckingDescription) -> Self {
        Self {
            builtin_contract: description.builtin_contract,
            types: description
                .types
                .iter()
                .map(|leaf| WireLeaf {
                    id: leaf.id,
                    name: leaf.name.clone(),
                    aliases: leaf.aliases.clone(),
                    primitive: leaf.primitive.clone(),
                    capabilities: WireCapabilities {
                        default_available: leaf.capabilities.default_available,
                        cloneable: leaf.capabilities.cloneable,
                        comparable: leaf.capabilities.comparable,
                        debuggable: leaf.capabilities.debuggable,
                    },
                    range_element: leaf.range_element,
                })
                .collect(),
            operations: description
                .operations
                .iter()
                .map(|operation| WireOperation {
                    name: operation.name.clone(),
                    operands: operation.operands.iter().map(WireShape::from).collect(),
                    result: WireShape::from(&operation.result),
                })
                .collect(),
            records: description
                .records
                .iter()
                .map(|record| WireRecord {
                    name: record.name.clone(),
                    ty: record.ty,
                    fields: record
                        .fields
                        .iter()
                        .map(|(name, shape)| (name.clone(), WireShape::from(shape)))
                        .collect(),
                })
                .collect(),
            functions: description
                .functions
                .iter()
                .map(|function| WireFunction {
                    name: function.name.clone(),
                    marker: function.marker,
                })
                .collect(),
            type_functions: description
                .type_functions
                .iter()
                .map(|signature| WireTypeFunction {
                    name: signature.name.clone(),
                    arguments: signature.arguments.iter().map(WireShape::from).collect(),
                    result: WireShape::from(&signature.result),
                })
                .collect(),
        }
    }
}

impl From<WireEnvironment> for CheckingDescription {
    /// Transfers all wire facts to the single shared description validator.
    ///
    /// - Complexity: O(n) time and space for description size n.
    fn from(wire: WireEnvironment) -> Self {
        Self {
            builtin_contract: wire.builtin_contract,
            types: wire
                .types
                .into_iter()
                .map(|leaf| TypeDescription {
                    id: leaf.id,
                    name: leaf.name,
                    aliases: leaf.aliases,
                    primitive: leaf.primitive,
                    capabilities: Capabilities {
                        default_available: leaf.capabilities.default_available,
                        cloneable: leaf.capabilities.cloneable,
                        comparable: leaf.capabilities.comparable,
                        debuggable: leaf.capabilities.debuggable,
                    },
                    range_element: leaf.range_element,
                })
                .collect(),
            operations: wire
                .operations
                .into_iter()
                .map(|operation| OperationDescription {
                    name: operation.name,
                    operands: operation
                        .operands
                        .into_iter()
                        .map(CheckingType::from)
                        .collect(),
                    result: operation.result.into(),
                })
                .collect(),
            records: wire
                .records
                .into_iter()
                .map(|record| RecordDescription {
                    name: record.name,
                    ty: record.ty,
                    fields: record
                        .fields
                        .into_iter()
                        .map(|(name, shape)| (name, shape.into()))
                        .collect(),
                })
                .collect(),
            functions: wire
                .functions
                .into_iter()
                .map(|function| FunctionDescription {
                    name: function.name,
                    marker: function.marker,
                })
                .collect(),
            type_functions: wire
                .type_functions
                .into_iter()
                .map(|signature| TypeFunctionDescription {
                    name: signature.name,
                    arguments: signature
                        .arguments
                        .into_iter()
                        .map(CheckingType::from)
                        .collect(),
                    result: signature.result.into(),
                })
                .collect(),
        }
    }
}
