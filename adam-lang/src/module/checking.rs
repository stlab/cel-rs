//! Checks symbolic Adam definitions using only CEL type facts and dependency edges.
//!
//! The public entry points accept an immutable catalog; no executable expression
//! compiler, live sheet, or application callback participates in this pass.

use super::*;
use crate::TypeRegistry;
use crate::checking::{AdamCheckingEnvironment, checking_environment_with_binding};
use cel_parser::{
    Expr, ExprSpan, OpLookup, ParseError, Ty,
    checking::{CheckingReport, MetadataAvailability, check_expr_with_environment},
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashMap, HashSet},
};

mod structure;

/// Retains definite failures separately from checks requiring unavailable metadata.
///
/// # Examples
/// See [`check_module_with_environment`].
#[derive(Default)]
pub struct ModuleCheckingReport {
    /// Definite source and structural errors.
    pub diagnostics: Vec<ModuleDiagnostic>,
    /// Checks blocked by missing metadata or failed prerequisites.
    pub incomplete: Vec<ModuleDiagnostic>,
}

/// Projects runtime registrations and checks all supplied definitions without callbacks.
///
/// Projection failures are explicit diagnostics. Match-key comparisons and
/// whole-graph solvability remain runtime checks.
///
/// - Complexity: Environment projection plus [`check_module_with_environment`].
///
/// # Examples
/// ```
/// let mut modules = adam_lang::ModuleSet::new();
/// let path = "app".parse().unwrap();
/// modules.insert_source(path, "app.adm2", "sheet app {}").unwrap();
/// assert!(adam_lang::check_module(&"app".parse().unwrap(), &modules,
///     &adam_lang::TypeRegistry::new(), &cel_parser::OpLookup::new()).is_empty());
/// ```
pub fn check_module(
    module: &ModulePath,
    modules: &ModuleSet,
    types: &TypeRegistry,
    lookup: &OpLookup,
) -> Vec<ModuleDiagnostic> {
    match checking_environment_with_binding(types, lookup) {
        Ok((environment, binding)) => {
            let report = check_bound_module(
                module,
                modules,
                &environment,
                MetadataAvailability::Complete,
                Some(&binding),
            );
            report
                .diagnostics
                .into_iter()
                .chain(report.incomplete)
                .collect()
        }
        Err(error) => {
            let mut errors = vec![crate::composition::diagnostic(error)];
            if let Ok((environment, binding)) =
                checking_environment_with_binding(types, &OpLookup::new())
            {
                let report = check_bound_module(
                    module,
                    modules,
                    &environment,
                    MetadataAvailability::Unavailable,
                    Some(&binding),
                );
                errors.extend(report.diagnostics);
                errors.extend(report.incomplete);
            }
            errors
        }
    }
}

/// Checks every registered definition and composed root with a data-only environment.
///
/// Definitions use the resolver's dependency postorder and ordinary source-mask
/// policy. Every branch contributes structure, including inactive/default branches.
/// Match-key value comparisons and whole-graph solvability remain runtime checks.
/// Labels retain genuine source and invocation ownership independently of `modules`.
///
/// Equivalent component uses share structural facts. Diagnostics retain deduplicated
/// authored labels and a deterministic representative invocation chain, not one
/// copy per expanded occurrence or an expanded graph's shortest explanation.
///
/// - Complexity: Expression checking plus expected O(B(V + E) + B² + N + A)
///   time per distinct reachable definition/formal-source specialization, where B
///   counts formals plus one write entry, V and E count compact local vertices and
///   edges (including direct child summaries), N body nodes and authored method/guard
///   endpoints, and A direct argument endpoints. Retains O(BV + B² + E + N + A)
///   storage per specialization plus diagnostic output. Materializing each diagnostic
///   visits its shared witnesses once. Distinct source masks can be exponentially
///   numerous; repeated equivalent uses do not expand occurrences. Construction
///   and witness traversal are iterative.
///
/// # Examples
/// ```
/// use adam_lang::*;
/// use cel_parser::checking::MetadataAvailability;
/// let mut modules = ModuleSet::new();
/// let path = "app".parse().unwrap();
/// modules.insert_source(path, "app.adm2", "sheet app { cell x: i32; }").unwrap();
/// let environment = checking_environment(&TypeRegistry::new(), &cel_parser::OpLookup::new()).unwrap();
/// let report = check_module_with_environment(&"app".parse().unwrap(), &modules,
///     &environment, MetadataAvailability::Complete);
/// assert!(report.diagnostics.is_empty() && report.incomplete.is_empty());
/// ```
pub fn check_module_with_environment(
    module: &ModulePath,
    modules: &ModuleSet,
    environment: &AdamCheckingEnvironment,
    availability: MetadataAvailability,
) -> ModuleCheckingReport {
    check_bound_module(
        module,
        modules,
        environment,
        availability,
        modules.native_binding.as_ref(),
    )
}

/// Checks recovered source bodies without resolving or certifying component composition.
///
/// Retains every recovered syntax error and independently decidable body error.
/// Imports and component uses remain unresolved; the report always marks composition
/// incomplete. Every label retains the supplied immutable source owner. No runtime
/// lowering, value construction, or host callback participates in checking.
///
/// - Complexity: Module parsing plus expression checking and compact local graph
///   validation as specified by [`check_module_with_environment`], plus retained
///   source diagnostics; no composed dependency expansion.
///
/// # Examples
/// ```
/// use adam_lang::{SourceMap, check_recovered_source_with_environment};
/// use cel_parser::checking::MetadataAvailability;
/// let source = SourceMap::new().insert("app.adm2",
///     "sheet app { cell x: i32 = true; cell y malformed; }");
/// let environment = adam_lang::checking_environment(
///     &adam_lang::TypeRegistry::new(), &cel_parser::OpLookup::new()).unwrap();
/// let report = check_recovered_source_with_environment(
///     &source, &environment, MetadataAvailability::Complete);
/// assert_eq!(report.diagnostics.len(), 2);
/// assert!(!report.incomplete.is_empty());
/// ```
pub fn check_recovered_source_with_environment(
    source: &SourceId,
    environment: &AdamCheckingEnvironment,
    availability: MetadataAvailability,
) -> ModuleCheckingReport {
    let mut report = ModuleCheckingReport {
        diagnostics: Vec::new(),
        incomplete: vec![source_error(
            source,
            SourceSpan::new(1, 0, 1, 0),
            "incomplete checking: source installation failed; component resolution and composed dependency checks are unavailable",
        )],
    };
    match AdamAstParser::new().parse_module_str(source.text()) {
        Ok(module) => {
            report
                .diagnostics
                .extend(module.errors.iter().map(|error| parse_error(source, error)));
            for item in &module.items {
                if let ast::ModuleItem::Sheet(sheet) = item {
                    let plan = check_unresolved_sheet(
                        sheet,
                        source,
                        environment,
                        availability,
                        &mut report,
                    );
                    validate_graph(0, &[plan], &mut report);
                }
            }
        }
        Err(error) => report.diagnostics.push(parse_error(source, &error)),
    }
    report
}

/// Checks one definition's independent bodies without guessing component bindings.
///
/// - Complexity: Annotation and expression checking plus symbolic local body storage.
fn check_unresolved_sheet<'a>(
    sheet: &'a ast::Sheet,
    owner: &SourceId,
    environment: &AdamCheckingEnvironment,
    availability: MetadataAvailability,
    report: &mut ModuleCheckingReport,
) -> Plan<'a> {
    let mut plan = Plan::new(label(owner, sheet.name_span, &sheet.name));
    let mut spans = Vec::new();
    let mut checker = Checker {
        environment,
        availability,
        owner,
        report,
        plan: &mut plan,
        spans: &mut spans,
        resolution_failed: true,
    };
    for formal in sheet.parameters.iter().flatten() {
        let ty = checker.annotation(&formal.type_name);
        checker.declare(&formal.name, ty, Kind::Parameter, formal.name_span);
    }
    for item in &sheet.items {
        checker.item(item, &[], &[], &mut 0);
    }
    plan
}

/// Checks parsed and explicitly bound native definitions with one symbolic backend.
///
/// - Complexity: As [`check_module_with_environment`].
fn check_bound_module(
    module: &ModulePath,
    modules: &ModuleSet,
    environment: &AdamCheckingEnvironment,
    availability: MetadataAvailability,
    binding: Option<&cel_parser::checking::HostTypeBinding>,
) -> ModuleCheckingReport {
    if !modules.indices.contains_key(module) {
        return ModuleCheckingReport {
            diagnostics: vec![crate::composition::diagnostic(format!(
                "unknown requested module `{module}`"
            ))],
            incomplete: Vec::new(),
        };
    }
    let resolved = match resolve::resolve(modules) {
        Ok(resolved) => resolved,
        Err(diagnostics) => {
            let mut report = ModuleCheckingReport {
                diagnostics,
                incomplete: vec![crate::composition::diagnostic(
                    "incomplete checking: component resolution failed; composed dependency checks are unavailable",
                )],
            };
            for entry in &modules.entries {
                for definition in &entry.definitions {
                    if let DefinitionBody::Parsed { sheet, .. } = &definition.body {
                        let owner = entry.source.as_ref().expect("parsed source");
                        let plan = check_unresolved_sheet(
                            sheet,
                            owner,
                            environment,
                            availability,
                            &mut report,
                        );
                        validate_graph(0, &[plan], &mut report);
                    } else if let DefinitionBody::Native(template) = &definition.body {
                        let mut plans = vec![Plan::new(definition.label().clone())];
                        append_native_plans(
                            0,
                            template,
                            &mut plans,
                            environment,
                            binding,
                            availability,
                            &mut report,
                        );
                        validate_plans(&mut plans, &mut report);
                    }
                }
            }
            return report;
        }
    };
    let mut report = ModuleCheckingReport::default();
    let mut spans = Vec::new();
    let mut plans: Vec<_> = resolved
        .definitions
        .iter()
        .map(|&(module, local)| {
            let definition = &modules.entries[module].definitions[local];
            let mut plan = Plan::new(definition.label().clone());
            match &definition.body {
                DefinitionBody::Parsed { sheet, .. } => {
                    let owner = modules.entries[module]
                        .source
                        .as_ref()
                        .expect("parsed source");
                    let mut checker = Checker {
                        environment,
                        availability,
                        owner,
                        report: &mut report,
                        plan: &mut plan,
                        spans: &mut spans,
                        resolution_failed: false,
                    };
                    for formal in sheet.parameters.iter().flatten() {
                        let ty = checker.annotation(&formal.type_name);
                        checker.declare(&formal.name, ty, Kind::Parameter, formal.name_span);
                    }
                    plan.formals = plan.cells.len();
                }
                DefinitionBody::Native(_) => {}
            }
            plan
        })
        .collect();
    for (id, &(module, local)) in resolved.definitions.iter().enumerate() {
        if let DefinitionBody::Native(template) = &modules.entries[module].definitions[local].body {
            append_native_plans(
                id,
                template,
                &mut plans,
                environment,
                binding,
                availability,
                &mut report,
            );
        }
    }
    for &id in &resolved.order {
        let (module, local) = resolved.definitions[id];
        if let DefinitionBody::Parsed { sheet, .. } =
            &modules.entries[module].definitions[local].body
        {
            let owner = modules.entries[module]
                .source
                .as_ref()
                .expect("parsed source");
            let site = plans[id].label.clone();
            let mut plan = std::mem::replace(&mut plans[id], Plan::new(site));
            let mut checker = Checker {
                environment,
                availability,
                owner,
                report: &mut report,
                plan: &mut plan,
                spans: &mut spans,
                resolution_failed: false,
            };
            let mut edge = 0;
            for item in &sheet.items {
                checker.item(item, &plans, &resolved.edges[id], &mut edge);
            }
            plans[id] = plan;
        }
    }
    validate_plans(&mut plans, &mut report);
    report
}

/// Checks every definition through one cache of source-specialized structural summaries.
///
/// - Complexity: As [`check_module_with_environment`].
fn validate_plans(plans: &mut [Plan<'_>], report: &mut ModuleCheckingReport) {
    let order = plan_order(plans);
    structure::validate(plans, order.into_iter().rev(), report);
}

/// Checks a standalone AST with the same symbolic body and graph checker.
///
/// - Complexity: Expression checking plus compact dependency projection as in
///   [`check_module_with_environment`].
pub(crate) fn check_single(
    sheet: &ast::Sheet,
    environment: &AdamCheckingEnvironment,
    availability: MetadataAvailability,
) -> CheckingReport<()> {
    let owner = SourceMap::new().insert("<sheet>", "");
    let mut report = ModuleCheckingReport::default();
    let mut plan = Plan::new(label(&owner, sheet.name_span, "sheet"));
    let mut spans = Vec::new();
    let mut checker = Checker {
        environment,
        availability,
        owner: &owner,
        report: &mut report,
        plan: &mut plan,
        spans: &mut spans,
        resolution_failed: false,
    };
    if sheet.parameters.is_some() {
        checker.error(
            "parameterized definitions require module lowering",
            sheet.name_span,
        );
    }
    for item in &sheet.items {
        checker.item(item, &[], &[], &mut 0);
    }
    validate_graph(0, &[plan], &mut report);
    CheckingReport {
        value: (),
        diagnostics: report
            .diagnostics
            .into_iter()
            .map(|error| single_error(error, &spans))
            .collect(),
        incomplete: report
            .incomplete
            .into_iter()
            .map(|error| single_error(error, &spans))
            .collect(),
    }
}

/// Converts symbolic labels to a standalone expression diagnostic without losing ranges.
///
/// - Complexity: O(s + l + b) retained spans s, labels l and message bytes b.
fn single_error(error: ModuleDiagnostic, spans: &[(SourceSpan, ExprSpan)]) -> ParseError {
    let mut sites = error.labels.iter().filter_map(|label| {
        label
            .location
            .as_ref()
            .map(|location| (location, &label.label))
    });
    let Some((primary, _)) = sites.next() else {
        return ParseError::new(error.message, proc_macro2::Span::call_site());
    };
    let span = spans
        .iter()
        .find(|(source, _)| *source == primary.span)
        .map(|(_, span)| *span)
        .unwrap_or(ExprSpan {
            start: proc_macro2::Span::call_site(),
            end: proc_macro2::Span::call_site(),
        });
    ParseError::new_range(error.message, span.start, span.end).with_secondary(
        sites
            .map(|(site, label)| cel_parser::SpanLabel {
                span: site.span,
                label: label.clone(),
            })
            .collect(),
    )
}

/// Distinguishes fixed sources, writable cells, output cells, and bound parameters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Parameter,
    Cell,
    Source,
    Out,
}

/// Retains a symbolic cell's complete type and declaration provenance.
struct Cell<'a> {
    name: Cow<'a, str>,
    ty: Ty,
    kind: Kind,
    label: SourceLabel,
}

/// Retains authored edges and source-specialization boundaries without values.
enum Body {
    Relationship {
        methods: Vec<Method>,
        label: SourceLabel,
    },
    Filter {
        cell: usize,
        inputs: Vec<usize>,
        label: SourceLabel,
    },
    Conditional {
        inputs: Vec<usize>,
        body: Vec<Body>,
        label: SourceLabel,
    },
    Use {
        target: usize,
        bindings: Vec<usize>,
        label: SourceLabel,
    },
}

/// Retains one authored method's reads, writes, and owning range.
struct Method {
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    label: SourceLabel,
}

/// Owns one checked definition's local symbolic namespace.
struct Plan<'a> {
    cells: Vec<Cell<'a>>,
    names: HashMap<Cow<'a, str>, usize>,
    formals: usize,
    body: Vec<Body>,
    label: SourceLabel,
    ineligible: Option<SourceLabel>,
    blocked: bool,
}

impl Plan<'_> {
    /// Creates an empty definition namespace at its owning site.
    fn new(label: SourceLabel) -> Self {
        Self {
            cells: Vec::new(),
            names: HashMap::new(),
            formals: 0,
            body: Vec::new(),
            label,
            ineligible: None,
            blocked: false,
        }
    }
}

/// Borrows the catalog and accumulates independent body diagnostics and symbolic edges.
struct Checker<'a, 'b> {
    environment: &'b AdamCheckingEnvironment,
    availability: MetadataAvailability,
    owner: &'b SourceId,
    report: &'b mut ModuleCheckingReport,
    plan: &'b mut Plan<'a>,
    spans: &'b mut Vec<(SourceSpan, ExprSpan)>,
    resolution_failed: bool,
}

impl<'a> Checker<'a, '_> {
    /// Records a definite authored error while leaving independent bodies checkable.
    ///
    /// - Complexity: O(b) message bytes.
    fn error(&mut self, message: impl Into<String>, span: ExprSpan) {
        self.spans.push((
            SourceSpan::from_proc_macro2_range(span.start, span.end),
            span,
        ));
        self.report.diagnostics.push(ModuleDiagnostic {
            message: message.into(),
            labels: vec![label(self.owner, span, "declaration")],
            cause: None,
        });
    }

    /// Resolves an annotation through the shared CEL checker and availability policy.
    ///
    /// - Complexity: CEL annotation resolution and error projection.
    fn annotation(&mut self, annotation: &ast::TypeExpr) -> Ty {
        let result = self
            .environment
            .cel()
            .check_annotation(annotation, self.availability);
        self.extend(result.diagnostics, result.incomplete);
        result.value
    }

    /// Projects expression findings to genuine source ownership.
    ///
    /// - Complexity: O(e + b) errors and label/message bytes.
    fn extend(&mut self, errors: Vec<ParseError>, incomplete: Vec<ParseError>) {
        for error in errors.iter().chain(&incomplete) {
            let span = ExprSpan {
                start: error.span(),
                end: error.end_span().unwrap_or(error.span()),
            };
            self.spans.push((
                SourceSpan::from_proc_macro2_range(span.start, span.end),
                span,
            ));
        }
        if !incomplete.is_empty() {
            self.plan.blocked = true;
        }
        self.report
            .diagnostics
            .extend(errors.iter().map(|error| parse_error(self.owner, error)));
        self.report.incomplete.extend(
            incomplete
                .iter()
                .map(|error| parse_error(self.owner, error)),
        );
    }

    /// Checks an expression and collects only references resolved by CEL's lexical rules.
    ///
    /// - Complexity: CEL checking plus O(r²) first-use deduplication for r references.
    fn expression(
        &mut self,
        syntax: &Expr,
        capture: bool,
        candidate: Option<&Ty>,
    ) -> (Ty, Vec<usize>, bool) {
        let inputs = RefCell::new(Vec::new());
        let used = std::cell::Cell::new(false);
        let dependent = std::cell::Cell::new(false);
        let report = check_expr_with_environment(
            syntax,
            &|name| {
                if name == "_"
                    && let Some(ty) = candidate
                {
                    used.set(true);
                    return Some(ty.clone());
                }
                self.plan.names.get(name).map(|&id| {
                    if capture {
                        let mut inputs = inputs.borrow_mut();
                        if !inputs.contains(&id) {
                            inputs.push(id);
                        }
                    } else {
                        dependent.set(true);
                    }
                    self.plan.cells[id].ty.clone()
                })
            },
            self.environment.cel(),
            self.availability,
        );
        self.extend(report.diagnostics, report.incomplete);
        if dependent.get() {
            self.error("cell-dependent initializers are unsupported", syntax.span());
        }
        (report.value, inputs.into_inner(), used.get())
    }

    /// Registers a declaration unless its local name is already bound.
    ///
    /// - Complexity: Expected O(n + t log(m + 1) + b) time and O(t + b) space for
    ///   name bytes n, type nodes t, registered leaves m, and diagnostic bytes b.
    fn declare(&mut self, name: &'a str, ty: Ty, kind: Kind, span: ExprSpan) -> Option<usize> {
        self.spans.push((
            SourceSpan::from_proc_macro2_range(span.start, span.end),
            span,
        ));
        if self.plan.names.contains_key(name) {
            self.error(format!("duplicate cell `{name}`"), span);
            self.plan.blocked = true;
            return None;
        }
        self.storage_membership(&ty, span);
        self.capabilities(&ty, false, span);
        let id = self.plan.cells.len();
        self.plan.cells.push(Cell {
            name: Cow::Borrowed(name),
            ty,
            kind,
            label: label(self.owner, span, "cell declaration"),
        });
        self.plan.names.insert(Cow::Borrowed(name), id);
        Some(id)
    }

    /// Checks canonical cell capabilities and, where required, default availability.
    ///
    /// - Complexity: O(t) recursive type nodes, excluding name formatting.
    fn capabilities(&mut self, ty: &Ty, default: bool, span: ExprSpan) {
        let failure = match ty {
            Ty::Any => None,
            Ty::Tuple(elements) => {
                for element in elements {
                    self.capabilities(element, default, span);
                }
                None
            }
            Ty::Array(_) if default => None,
            Ty::Array(element) => {
                self.capabilities(element, false, span);
                None
            }
            Ty::Callable(..) => Some(if default {
                "callable has no default; provide an initializer `= ...`".into()
            } else {
                "Adam cell equality capability unavailable for callable".into()
            }),
            _ => self.environment.cel().capabilities(ty).and_then(|caps| {
                if !default
                    && let Err(capability) = crate::cell_value::validate_cell_capabilities(
                        caps.cloneable,
                        caps.comparable,
                    )
                {
                    Some(format!(
                        "Adam cell {capability} capability unavailable for `{}`",
                        ty.name()
                    ))
                } else if default && !caps.default_available {
                    Some(format!(
                        "type `{}` has no default; provide `= ...`",
                        ty.name()
                    ))
                } else {
                    None
                }
            }),
        };
        if let Some(message) = failure {
            self.error(message, span);
        }
    }

    /// Checks every known stored leaf without suppressing unresolved siblings.
    ///
    /// Unavailable membership produces incomplete findings rather than certification.
    /// - Complexity: O(t log(n + 1) + b) time and O(d + b) space for t shape nodes,
    ///   n registered leaves, depth d, and diagnostic bytes b.
    fn storage_membership(&mut self, ty: &Ty, span: ExprSpan) {
        self.environment.visit_unregistered_leaves(ty, &mut |leaf| {
            let message = format!("unregistered Adam cell storage type `{}`", leaf.name());
            if self.availability == MetadataAvailability::Complete {
                self.error(message, span);
            } else {
                self.plan.blocked = true;
                self.report.incomplete.push(ModuleDiagnostic {
                    message,
                    labels: vec![label(self.owner, span, "cell storage")],
                    cause: None,
                });
            }
        });
    }

    /// Reports incompatible known result shapes while ignoring unknown portions.
    ///
    /// - Complexity: O(t) compared/formatted type nodes.
    fn expect(&mut self, actual: &Ty, expected: &Ty, span: ExprSpan, context: &str) {
        if !actual.unifies_with(expected) {
            let detail = match (expected, actual) {
                (Ty::Tuple(expected), Ty::Tuple(actual)) if expected.len() != actual.len() => {
                    format!(
                        "tuple arity mismatch: expected {}, got {}",
                        expected.len(),
                        actual.len()
                    )
                }
                _ => format!(
                    "type mismatch: expected `{}`, got `{}`",
                    expected.name(),
                    actual.name()
                ),
            };
            self.error(format!("{context}: {detail}"), span);
        }
    }

    /// Checks independently typed result arms and tuple elements against their expected types.
    ///
    /// - Complexity: CEL checking of disjoint results plus compared type sizes;
    ///   O(b · d) suppression checks for b contextual branches and d diagnostics.
    fn expect_result(
        &mut self,
        syntax: &Expr,
        actual: &Ty,
        expected: &Ty,
        span: ExprSpan,
        context: &str,
        expression_start: usize,
    ) {
        if !matches!(syntax, Expr::If { .. } | Expr::Tuple { .. }) {
            self.expect(actual, expected, span, context);
            return;
        }
        let before = self.report.diagnostics.len();
        let mut pending = vec![(syntax, expected)];
        let mut contextual_branches = Vec::new();
        while let Some((branch, expected)) = pending.pop() {
            if let Expr::If {
                then_branch,
                else_branch,
                ..
            } = branch
            {
                if let Some(otherwise) = else_branch.as_deref() {
                    let span = branch.span();
                    contextual_branches
                        .push(SourceSpan::from_proc_macro2_range(span.start, span.end));
                    pending.push((otherwise, expected));
                }
                pending.push((then_branch, expected));
                continue;
            }
            if let (Expr::Tuple { elements, .. }, Ty::Tuple(types)) = (branch, expected)
                && elements.len() == types.len()
            {
                pending.extend(elements.iter().zip(types).rev());
                continue;
            }
            let result = check_expr_with_environment(
                branch,
                &|name| {
                    self.plan
                        .names
                        .get(name)
                        .map(|id| self.plan.cells[*id].ty.clone())
                },
                self.environment.cel(),
                self.availability,
            );
            self.expect(&result.value, expected, branch.span(), context);
        }
        if self.report.diagnostics.len() != before {
            let mut findings = self.report.diagnostics.split_off(expression_start);
            findings.retain(|finding| {
                finding.message != "if branch type mismatch"
                    || !finding.labels.iter().any(|label| {
                        label
                            .location
                            .as_ref()
                            .is_some_and(|location| contextual_branches.contains(&location.span))
                    })
            });
            self.report.diagnostics.extend(findings);
        }
    }

    /// Resolves a cell reference without treating labels or function names as cells.
    ///
    /// - Complexity: Expected O(n) name bytes.
    fn cell(&mut self, name: &str, span: ExprSpan) -> Option<usize> {
        let cell = self.plan.names.get(name).copied();
        if cell.is_none() {
            self.error(format!("undeclared cell `{name}`"), span);
            self.plan.blocked = true;
        }
        cell
    }

    /// Checks a declaration, its initializer and every policy independently.
    ///
    /// - Complexity: Expression checks plus canonical type/capability checks.
    fn declaration(
        &mut self,
        binding: (&'a str, ExprSpan),
        annotation: Option<&ast::TypeExpr>,
        initializer: Option<&Expr>,
        filter: Option<&ast::CellFilter>,
        requirements: Option<&ast::RequireBlock>,
        kind: Kind,
    ) {
        let (name, span) = binding;
        let annotated = annotation.map(|ty| self.annotation(ty));
        let expression_start = self.report.diagnostics.len();
        let result = initializer.map(|expr| self.expression(expr, kind == Kind::Out, None));
        let ty = annotated
            .clone()
            .or_else(|| result.as_ref().map(|(ty, ..)| ty.clone()))
            .unwrap_or(Ty::Any);
        if let Some((actual, ..)) = &result {
            let expression = initializer.expect("initializer result");
            self.expect_result(
                expression,
                actual,
                &ty,
                expression.span(),
                &format!(
                    "{} `{name}`: initializer",
                    if kind == Kind::Out { "out" } else { "cell" }
                ),
                expression_start,
            );
        }
        if initializer.is_none() || kind == Kind::Out {
            self.capabilities(&ty, true, span);
        }
        let id = self.declare(name, ty.clone(), kind, span);
        self.plan
            .ineligible
            .get_or_insert_with(|| label(self.owner, span, "private declaration"));
        if kind == Kind::Out
            && let Some(id) = id
            && let Some((_, inputs, _)) = result
        {
            self.plan.body.push(Body::Relationship {
                methods: vec![Method {
                    inputs,
                    outputs: vec![id],
                    label: label(self.owner, span, "output writer"),
                }],
                label: label(self.owner, span, "output writer"),
            });
        }
        if let Some(filter) = filter {
            let (actual, inputs, used) = self.expression(&filter.body, true, Some(&ty));
            if let Some(element) = self.environment.cel().range_element(&actual) {
                self.expect(&element, &ty, filter.span, "filter range bounds");
            } else {
                self.expect(&actual, &ty, filter.span, "filter");
                if !used && actual != Ty::Any {
                    self.error("value filter must reference `_`", filter.span);
                }
            }
            if let Some(id) = id {
                self.plan.body.push(Body::Filter {
                    cell: id,
                    inputs,
                    label: label(self.owner, filter.span, "filter guard"),
                });
            }
        }
        let mut names = HashSet::new();
        for requirement in requirements
            .into_iter()
            .flat_map(|block| &block.requirements)
        {
            if let Some(name) = &requirement.name
                && !names.insert(name)
            {
                self.error(
                    format!("duplicate requirement `{name}`"),
                    requirement.name_span.unwrap_or(requirement.span),
                );
            }
            let expression_start = self.report.diagnostics.len();
            let (actual, _, _) = self.expression(&requirement.body, true, None);
            let context = requirement
                .name
                .as_ref()
                .map(|name| format!("requirement `{name}` must be bool"));
            self.expect_result(
                &requirement.body,
                &actual,
                &Ty::Bool,
                requirement.body.span(),
                context.as_deref().unwrap_or("requirement must be bool"),
                expression_start,
            );
        }
    }

    /// Checks all authored directions before any whole-method source specialization.
    ///
    /// - Complexity: CEL checking plus the shared relationship validator.
    fn relationship(&mut self, relationship: &ast::RelationshipDecl) -> Body {
        let mut methods = Vec::new();
        let mut complete = true;
        for binding in &relationship.bindings {
            let outputs = binding
                .outputs
                .iter()
                .filter_map(|(name, span)| self.cell(name, *span))
                .collect::<Vec<_>>();
            let expression_start = self.report.diagnostics.len();
            let (actual, inputs, _) = self.expression(&binding.body, true, None);
            if outputs.len() != binding.outputs.len() {
                complete = false;
                continue;
            }
            if outputs
                .iter()
                .any(|id| self.plan.cells[*id].kind == Kind::Out)
            {
                self.error("out cell already has its sole writer", binding.span);
            }
            let shapes: Vec<_> = outputs
                .iter()
                .map(|id| self.plan.cells[*id].ty.clone())
                .collect();
            let expected = if binding.destructure {
                Ty::Tuple(shapes)
            } else {
                shapes[0].clone()
            };
            self.expect_result(
                &binding.body,
                &actual,
                &expected,
                binding.outputs[0].1,
                &format!("output `{}`", binding.outputs[0].0),
                expression_start,
            );
            methods.push(Method {
                inputs,
                outputs,
                label: label(self.owner, binding.span, "method"),
            });
        }
        if complete {
            let edges: Vec<_> = methods
                .iter()
                .map(|method| (method.inputs.as_slice(), method.outputs.as_slice()))
                .collect();
            if let Err(message) = adam_rs::template::check_relationship_edges(&edges) {
                let error =
                    analysis::relationship_error(self.owner, relationship, &edges, message, |id| {
                        let cell = &self.plan.cells[id];
                        (&cell.name, &cell.label)
                    });
                self.spans
                    .extend(relationship.bindings.iter().map(|binding| {
                        (
                            SourceSpan::from_proc_macro2_range(
                                binding.span.start,
                                binding.span.end,
                            ),
                            binding.span,
                        )
                    }));
                self.report.diagnostics.push(error);
                methods.clear();
            }
        }
        Body::Relationship {
            methods,
            label: label(self.owner, relationship.span, "relationship"),
        }
    }

    /// Substitutes complete named actuals using the existing resolved component edge.
    ///
    /// - Complexity: O(af) actual/formal name and shape comparisons.
    fn invocation(
        &mut self,
        invocation: &ast::RelationshipUse,
        plans: &[Plan<'a>],
        edges: &[resolve::Edge],
        edge: &mut usize,
        conditional: bool,
    ) -> Option<Body> {
        let Some(resolved) = edges.get(*edge) else {
            if !self.resolution_failed {
                self.error("relationship uses require module lowering", invocation.span);
            }
            self.plan.blocked = true;
            return None;
        };
        *edge += 1;
        let child = &plans[resolved.target];
        if conditional && let Some(site) = &child.ineligible {
            self.report.diagnostics.push(ModuleDiagnostic {
                message: "conditional use requires a relationship-only component".into(),
                labels: vec![
                    label(self.owner, invocation.span, "component use"),
                    site.clone(),
                ],
                cause: None,
            });
        }
        let mut bindings = vec![None; child.formals];
        let mut seen = HashSet::new();
        let errors_before = self.report.diagnostics.len();
        for argument in &invocation.arguments {
            let Some(formal) = child.cells[..child.formals]
                .iter()
                .position(|cell| cell.name == argument.name)
            else {
                self.error(
                    format!("unknown parameter `{}`", argument.name),
                    argument.name_span,
                );
                continue;
            };
            let Some(actual) = self.cell(&argument.cell, argument.cell_span) else {
                continue;
            };
            if bindings[formal].replace(actual).is_some() || !seen.insert(actual) {
                self.error("repeated parameter or aliased actual cell", invocation.span);
            }
            if self.plan.cells[actual].kind == Kind::Out {
                self.error("out-cell arguments are unsupported", argument.cell_span);
            }
            let actual_ty = self.plan.cells[actual].ty.clone();
            if !actual_ty.unifies_with(&child.cells[formal].ty) {
                self.spans.push((
                    SourceSpan::from_proc_macro2_range(
                        argument.cell_span.start,
                        argument.cell_span.end,
                    ),
                    argument.cell_span,
                ));
                self.report.diagnostics.push(ModuleDiagnostic {
                    message: "component argument type mismatch".into(),
                    labels: vec![
                        label(self.owner, argument.cell_span, "actual cell"),
                        child.cells[formal].label.clone(),
                    ],
                    cause: None,
                });
            }
        }
        let Some(bindings) = bindings.into_iter().collect::<Option<Vec<_>>>() else {
            self.error("missing component parameter", invocation.span);
            self.plan.blocked = true;
            return None;
        };
        if self.report.diagnostics.len() != errors_before {
            self.plan.blocked = true;
            return None;
        }
        if let Some(site) = &child.ineligible {
            self.plan.ineligible.get_or_insert_with(|| site.clone());
        }
        Some(Body::Use {
            target: resolved.target,
            bindings,
            label: label(self.owner, invocation.span, "component use"),
        })
    }

    /// Checks all branch keys and every branch/default relationship without evaluating keys.
    ///
    /// - Complexity: Sum of expression, relationship and invocation checking costs.
    fn conditional(
        &mut self,
        conditional: &ast::ConditionalDecl,
        plans: &[Plan<'a>],
        edges: &[resolve::Edge],
        edge: &mut usize,
    ) -> Body {
        let (ty, inputs, _) = self.expression(&conditional.match_expr, true, None);
        self.capabilities(&ty, false, conditional.match_expr.span());
        let mut body = Vec::new();
        for branch in &conditional.branches {
            match cel_parser::literal_pattern_expr(
                &branch.literal,
                branch.negated,
                ExprSpan {
                    start: branch.span.start,
                    end: branch.literal_span.end,
                },
            ) {
                Ok(expr) => {
                    let (key, _, _) = self.expression(&expr, false, None);
                    self.expect(&key, &ty, branch.literal_span, "conditional branch");
                }
                Err(error) => self.error(error.to_string(), branch.literal_span),
            }
        }
        for branch in conditional
            .branches
            .iter()
            .map(|branch| &branch.relationships)
            .chain(
                conditional
                    .default
                    .iter()
                    .map(|branch| &branch.relationships),
            )
        {
            for item in branch {
                match item {
                    ast::BranchItem::Relationship(relationship) => {
                        body.push(self.relationship(relationship))
                    }
                    ast::BranchItem::RelationshipUse(invocation) => {
                        if let Some(item) = self.invocation(invocation, plans, edges, edge, true) {
                            body.push(item);
                        }
                    }
                }
            }
        }
        self.plan
            .ineligible
            .get_or_insert_with(|| label(self.owner, conditional.span, "conditional declaration"));
        Body::Conditional {
            inputs,
            body,
            label: label(self.owner, conditional.span, "conditional guard"),
        }
    }

    /// Checks one item while retaining independent findings after prerequisite failures.
    ///
    /// - Complexity: The selected declaration/body check.
    fn item(
        &mut self,
        item: &'a ast::SheetItem,
        plans: &[Plan<'a>],
        edges: &[resolve::Edge],
        edge: &mut usize,
    ) {
        match item {
            ast::SheetItem::Cell(cell) => self.declaration(
                (&cell.name, cell.name_span),
                cell.type_name.as_ref(),
                cell.initializer.as_ref(),
                cell.filter.as_ref(),
                cell.require.as_ref(),
                Kind::Cell,
            ),
            ast::SheetItem::Source(cell) => self.declaration(
                (&cell.name, cell.name_span),
                cell.type_name.as_ref(),
                cell.initializer.as_ref(),
                cell.filter.as_ref(),
                cell.require.as_ref(),
                Kind::Source,
            ),
            ast::SheetItem::Out(cell) => self.declaration(
                (&cell.name, cell.name_span),
                cell.type_name.as_ref(),
                Some(&cell.initializer),
                cell.filter.as_ref(),
                cell.require.as_ref(),
                Kind::Out,
            ),
            ast::SheetItem::Relationship(relationship) => {
                let body = self.relationship(relationship);
                self.plan.body.push(body);
            }
            ast::SheetItem::RelationshipUse(invocation) => {
                if let Some(body) = self.invocation(invocation, plans, edges, edge, false) {
                    self.plan.body.push(body);
                }
            }
            ast::SheetItem::Conditional(conditional) => {
                let body = self.conditional(conditional, plans, edges, edge);
                self.plan.body.push(body);
            }
            ast::SheetItem::Error { .. } => {}
        }
    }
}

/// Resolves bound native leaves and marks missing bindings while retaining unknown leaves as `Any`.
///
/// - Complexity: O(t) recursive shape nodes and result storage.
fn native_type(
    shape: &crate::type_registry::TypeShape,
    environment: &AdamCheckingEnvironment,
    binding: Option<&cel_parser::checking::HostTypeBinding>,
    missing: &mut bool,
) -> Ty {
    use crate::type_registry::TypeShape;
    match shape {
        TypeShape::Named(id) => binding
            .and_then(|binding| binding.resolve(environment.cel(), *id))
            .unwrap_or_else(|| {
                *missing = true;
                Ty::Any
            }),
        TypeShape::Array(element) => Ty::Array(Box::new(native_type(
            element,
            environment,
            binding,
            missing,
        ))),
        TypeShape::Tuple(elements) => Ty::Tuple(
            elements
                .iter()
                .map(|ty| native_type(ty, environment, binding, missing))
                .collect(),
        ),
        TypeShape::Callable(parameters, result) => Ty::Callable(
            parameters
                .iter()
                .map(|ty| native_type(ty, environment, binding, missing))
                .collect(),
            Box::new(native_type(result, environment, binding, missing)),
        ),
    }
}

/// Projects a compact native DAG into the same local symbolic plans as parsed bodies.
///
/// - Complexity: Native snapshot costs plus O(n log(n + 1) + e + t log(m + 1) + b)
///   time and O(n + e + t + b) space for n declarations, e endpoints, t type nodes,
///   m registered leaves and b diagnostic bytes; shared definitions remain unexpanded.
fn append_native_plans<'a>(
    root: usize,
    template: &TypedTemplate,
    plans: &mut Vec<Plan<'a>>,
    environment: &AdamCheckingEnvironment,
    binding: Option<&cel_parser::checking::HostTypeBinding>,
    availability: MetadataAvailability,
    report: &mut ModuleCheckingReport,
) {
    use adam_rs::template::structure::RelationshipStructure;
    let definitions = template.checking_definitions();
    let base = plans.len();
    let indices: Vec<_> = (0..definitions.len())
        .map(|id| if id == 0 { root } else { base + id - 1 })
        .collect();
    let remaps: Vec<Vec<usize>> = definitions
        .iter()
        .map(|definition| {
            let cells = &definition.structure.cells;
            let order: Vec<_> = (0..cells.len())
                .filter(|id| cells[*id].parameter)
                .chain((0..cells.len()).filter(|id| !cells[*id].parameter))
                .collect();
            let mut map = vec![0; cells.len()];
            for (new, old) in order.into_iter().enumerate() {
                map[old] = new;
            }
            map
        })
        .collect();
    let formal_counts: Vec<_> = definitions
        .iter()
        .map(|definition| {
            definition
                .structure
                .cells
                .iter()
                .filter(|cell| cell.parameter)
                .count()
        })
        .collect();
    for (id, definition) in definitions.into_iter().enumerate() {
        let mut plan = Plan::new(definition.label.clone());
        let mut missing_binding = false;
        plan.formals = formal_counts[id];
        let map = &remaps[id];
        let mut cells: Vec<_> = definition
            .structure
            .cells
            .into_iter()
            .zip(definition.cells)
            .enumerate()
            .map(|(old, (cell, (shape, label)))| {
                let ty = native_type(&shape, environment, binding, &mut missing_binding);
                environment.visit_unregistered_leaves(&ty, &mut |leaf| {
                    let finding = ModuleDiagnostic {
                        message: format!("unregistered Adam cell storage type `{}`", leaf.name()),
                        labels: vec![label.clone()],
                        cause: None,
                    };
                    if availability == MetadataAvailability::Complete {
                        report.diagnostics.push(finding);
                    } else {
                        plan.blocked = true;
                        report.incomplete.push(finding);
                    }
                });
                let kind = if cell.parameter {
                    Kind::Parameter
                } else {
                    match cell.kind {
                        adam_rs::CellKind::Source => Kind::Source,
                        adam_rs::CellKind::Out => Kind::Out,
                        _ => Kind::Cell,
                    }
                };
                (
                    map[old],
                    Cell {
                        name: Cow::Owned(cell.name),
                        ty,
                        kind,
                        label,
                    },
                )
            })
            .collect();
        cells.sort_unstable_by_key(|(id, _)| *id);
        plan.cells = cells.into_iter().map(|(_, cell)| cell).collect();
        if missing_binding {
            plan.blocked = true;
            report.incomplete.push(ModuleDiagnostic { message: "incomplete checking: native signature requires an explicit binding to this checking catalog".into(), labels: vec![plan.label.clone()], cause: None });
        }
        let convert_method = |method: adam_rs::template::structure::MethodStructure| Method {
            inputs: method.inputs.iter().map(|id| map[*id]).collect(),
            outputs: method.outputs.iter().map(|id| map[*id]).collect(),
            label: plan.label.clone(),
        };
        let mut groups: Vec<_> = definition
            .structure
            .relationships
            .into_iter()
            .map(|relationship| {
                Some(match relationship {
                    RelationshipStructure::Methods(methods) => Body::Relationship {
                        methods: methods.into_iter().map(convert_method).collect(),
                        label: plan.label.clone(),
                    },
                    RelationshipStructure::Out(method) => Body::Relationship {
                        methods: vec![convert_method(method)],
                        label: plan.label.clone(),
                    },
                    RelationshipStructure::Include {
                        definition,
                        bindings,
                    } => {
                        let mut actuals = vec![0; formal_counts[definition]];
                        for (formal, actual) in bindings {
                            actuals[remaps[definition][formal]] = map[actual];
                        }
                        Body::Use {
                            target: indices[definition],
                            bindings: actuals,
                            label: plan.label.clone(),
                        }
                    }
                })
            })
            .collect();
        let mut conditionals = Vec::new();
        for conditional in definition.structure.conditionals {
            let mut body = Vec::new();
            for group in conditional
                .branches
                .into_iter()
                .flatten()
                .chain(conditional.default)
            {
                body.push(
                    groups[group]
                        .take()
                        .expect("native conditional groups are disjoint"),
                );
            }
            conditionals.push(Body::Conditional {
                inputs: conditional.inputs.iter().map(|id| map[*id]).collect(),
                body,
                label: plan.label.clone(),
            });
        }
        plan.body.extend(groups.into_iter().flatten());
        for policy in definition.structure.policies {
            if policy.is_filter {
                plan.body.push(Body::Filter {
                    cell: map[policy.cell],
                    inputs: policy.inputs.iter().map(|id| map[*id]).collect(),
                    label: plan.label.clone(),
                });
            }
        }
        plan.body.extend(conditionals);
        if id == 0 && !template.is_relationship_only() {
            plan.ineligible = Some(plan.label.clone());
        }
        if id == 0 {
            plans[root] = plan;
        } else {
            plans.push(plan);
        }
    }
}

/// Collects direct symbolic invocation targets without expanding their definitions.
///
/// - Complexity: O(b) local body nodes and pending node references.
fn targets(body: &[Body]) -> Vec<usize> {
    let mut pending = vec![body];
    let mut targets = Vec::new();
    while let Some(body) = pending.pop() {
        for item in body {
            match item {
                Body::Use { target, .. } => targets.push(*target),
                Body::Conditional { body, .. } => pending.push(body),
                _ => {}
            }
        }
    }
    targets
}

/// Reuses component postorder for parsed and projected-native symbolic definitions.
///
/// - Complexity: O(d + u) definitions and direct use edges.
fn plan_order(plans: &[Plan<'_>]) -> Vec<usize> {
    let edges: Vec<_> = plans
        .iter()
        .map(|plan| {
            targets(&plan.body)
                .into_iter()
                .map(|target| resolve::Edge {
                    target,
                    label: plan.label.clone(),
                })
                .collect()
        })
        .collect();
    resolve::postorder(&edges).expect("resolved source and native recipe DAGs are acyclic")
}

/// Validates a local/unresolved definition through the same structural summary cache.
///
/// - Complexity: As [`check_module_with_environment`].
fn validate_graph(id: usize, plans: &[Plan<'_>], report: &mut ModuleCheckingReport) {
    structure::validate(plans, [id], report);
}
