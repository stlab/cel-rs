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
        CheckingBuilder, CheckingEnvironment, CheckingReport, CheckingType, HostTypeBinding,
        MetadataAvailability, MetadataError,
    },
};

/// Owns CEL checking facts and explicit Adam-registered storage leaves.
///
/// Membership IDs belong to the inner CEL catalog, are unique, and are sorted.
/// CEL capabilities and type-function results never imply Adam membership.
///
/// # Examples
/// ```
/// let environment = adam_lang::checking_environment(
///     &adam_lang::TypeRegistry::new(), &cel_parser::OpLookup::new()).unwrap();
/// assert!(environment.cel().resolve_type("i32").is_some());
/// assert!(!environment.cell_types().is_empty());
/// ```
pub struct AdamCheckingEnvironment {
    cel: CheckingEnvironment,
    cell_types: Vec<u32>,
}

impl AdamCheckingEnvironment {
    /// Owns the catalog and sorts explicitly supplied Adam leaf membership.
    ///
    /// # Errors
    /// Rejects duplicate IDs and IDs absent from the CEL catalog.
    ///
    /// - Complexity: Expected O(n + m log(m + 1)) time and O(n + m) space for
    ///   n catalog leaves and m membership IDs, including owned membership storage.
    ///
    /// # Examples
    /// ```
    /// use adam_lang::checking::AdamCheckingEnvironment;
    /// let cel = cel_parser::checking::CheckingBuilder::new().finish().unwrap();
    /// let environment = AdamCheckingEnvironment::from_parts(cel, vec![]).unwrap();
    /// assert!(environment.cell_types().is_empty());
    /// ```
    pub fn from_parts(
        cel: CheckingEnvironment,
        mut cell_types: Vec<u32>,
    ) -> Result<Self, MetadataError> {
        cell_types.sort_unstable();
        if cell_types.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(MetadataError(
                "cellTypes: duplicate Adam storage leaf ID".into(),
            ));
        }
        let known: std::collections::HashSet<_> =
            cel.description().types.iter().map(|leaf| leaf.id).collect();
        if let Some(id) = cell_types.iter().find(|id| !known.contains(id)) {
            return Err(MetadataError(format!(
                "cellTypes: unknown Adam storage leaf ID {id}"
            )));
        }
        Ok(Self { cel, cell_types })
    }

    /// Borrows the CEL catalog used by expression checks and native bindings.
    ///
    /// # Examples
    /// See the [type example](Self).
    pub fn cel(&self) -> &CheckingEnvironment {
        &self.cel
    }

    /// Borrows the sorted, explicitly registered Adam leaf IDs.
    ///
    /// # Examples
    /// See the [type example](Self).
    pub fn cell_types(&self) -> &[u32] {
        &self.cell_types
    }

    /// Tests membership of a leaf owned by this catalog.
    ///
    /// - Complexity: O(log(n + 1)) for n membership IDs.
    pub(crate) fn contains_leaf(&self, ty: &cel_parser::Ty) -> bool {
        matches!(self.cel.type_reference(ty), Some(CheckingType::Leaf(id))
            if self.cell_types.binary_search(&id).is_ok())
    }

    /// Visits every known unregistered leaf, including callable parameters and results.
    ///
    /// Unknown leaves do not suppress visits to independently known siblings.
    /// - Complexity: O(t log(n + 1)) time and O(d) traversal space for t shape nodes,
    ///   n registered leaves, and shape depth d, excluding visitor costs.
    pub(crate) fn visit_unregistered_leaves(
        &self,
        ty: &cel_parser::Ty,
        visit: &mut impl FnMut(&cel_parser::Ty),
    ) {
        use cel_parser::Ty;
        match ty {
            Ty::Any => {}
            Ty::Tuple(elements) => {
                for element in elements {
                    self.visit_unregistered_leaves(element, visit);
                }
            }
            Ty::Array(element) => self.visit_unregistered_leaves(element, visit),
            Ty::Callable(parameters, result) => {
                for parameter in parameters {
                    self.visit_unregistered_leaves(parameter, visit);
                }
                self.visit_unregistered_leaves(result, visit);
            }
            leaf if !self.contains_leaf(leaf) => visit(leaf),
            _ => {}
        }
    }
}

/// Projects the effective runtime registrations without invoking application callbacks.
///
/// # Errors
/// Rejects callback-only scopes and registrations without complete checking metadata.
///
/// - Complexity: [`checking_environment_with_binding`] projection costs.
///
/// # Examples
/// See the [module example](self).
pub fn checking_environment(
    types: &TypeRegistry,
    lookup: &OpLookup,
) -> Result<AdamCheckingEnvironment, MetadataError> {
    checking_environment_with_binding(types, lookup).map(|(environment, _)| environment)
}

/// Projects the effective registrations together with an explicit native catalog binding.
///
/// The binding is host-only data and never enters serialized metadata.
/// # Errors
/// Rejects unsupported scopes and incomplete registrations.
/// - Complexity: Registry projection and catalog finalization plus expected
///   O(n + m log(m + 1)) time and O(n + m) space for n catalog leaves and
///   m Adam registrations.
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
) -> Result<(AdamCheckingEnvironment, HostTypeBinding), MetadataError> {
    let mut builder = CheckingBuilder::new();
    types.register_checking_types(&mut builder)?;
    builder.register_lookup(lookup)?;
    let (cel, binding) = builder.finish_with_host_binding()?;
    let cell_types = types
        .cell_type_ids()
        .map(|id| {
            let ty = binding.resolve(&cel, id).ok_or_else(|| {
                MetadataError("Adam registration has no CEL catalog binding".into())
            })?;
            match cel.type_reference(&ty) {
                Some(CheckingType::Leaf(id)) => Ok(id),
                _ => Err(MetadataError(
                    "Adam registration is not a catalog leaf".into(),
                )),
            }
        })
        .collect::<Result<_, _>>()?;
    Ok((
        AdamCheckingEnvironment::from_parts(cel, cell_types)?,
        binding,
    ))
}

/// Checks every authored body and guard dependency without lowering executable code.
///
/// Missing host facts are reported in `incomplete` when metadata is unavailable.
/// Every known leaf in a stored array, tuple, or callable shape requires explicit
/// Adam membership. Missing membership is definite only with complete metadata;
/// it does not suppress independent type or capability errors.
/// Match-key value comparisons and whole-graph solvability remain runtime checks.
/// Recovered syntax errors remain the parser's responsibility.
///
/// - Complexity: The symbolic module check's expression, specialization and graph costs.
///
/// # Examples
/// See the [module example](self).
pub fn check_sheet_with_environment(
    sheet: &ast::Sheet,
    environment: &AdamCheckingEnvironment,
    availability: MetadataAvailability,
) -> CheckingReport<()> {
    crate::module::checking::check_single(sheet, environment, availability)
}
