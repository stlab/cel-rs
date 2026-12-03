//! Checks Adam syntax with a callback-free CEL environment.
//!
//! ```
//! use adam_lang::{AdamAstParser, TypeRegistry, checking_environment, check_sheet_with_environment};
//! use cel_parser::checking::MetadataAvailability;
//! let environment = checking_environment(&TypeRegistry::new(), &cel_parser::OpLookup::new())?;
//! let sheet = AdamAstParser::new().parse_str("sheet app { cell x: i32; }")?;
//! let report = check_sheet_with_environment(&sheet, &environment, MetadataAvailability::Complete);
//! assert!(report.diagnostics.is_empty() && report.incomplete.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod metadata;

use crate::{TypeRegistry, ast};
use cel_parser::{
    OpLookup,
    checking::{
        CheckingBuilder, CheckingEnvironment, CheckingReport, HostTypeBinding,
        MetadataAvailability, MetadataError,
    },
};

/// Projects the effective runtime registrations without invoking application callbacks.
///
/// # Errors
/// Rejects callback-only scopes and registrations without complete checking metadata.
///
/// - Complexity: Registry projection and [`CheckingBuilder::register_lookup`] costs.
///
/// # Examples
/// See the [module example](self).
pub fn checking_environment(
    types: &TypeRegistry,
    lookup: &OpLookup,
) -> Result<CheckingEnvironment, MetadataError> {
    checking_environment_with_binding(types, lookup).map(|(environment, _)| environment)
}

/// Projects the effective registrations together with an explicit native catalog binding.
///
/// The binding is host-only data and never enters serialized metadata.
/// # Errors
/// Rejects unsupported scopes and incomplete registrations.
/// - Complexity: Environment projection and catalog finalization.
///
/// # Examples
/// ```
/// let (_, binding) = adam_lang::checking_environment_with_binding(
///     &adam_lang::TypeRegistry::new(), &cel_parser::OpLookup::new()).unwrap();
/// let mut modules = adam_lang::ModuleSet::new();
/// modules.set_native_binding(binding);
/// ```
pub fn checking_environment_with_binding(
    types: &TypeRegistry,
    lookup: &OpLookup,
) -> Result<(CheckingEnvironment, HostTypeBinding), MetadataError> {
    let mut builder = CheckingBuilder::new();
    types.register_checking_types(&mut builder)?;
    builder.register_lookup(lookup)?;
    builder.finish_with_host_binding()
}

/// Checks every authored body and guard dependency without lowering executable code.
///
/// Missing host facts are reported in `incomplete` when metadata is unavailable.
/// Match-key value comparisons and whole-graph solvability remain runtime checks.
/// Recovered syntax errors remain the parser's responsibility.
///
/// - Complexity: The symbolic module check's expression, specialization and graph costs.
///
/// # Examples
/// See the [module example](self).
pub fn check_sheet_with_environment(
    sheet: &ast::Sheet,
    environment: &CheckingEnvironment,
    availability: MetadataAvailability,
) -> CheckingReport<()> {
    crate::module::checking::check_single(sheet, environment, availability)
}
