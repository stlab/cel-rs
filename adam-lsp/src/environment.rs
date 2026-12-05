//! Owns the callback-free checking environment for an entire editor session.
//!
//! The client supplies saved metadata text, never an executable or a filesystem
//! request. An imported environment replaces the bundled optional libraries.
//!
//! ```
//! let state = adam_lsp::environment::CheckingEnvironmentState::default();
//! ```

use adam_lang::{
    AdamCheckingEnvironment, TypeRegistry,
    checking::metadata::{EnvironmentIdentity, import_checking_metadata},
    checking_environment,
};
use cel_parser::checking::MetadataAvailability;
use serde_json::Value;

/// Owns one effective environment and any visible import/configuration failure.
///
/// Failed imports discard the authoritative environment. Builtin-only checking
/// continues independently sound checks with unavailable application metadata;
/// callers also publish the failure and incomplete status on every source owner.
///
/// # Examples
/// See the [module example](self).
pub struct CheckingEnvironmentState {
    /// Contains the only semantic catalog used by registered and open sources.
    pub(crate) environment: AdamCheckingEnvironment,
    /// Distinguishes authoritative imports from unavailable application facts.
    pub(crate) availability: MetadataAvailability,
    /// Retains an actionable failure until a valid complete snapshot replaces it.
    pub(crate) error: Option<String>,
}

impl Default for CheckingEnvironmentState {
    /// Creates bundled standard/Euclid checking with unavailable application metadata.
    ///
    /// - Complexity: O(s²) for s bundled operation signatures.
    fn default() -> Self {
        let mut types = TypeRegistry::new();
        cel_euclid::register_adam_types(&mut types)
            .expect("bundled geometry type names do not conflict");
        let mut lookup = cel_parser::OpLookup::new();
        cel_std::install(&mut lookup);
        cel_euclid::install(&mut lookup);
        Self {
            environment: checking_environment(&types, &lookup)
                .expect("bundled registrations have complete checking metadata"),
            availability: MetadataAvailability::Unavailable,
            error: None,
        }
    }
}

impl CheckingEnvironmentState {
    /// Imports a validated channel choice or records its failure without stale certification.
    ///
    /// Absent choices select bundled checking only during initialization.
    /// - Complexity: metadata import or bundled projection costs, plus O(n) error bytes.
    pub(crate) fn from_options(options: &Value) -> Self {
        let imported = (|| {
            if let Some(error) = options.get("checkingEnvironmentError") {
                return Err(format!("checking environment load failed: {error}"));
            }
            let Some(snapshot) = options.get("checkingEnvironment").filter(|v| !v.is_null()) else {
                return Ok(None);
            };
            Self::validate_fields(snapshot, &["uri", "text", "expected"])?;
            let uri = Self::field(snapshot, "uri")?;
            let parsed: lsp_types::Uri = uri.parse().map_err(|error| {
                format!(
                    "checkingEnvironment.uri is invalid: {error}; correct adam-lang.environment"
                )
            })?;
            if parsed.scheme().is_none() {
                return Err(
                    "checkingEnvironment.uri must be absolute; correct adam-lang.environment"
                        .into(),
                );
            }
            let expected = snapshot.get("expected").ok_or(
                "checkingEnvironment requires expected application/revision; correct adam-lang.environment")?;
            Self::validate_fields(expected, &["application", "revision"])?;
            let identity = EnvironmentIdentity {
                application: Self::field(expected, "application")?.into(),
                revision: Self::field(expected, "revision")?.into(),
            };
            import_checking_metadata(Self::field(snapshot, "text")?, &identity)
                .map(Some)
                .map_err(|error| error.to_string())
        })();
        match imported {
            Ok(Some(environment)) => Self {
                environment,
                availability: MetadataAvailability::Complete,
                error: None,
            },
            Ok(None) => Self::default(),
            Err(error) => {
                let owner = options
                    .get("checkingEnvironment")
                    .and_then(|snapshot| snapshot.get("uri"))
                    .and_then(Value::as_str);
                Self::failed(match owner {
                    Some(uri) => format!("checking environment {uri}: {error}"),
                    None => error,
                })
            }
        }
    }

    /// Borrows a required wire string or identifies the invalid configuration field.
    ///
    /// - Complexity: O(n) failure message bytes.
    /// # Errors
    /// Rejects absent or nonstring fields.
    fn field<'a>(object: &'a Value, name: &str) -> Result<&'a str, String> {
        object.get(name).and_then(Value::as_str).ok_or_else(|| {
            format!("checkingEnvironment requires string `{name}`; correct adam-lang.environment")
        })
    }

    /// Rejects unknown fields and nonobjects at a metadata wire boundary.
    ///
    /// - Complexity: O(nk) field comparisons for n keys and k allowed keys.
    /// # Errors
    /// Rejects fields outside the supplied wire schema.
    fn validate_fields(object: &Value, allowed: &[&str]) -> Result<(), String> {
        if object
            .as_object()
            .is_none_or(|fields| fields.keys().any(|key| !allowed.contains(&key.as_str())))
        {
            return Err("checkingEnvironment has invalid fields; supply uri, text and expected application/revision".into());
        }
        Ok(())
    }

    /// Creates a failed state using only independently known builtin facts.
    ///
    /// Optional library facts cannot be assumed for an unavailable application.
    /// - Complexity: builtin projection costs plus retained error bytes.
    pub(crate) fn failed(error: String) -> Self {
        Self {
            environment: checking_environment(&TypeRegistry::new(), &cel_parser::OpLookup::new())
                .expect("builtin checking metadata is complete"),
            availability: MetadataAvailability::Unavailable,
            error: Some(error),
        }
    }
}

/// Validates exclusive source/environment channels before mutating session ownership.
///
/// Initialization alone permits absent choices. Error channels require nonempty strings.
/// - Complexity: O(n) inspected error bytes, O(1) auxiliary space.
/// # Errors
/// Rejects nonobjects, partial refreshes, conflicting channels and malformed error channels.
pub(crate) fn validate_choices(options: &Value, initialization: bool) -> Result<(), String> {
    if initialization && options.is_null() {
        return Ok(());
    }
    if !options.is_object() {
        return Err("configuration snapshot must be an object; supply moduleSources and checkingEnvironment choices".into());
    }
    for (success, failure) in [
        ("moduleSources", "moduleSourcesError"),
        ("checkingEnvironment", "checkingEnvironmentError"),
    ] {
        match (options.get(success), options.get(failure)) {
            (Some(_), Some(_)) => {
                return Err(format!("supply exactly one of {success} or {failure}"));
            }
            (None, None) if !initialization => {
                return Err(format!("complete refresh requires {success} or {failure}"));
            }
            (_, Some(error)) if error.as_str().is_none_or(|s| s.trim().is_empty()) => {
                return Err(format!("{failure} must be a nonempty error string"));
            }
            _ => {}
        }
    }
    Ok(())
}
