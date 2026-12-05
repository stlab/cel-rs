//! Checks Adam source text without executing it or opening an LSP transport.
//!
//! ```rust
//! let diagnostics = adam_lsp::diagnostics::diagnostics_for_source(
//!     "sheet example { cell x: i32 = true; }",
//! );
//! assert!(!diagnostics.is_empty());
//! ```

use crate::environment::CheckingEnvironmentState;
use adam_lang::{
    AdamAstParser, ModuleCheckingReport, ModuleDiagnostic, ModulePath, ModuleSet, SourceMap, ast,
    check_module_with_environment, check_recovered_source_with_environment,
    check_sheet_with_environment,
};
use cel_parser::{CELError, SourceSpan};
use lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};

/// Parses and checks one complete Adam module without executing its expressions.
///
/// Returns every recovered syntax error and independently checkable body error.
/// Marks recovered module composition incomplete instead of guessing imports.
/// Checks syntactically clean modules,
/// including local component definitions and named bindings, with [`check_module_with_environment`].
/// A single root without component uses retains [`check_sheet_with_environment`]'s recovered
/// syntax/type diagnostics and expression-level ranges.
/// External imports require the explicit source collection accepted by
/// [`diagnostics_for_module`]; this convenience checker does no source discovery.
///
/// The environment explicitly includes the standard library and optional Euclid geometry,
/// matching the executing web/book hosts. Missing application facts produce explicit
/// incomplete-checking findings; the editor never invokes application setup.
/// Diagnostic columns count UTF-16 code units in the supplied text.
///
/// - Complexity: parsing, environment setup and module checking costs plus O(en + b)
///   diagnostic projection time for source bytes n, e errors and b message bytes;
///   space for parsed/checker state and returned diagnostics, with no caching.
///
/// # Examples
///
/// ```
/// use adam_lsp::diagnostics::diagnostics_for_source;
///
/// assert!(diagnostics_for_source("sheet s { cell x: i32 = 1; }").is_empty());
/// assert_eq!(diagnostics_for_source("sheet s { cell x: i32 = 1.0; }").len(), 1);
/// ```
pub fn diagnostics_for_source(source: &str) -> Vec<Diagnostic> {
    source_with_environment(source, &CheckingEnvironmentState::default())
}

/// Checks one source with the session's callback-free environment.
///
/// - Complexity: shared parser/checker and diagnostic projection costs.
pub(crate) fn source_with_environment(
    source: &str,
    state: &CheckingEnvironmentState,
) -> Vec<Diagnostic> {
    let mut parser = AdamAstParser::new();
    let module = match parser.parse_module_str(source) {
        Ok(module) => module,
        Err(e) => return vec![to_diagnostic(e.into(), source)],
    };
    if let [ast::ModuleItem::Sheet(sheet)] = module.items.as_slice()
        && !requires_module_checking(sheet)
    {
        let report = check_sheet_with_environment(sheet, &state.environment, state.availability);
        return sheet
            .errors
            .iter()
            .cloned()
            .chain(report.diagnostics)
            .map(|error| to_diagnostic(error.into(), source))
            .chain(
                report
                    .incomplete
                    .into_iter()
                    .map(|error| incomplete_diagnostic(error.into(), source)),
            )
            .collect();
    }
    if !module.errors.is_empty() {
        let report = recovered_with_environment("<document>", source, state);
        return module_findings(report).map(to_module_diagnostic).collect();
    }
    drop(module);
    let path: ModulePath = "document".parse().expect("valid internal module path");
    let mut modules = ModuleSet::new();
    if let Err(error) = modules.insert_source(path.clone(), "<document>", source) {
        return vec![to_module_diagnostic(error)];
    }
    module_with_environment(&path, &modules, state)
        .into_iter()
        .map(to_module_diagnostic)
        .collect()
}

/// Checks rejected text with its actual source name and no inferred module bindings.
///
/// - Complexity: Source copying plus recovered module checking.
pub(crate) fn recovered_with_environment(
    file_name: &str,
    source: &str,
    state: &CheckingEnvironmentState,
) -> adam_lang::ModuleCheckingReport {
    let owner = SourceMap::new().insert(file_name, source);
    check_recovered_source_with_environment(&owner, &state.environment, state.availability)
}

/// Identifies component definitions and uses, including conditional/default branches.
///
/// - Complexity: O(n) time for n sheet and branch items; O(1) additional space.
fn requires_module_checking(sheet: &ast::Sheet) -> bool {
    sheet.parameters.is_some()
        || sheet.items.iter().any(|item| match item {
            ast::SheetItem::RelationshipUse(_) => true,
            ast::SheetItem::Conditional(conditional) => conditional
                .branches
                .iter()
                .map(|branch| &branch.relationships)
                .chain(
                    conditional
                        .default
                        .iter()
                        .map(|branch| &branch.relationships),
                )
                .flatten()
                .any(|item| matches!(item, ast::BranchItem::RelationshipUse(_))),
            _ => false,
        })
}

/// Checks a registered module collection without executing defaults, methods or match keys.
///
/// Uses the same standard and Euclid libraries as [`diagnostics_for_source`].
/// Includes all registered definitions and retains the actual source owners.
/// An unknown requested module returns a diagnostic, never a source-only fallback.
/// - Complexity: Library setup plus [`check_module_with_environment`]'s analysis cost.
///
/// # Examples
///
/// ```
/// let path = "app".parse().unwrap();
/// let mut modules = adam_lang::ModuleSet::new();
/// modules.insert_source(path, "file:///app.adm2", "sheet app {}").unwrap();
/// assert!(adam_lsp::diagnostics::diagnostics_for_module(
///     &"app".parse().unwrap(), &modules
/// ).is_empty());
/// ```
pub fn diagnostics_for_module(module: &ModulePath, modules: &ModuleSet) -> Vec<ModuleDiagnostic> {
    module_with_environment(module, modules, &CheckingEnvironmentState::default())
}

/// Checks a registered module group with the same environment as unregistered documents.
///
/// - Complexity: shared module checker and diagnostic projection costs.
pub(crate) fn module_with_environment(
    module: &ModulePath,
    modules: &ModuleSet,
    state: &CheckingEnvironmentState,
) -> Vec<ModuleDiagnostic> {
    let report =
        check_module_with_environment(module, modules, &state.environment, state.availability);
    module_findings(report).collect()
}

/// Retains definite errors and marks incomplete module findings for warning projection.
///
/// Preserves existing incomplete-checking wording without adding a second prefix.
/// - Complexity: O(d + b) time and O(b) message storage for d diagnostics and
///   b incomplete-message bytes.
pub(crate) fn module_findings(
    report: ModuleCheckingReport,
) -> impl Iterator<Item = ModuleDiagnostic> {
    report
        .diagnostics
        .into_iter()
        .chain(report.incomplete.into_iter().map(|mut diagnostic| {
            diagnostic.message = incomplete_message(&diagnostic.message);
            diagnostic
        }))
}

/// Marks unavailable facts without repeating an existing incomplete-checking prefix.
///
/// - Complexity: O(n) message bytes.
fn incomplete_message(message: &str) -> String {
    if message.starts_with("incomplete checking:") {
        message.to_owned()
    } else {
        format!("incomplete checking: unavailable metadata or failed prerequisites: {message}")
    }
}

/// Projects an incomplete source finding as a warning.
///
/// - Complexity: Source-range projection plus copied message bytes.
fn incomplete_diagnostic(error: CELError, source: &str) -> Diagnostic {
    let mut diagnostic = to_diagnostic(error, source);
    diagnostic.message = incomplete_message(&diagnostic.message);
    diagnostic.severity = Some(DiagnosticSeverity::WARNING);
    diagnostic
}

/// Converts a [`CELError`] against its original text into an LSP diagnostic.
///
/// - Complexity: O(n + m) time for source-prefix bytes n and message bytes m;
///   O(m) additional space.
fn to_diagnostic(error: CELError, source: &str) -> Diagnostic {
    Diagnostic {
        source: Some("adam-lang".into()),
        range: source_range(source, error.span()),
        severity: Some(DiagnosticSeverity::ERROR),
        message: error.message().to_string(),
        ..Default::default()
    }
}

/// Projects a single-source module error without inventing an editor URI.
///
/// - Complexity: O(n + b) time and O(b) space for source-prefix bytes n and
///   message/label bytes b.
fn to_module_diagnostic(error: ModuleDiagnostic) -> Diagnostic {
    let range = error
        .labels
        .iter()
        .find_map(|label| label.location.as_ref())
        .map(|location| source_range(location.source.text(), location.span))
        .unwrap_or_default();
    let mut message = error.message;
    for label in error.labels {
        if label.location.is_none() && label.label != message {
            message.push('\n');
            message.push_str(&label.label);
        }
    }
    Diagnostic {
        range,
        severity: Some(if message.starts_with("incomplete checking:") {
            DiagnosticSeverity::WARNING
        } else {
            DiagnosticSeverity::ERROR
        }),
        source: Some("adam-lang".into()),
        message,
        ..Default::default()
    }
}

/// Converts character columns in the original text to UTF-16 LSP positions.
///
/// - Precondition: `span` refers to `source`.
/// - Complexity: O(n) time for the source prefix ending at the span; O(1) space.
pub(crate) fn source_range(source: &str, span: SourceSpan) -> Range {
    debug_assert!((span.start.line, span.start.column) <= (span.end.line, span.end.column));
    let position = |line: usize, column: usize| {
        let character = source
            .lines()
            .nth(line.saturating_sub(1))
            .unwrap_or("")
            .chars()
            .take(column)
            .map(char::len_utf16)
            .sum::<usize>();
        Position::new(line.saturating_sub(1) as u32, character as u32)
    };
    Range::new(
        position(span.start.line, span.start.column),
        position(span.end.line, span.end.column),
    )
}

/// Verifies syntax/type diagnostic content and original-source UTF-16 projection.
#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps unavailable facts as warnings without demoting independent or authoritative errors.
    #[test]
    fn recovery_metadata_classification_matches_clean_sources() {
        use cel_parser::checking::MetadataAvailability;

        for availability in [
            MetadataAvailability::Unavailable,
            MetadataAvailability::Complete,
        ] {
            let state = CheckingEnvironmentState {
                availability,
                ..CheckingEnvironmentState::default()
            };
            for (source, recovered) in [
                ("sheet app { cell x: Missing; cell z: i32 = true; }", false),
                (
                    "sheet app { cell x: Missing; cell z: i32 = true; } sheet other {}",
                    false,
                ),
                (
                    "sheet app { cell x: Missing; cell z: i32 = true; cell y malformed; } sheet other {}",
                    true,
                ),
                (
                    "use absent::thing; sheet app { cell x: Missing; cell z: i32 = true; cell y malformed; }",
                    true,
                ),
            ] {
                let findings = source_with_environment(source, &state);
                let missing = findings
                    .iter()
                    .find(|d| d.message.contains("Missing"))
                    .expect("unknown application type finding");
                let unavailable = availability == MetadataAvailability::Unavailable;
                assert_eq!(
                    missing.severity,
                    Some(if unavailable {
                        DiagnosticSeverity::WARNING
                    } else {
                        DiagnosticSeverity::ERROR
                    }),
                    "{source}: {findings:?}"
                );
                assert_eq!(
                    missing.message.starts_with("incomplete checking:"),
                    unavailable
                );
                assert!(
                    findings.iter().any(|d| d.message.contains("type mismatch")
                        && d.severity == Some(DiagnosticSeverity::ERROR)),
                    "{findings:?}"
                );
                if recovered {
                    assert!(
                        findings.iter().any(|d| d.message.contains("expected `:`")
                            && d.severity == Some(DiagnosticSeverity::ERROR)),
                        "{findings:?}"
                    );
                    assert!(
                        findings.iter().any(|d| d
                            .message
                            .starts_with("incomplete checking: source installation failed;")
                            && d.severity == Some(DiagnosticSeverity::WARNING)),
                        "{findings:?}"
                    );
                }
            }
        }
    }

    /// Retains independent body errors and incomplete status after module syntax recovery.
    #[test]
    fn recovered_module_bodies_retain_independent_errors() {
        for source in [
            "sheet app { cell x: i32 = true; cell y malformed; } sheet other {}",
            "use absent::thing; sheet app { cell x: i32 = true; cell y malformed; }",
        ] {
            for availability in [
                cel_parser::checking::MetadataAvailability::Complete,
                cel_parser::checking::MetadataAvailability::Unavailable,
            ] {
                let state = CheckingEnvironmentState {
                    availability,
                    ..CheckingEnvironmentState::default()
                };
                let diagnostics = source_with_environment(source, &state);
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.message.contains("expected `:`")),
                    "{diagnostics:?}"
                );
                let mismatch = diagnostics
                    .iter()
                    .find(|d| d.message.contains("type mismatch"))
                    .expect("independent initializer mismatch");
                let start = source.find("true").unwrap() as u32;
                assert_eq!(
                    mismatch.range,
                    Range::new(Position::new(0, start), Position::new(0, start + 4))
                );
                assert!(
                    diagnostics.iter().any(|d| d.message.contains("incomplete")
                        && d.severity == Some(DiagnosticSeverity::WARNING)),
                    "{diagnostics:?}"
                );
            }
        }
    }

    /// Marks missing facts once and preserves warning severity and source ranges.
    #[test]
    fn incomplete_findings_are_explicit_warnings() {
        assert_eq!(
            incomplete_message("incomplete checking: native binding missing"),
            "incomplete checking: native binding missing"
        );
        let source = "sheet s { cell x: Missing; }";
        let findings = diagnostics_for_source(source);
        assert!(findings.iter().any(|finding| finding.severity
            == Some(DiagnosticSeverity::WARNING)
            && finding.message.contains("Missing")
            && finding.range.start.character > 0));
    }

    /// Converts parsed type and lexical error columns to exact UTF-16 offsets.
    #[test]
    fn source_diagnostics_preserve_unicode_locations() {
        for (source, token, length) in [
            (
                "// first line\n/* 😀 é */ sheet s { cell café: i32 = 1.0; }",
                "1.0",
                3,
            ),
            // Lexical failures identify a point rather than a complete token.
            (
                "// first line\n/* 😀 é */ sheet s { cell café: i32 = `; }",
                "`",
                0,
            ),
        ] {
            let diagnostics = diagnostics_for_source(source);
            assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
            let offset = source.find(token).unwrap();
            let column = source[..offset]
                .rsplit('\n')
                .next()
                .unwrap()
                .encode_utf16()
                .count() as u32;
            assert_eq!(diagnostics[0].range.start, Position::new(1, column));
            assert_eq!(diagnostics[0].range.end, Position::new(1, column + length));
        }
    }

    /// The LSP uses the same standard and Euclid metadata as executing hosts.
    #[test]
    fn lsp_geometry_fields_and_members_have_matching_diagnostics() {
        let valid = "sheet s { out x := (|p: Point2D| p.x)(Point2D { y: 2.0, x: 1.0 }); out n := min(3.0, 4.0); }";
        assert!(
            diagnostics_for_source(valid).is_empty(),
            "{:?}",
            diagnostics_for_source(valid)
        );
        let invalid = "sheet s { out p := Point2D { x: true, y: 1.0 }; }";
        let diagnostics = diagnostics_for_source(invalid);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        let invalid = "sheet s { out p := Point2D { x: 1.0, y: 1.0 }.translate(1.0); }";
        assert!(!diagnostics_for_source(invalid).is_empty());
        for actual in [
            include_str!("../../cel-euclid/examples/crop_straighten.adm2"),
            include_str!("../../cel-euclid/examples/pan_zoom.adm2"),
        ] {
            let diagnostics = diagnostics_for_source(actual);
            assert!(diagnostics.is_empty(), "{diagnostics:?}");
        }
    }

    /// Reports missing host schemas and still checks field expressions through the LSP path.
    #[test]
    fn unknown_record_and_child_errors_reach_lsp_diagnostics() {
        let diagnostics =
            diagnostics_for_source("sheet s {\n    out value := Missing { x: true + 1 }.x;\n}");
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
                .count(),
            1
        );
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("incomplete checking"))
        );
        let missing = diagnostics
            .iter()
            .find(|d| d.message.contains("Missing"))
            .unwrap();
        assert_eq!(missing.range.start, Position::new(1, 17));
        assert_eq!(missing.range.end, Position::new(1, 24));
        assert!(diagnostics.iter().any(|d| d.message.contains("operand")));
    }

    /// Includes the suffix label while locating a non-Boolean predicate, not its metadata.
    #[test]
    fn requirement_suffix_reports_the_label_and_predicate_range() {
        assert!(
            diagnostics_for_source(
                "sheet s {\n    cell x: i32 = 1 require {\n        x > 0, positive;\n    };\n}"
            )
            .is_empty()
        );
        let diagnostics = diagnostics_for_source(
            "sheet s {\n    cell x: i32 = 1 require {\n        x, positive;\n    };\n}",
        );
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(
            diagnostics[0].message.contains("positive"),
            "{diagnostics:?}"
        );
        assert_eq!(
            diagnostics[0].range,
            Range::new(Position::new(2, 8), Position::new(2, 9))
        );
    }

    /// Accepts a clean typed initializer.
    #[test]
    fn clean_sheet_has_no_diagnostics() {
        assert!(diagnostics_for_source("sheet s { cell x: i32 = 1; }").is_empty());
    }

    /// Checks local component definitions and named bindings in an unregistered file.
    #[test]
    fn source_modules_support_component_definitions_and_named_bindings() {
        let source = "sheet copy(input: i32, result: i32) {
            relationship { result := input; }
        }
        sheet app {
            source x: i32 = 1;
            cell y: i32;
            relationship copy(result: y, input: x);
        }";
        let diagnostics = diagnostics_for_source(source);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");

        let diagnostics = diagnostics_for_source(&source.replace("result: y", "result: absent"));
        assert!(
            diagnostics
                .iter()
                .any(|error| error.message.contains("absent")),
            "{diagnostics:?}"
        );
    }

    /// Reports an unresolved import as a semantic error rather than rejecting `use`.
    #[test]
    fn source_modules_report_unresolved_imports() {
        let diagnostics =
            diagnostics_for_source("/* 😀 */ use missing::ordered as ord; sheet app {}");
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| !d.message.contains("incomplete checking"))
                .count(),
            1,
            "{diagnostics:?}"
        );
        assert!(
            diagnostics[0].message.contains("missing"),
            "{diagnostics:?}"
        );
        assert_eq!(
            diagnostics[0].range,
            Range::new(Position::new(0, 9), Position::new(0, 37))
        );
    }

    /// Checks named uses in a single root, including inactive and default branches.
    #[test]
    fn source_modules_check_single_root_component_uses() {
        for body in [
            "relationship missing();",
            "conditional false { true => { relationship missing(); } }",
            "conditional false { _ => { relationship missing(); } }",
        ] {
            let diagnostics = diagnostics_for_source(&format!("sheet app {{ {body} }}"));
            assert_eq!(
                diagnostics
                    .iter()
                    .filter(|d| !d.message.contains("incomplete checking"))
                    .count(),
                1,
                "{diagnostics:?}"
            );
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.message.contains("incomplete checking"))
            );
            assert!(
                diagnostics[0].message.contains("missing"),
                "{diagnostics:?}"
            );
        }
    }

    /// Retains every recovered syntax error after a valid import declaration.
    #[test]
    fn source_modules_recover_errors_after_imports() {
        let diagnostics = diagnostics_for_source(
            "use missing::ordered;
             sheet app { cell x unknown_syntax; cell y unknown_syntax; }",
        );
        let syntax: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
            .collect();
        assert_eq!(syntax.len(), 2, "{diagnostics:?}");
        assert!(syntax.iter().all(|error| error.range.start.line == 1));
        assert!(
            diagnostics
                .iter()
                .any(|d| d.severity == Some(DiagnosticSeverity::WARNING)
                    && d.message.contains("incomplete checking"))
        );
    }

    /// Reports a mismatched initializer with error severity.
    #[test]
    fn type_mismatched_cell_initializer_is_a_diagnostic() {
        // Unsuffixed float literal defaults to f64, not the declared i32 — same fixture used by
        // adam-lang's own `check_sheet` test suite (adam-lang/src/typecheck.rs).
        let diags = diagnostics_for_source("sheet s { cell x: i32 = 1.0; }");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, Some(DiagnosticSeverity::ERROR));
    }

    /// Publishes a recovered declaration error.
    #[test]
    fn recovered_syntax_error_is_a_diagnostic() {
        // Malformed cell declaration; AdamAstParser recovers it as one `Sheet.errors` entry
        // (adam-lang/src/ast_parser.rs's `parse_malformed_cell_is_recorded_as_an_error_item`).
        assert_eq!(
            diagnostics_for_source("sheet s { cell x unknown_syntax }").len(),
            1
        );
    }

    /// Publishes every file-level recovery error for malformed module declarations.
    #[test]
    fn malformed_module_declarations_are_diagnostics() {
        let diagnostics = diagnostics_for_source("not a sheet at all");
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
                .count(),
            2
        );
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("incomplete checking"))
        );
    }

    /// Accepts a correctly typed placeholder filter.
    #[test]
    fn filter_clause_with_matching_types_has_no_diagnostics() {
        assert!(diagnostics_for_source("sheet s { cell a: i32 = 1 filter _; }").is_empty());
    }

    /// Rejects a filter that omits its placeholder.
    #[test]
    fn filter_clause_without_underscore_is_a_diagnostic() {
        let diags = diagnostics_for_source("sheet s { cell a: i32 = 1 filter 1; }");
        assert_eq!(diags.len(), 1);
    }
}
