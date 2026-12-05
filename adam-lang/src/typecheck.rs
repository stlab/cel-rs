//! Checks standalone Adam sheets through the shared data-only symbolic backend.

use crate::{TypeRegistry, ast::Sheet};
use cel_parser::{OpLookup, ParseError, checking::MetadataAvailability};

/// Projects runtime registrations and checks a sheet without application callbacks.
///
/// Projection failures and incomplete prerequisites produce explicit diagnostics.
/// Match-key value comparisons and graph solvability remain runtime checks.
///
/// - Complexity: Environment projection plus symbolic body and dependency checking.
///
/// # Examples
/// ```
/// let sheet = adam_lang::AdamAstParser::new()
///     .parse_str("sheet app { cell x: i32 = true; }").unwrap();
/// assert!(!adam_lang::check_sheet(&sheet, &adam_lang::TypeRegistry::new(),
///     &cel_parser::OpLookup::new()).is_empty());
/// ```
pub fn check_sheet(sheet: &Sheet, registry: &TypeRegistry, lookup: &OpLookup) -> Vec<ParseError> {
    match crate::checking_environment(registry, lookup) {
        Ok(environment) => {
            let report = crate::check_sheet_with_environment(
                sheet,
                &environment,
                MetadataAvailability::Complete,
            );
            report
                .diagnostics
                .into_iter()
                .chain(report.incomplete)
                .collect()
        }
        Err(error) => {
            let mut errors = vec![ParseError::new(error.to_string(), sheet.name_span.start)];
            if let Ok(environment) = crate::checking_environment(registry, &OpLookup::new()) {
                let report = crate::check_sheet_with_environment(
                    sheet,
                    &environment,
                    MetadataAvailability::Unavailable,
                );
                errors.extend(report.diagnostics);
                errors.extend(report.incomplete);
            }
            errors
        }
    }
}

#[cfg(test)]
/// Reports lexical references in legacy syntax fixtures, independently of resolution.
fn expr_references_ident(expr: &cel_parser::Expr, name: &str) -> bool {
    use cel_parser::Expr;
    match expr {
        Expr::Literal { .. } => false,
        Expr::Ident { name: ident, .. } => ident == name,
        Expr::Struct { fields, .. } => fields
            .iter()
            .any(|field| expr_references_ident(&field.value, name)),
        Expr::Op { operands, .. } => operands.iter().any(|e| expr_references_ident(e, name)),
        Expr::Apply { callee, args, .. } => {
            expr_references_ident(callee, name)
                || args.iter().any(|e| expr_references_ident(e, name))
        }
        Expr::Member { receiver, args, .. } => {
            expr_references_ident(receiver, name)
                || args
                    .iter()
                    .flatten()
                    .any(|e| expr_references_ident(e, name))
        }
        Expr::Tuple { elements, .. } => elements.iter().any(|e| expr_references_ident(e, name)),
        Expr::Array { elements, .. } => elements.iter().any(|e| expr_references_ident(e, name)),
        Expr::TupleIndex { base, .. } => expr_references_ident(base, name),
        Expr::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_references_ident(cond, name)
                || expr_references_ident(then_branch, name)
                || else_branch
                    .as_deref()
                    .is_some_and(|e| expr_references_ident(e, name))
        }
        Expr::Logical { lhs, rhs, .. } => {
            expr_references_ident(lhs, name) || expr_references_ident(rhs, name)
        }
        Expr::Cast { expr, .. } => expr_references_ident(expr, name),
        Expr::Closure { params, body, .. } => {
            !params.iter().any(|param| param.name == name) && expr_references_ident(body, name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AdamAstParser;

    /// Parses a semantic fixture without accepting syntax-recovery placeholders.
    fn parse(source: &str) -> Sheet {
        let sheet = AdamAstParser::new().parse_str(source).unwrap();
        assert!(sheet.errors.is_empty(), "{:?}", sheet.errors);
        sheet
    }

    /// Supplies a registered leaf distinct from the built-in scalar types.
    #[derive(Clone, Debug, PartialEq)]
    struct Custom(i32);

    /// Accepts an initializer matching its cell annotation.
    #[test]
    fn cell_initializer_matching_its_annotation_has_no_diagnostic() {
        let sheet = parse("sheet s { cell x: i32 = 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses a cell initializer that conflicts with its annotation.
    #[test]
    fn cell_initializer_mismatched_with_its_annotation_is_a_diagnostic() {
        // Unsuffixed float literal defaults to f64, not i32.
        let sheet = parse("sheet s { cell x: i32 = 1.0; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a source initializer that conflicts with its annotation.
    #[test]
    fn source_initializer_mismatched_with_its_annotation_is_a_diagnostic() {
        // Unsuffixed float literal defaults to f64, not i32.
        let sheet = parse("sheet s { source x: i32 = 1.0; }");
        let diagnostics = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diagnostics.len(), 1);
    }

    /// Resolves registered custom leaves within array annotations.
    #[test]
    fn custom_array_annotations_use_the_registry_type_resolver() {
        let sheet = parse(
            "sheet s { \
                out values := []: [Custom]; \
                out nested := [[]: [Custom]]: [[Custom]]; \
            }",
        );
        let mut registry = TypeRegistry::new();
        registry.register_no_default::<Custom>("Custom").unwrap();

        let diagnostics = check_sheet(&sheet, &registry, &cel_parser::OpLookup::new());
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    /// Rejects differing custom leaf types despite matching array structure.
    #[test]
    fn custom_array_annotations_reject_exact_scalar_type_mismatches() {
        let sheet = parse("sheet s { out values := [1]: [Custom]; }");
        let mut registry = TypeRegistry::new();
        registry.register_no_default::<Custom>("Custom").unwrap();

        let diagnostics = check_sheet(&sheet, &registry, &cel_parser::OpLookup::new());
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(
            diagnostics[0]
                .message()
                .contains("expected `Custom`, found `i32`"),
            "got: {}",
            diagnostics[0].message()
        );
    }

    /// Diagnoses an unknown custom leaf in an array annotation.
    #[test]
    fn unknown_custom_array_annotation_type_is_reported() {
        let sheet = parse("sheet s { out values := []: [Missing]; }");
        let diagnostics = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diagnostics.len(), 1);
        assert!(
            diagnostics[0].message().contains("unknown type `Missing`"),
            "got: {}",
            diagnostics[0].message()
        );
    }

    /// Accepts arrays whose elements have tuple annotations.
    #[test]
    fn tuple_typed_array_annotations_are_accepted_by_cel_checking() {
        let sheet = parse("sheet s { out values := []: [(i32, f64)]; }");
        let diagnostics = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    /// Diagnoses a non-Boolean cell requirement.
    #[test]
    fn cell_requirement_non_bool_body_is_a_diagnostic() {
        let sheet = parse("sheet s { cell x: i32 = 5 require { x, positive; }; }");
        let diagnostics = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diagnostics.len(), 1);
    }

    /// Checks non-literal cell initializer expressions.
    #[test]
    fn cell_initializer_non_literal_expression_is_checked() {
        let sheet = parse("sheet s { cell x: f64 = 1 + 2; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        let messages: Vec<&str> = diags.iter().map(cel_parser::ParseError::message).collect();
        assert_eq!(
            messages,
            ["cell `x`: initializer: type mismatch: expected `f64`, got `i32`"]
        );
    }

    /// Retains array element errors and the independently known array-result mismatch.
    #[test]
    fn cell_initializer_array_annotation_diagnostics_still_surface() {
        let sheet = parse("sheet s { cell x: f64 = [0, 1]: [f64]; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        let messages: Vec<&str> = diags.iter().map(cel_parser::ParseError::message).collect();
        assert_eq!(
            messages,
            [
                "array elements must match the annotation exactly: expected `f64`, found `i32`",
                "cell `x`: initializer: type mismatch: expected `f64`, got `[f64]`",
            ]
        );
    }

    /// Accepts an annotation-only cell without inventing initializer diagnostics.
    #[test]
    fn cell_with_only_an_annotation_has_nothing_to_cross_check() {
        let sheet = parse("sheet s { cell x: i32; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses a default signed integer literal assigned to an unsigned cell.
    #[test]
    fn cell_initializer_unsuffixed_int_literal_mismatched_with_a_declared_unsigned_type_is_a_diagnostic()
     {
        // adam_lang::parser's real cell_decl grammar requires the initializer's inferred type to
        // equal the declared type exactly, no int-width coercion. An unsuffixed integer literal
        // always infers as `i32`, so it mismatches a `u32` annotation; `cell x: u32 = 1;` is
        // rejected by the real parser, and the checker must flag it too.
        let sheet = parse("sheet s { cell x: u32 = 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses an integer literal assigned to a floating-point cell.
    #[test]
    fn cell_initializer_unsuffixed_int_literal_mismatched_with_a_declared_float_type_is_a_diagnostic()
     {
        // Same exact-type rule as above, but across the int/float boundary: an unsuffixed integer
        // literal infers as `i32`, never as `f64`, so no int-to-float coercion is allowed either.
        let sheet = parse("sheet s { cell x: f64 = 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses character literals incompatible with registered cell types.
    #[test]
    fn cell_initializer_char_literal_against_any_registered_type_is_a_diagnostic() {
        // adam-lang's real parser has no rule accepting a char literal against any registered
        // type, so the checker must flag it too.
        let sheet = parse("sheet s { cell x: i32 = 'a'; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Rejects unknown annotations when the effective environment is complete.
    #[test]
    fn cell_annotated_with_an_unregistered_type_name_is_rejected() {
        let sheet = parse("sheet s { cell x: WidgetHandle = 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(
            diags
                .iter()
                .any(|error| error.message().contains("unknown type"))
        );
    }

    /// Accepts a scalar binding matching its declared output type.
    #[test]
    fn binding_single_output_matching_declared_type_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; cell height: f64; cell area: f64; \
             relationship { area := width * height; } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses a scalar binding that conflicts with its declared output.
    #[test]
    fn binding_single_output_mismatched_with_declared_type_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; cell height: f64; cell area: i32; \
             relationship { area := width * height; } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts a destructuring binding with matching tuple elements.
    #[test]
    fn binding_multi_output_matching_tuple_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell a: i32; cell b: i32; cell sum: i32; cell diff: i32; \
             relationship { (sum, diff) := (a + b, a - b); } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Complete call-result shapes check arity and leaves without suppressing body errors.
    #[test]
    fn binding_multi_output_iife_defers_unknown_shape_but_checks_children() {
        for (body, expected) in [
            ("(|x: i32| (x, x))(1)", 0),
            ("(|x: i32| (x, true + x))(1)", 1),
            ("(|x: i32| (x, true))(1)", 1),
            ("(|x: i32| (x,))(1)", 1),
            ("1", 1),
            ("(1, 2, 3)", 1),
        ] {
            let sheet = parse(&format!(
                "sheet s {{ cell a: i32; cell b: i32; relationship {{ (a,b) := {body}; }} }}"
            ));
            let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
            assert_eq!(diags.len(), expected, "{body}: {diags:?}");
        }
    }

    /// Inferred tuple call results satisfy matching annotations and reject mismatched leaves.
    #[test]
    fn tuple_call_results_match_declared_shapes() {
        for (annotation, expected) in [("(i32, i32)", 0), ("(i32, bool)", 1)] {
            let sheet = parse(&format!(
                "sheet s {{ cell pair: {annotation} = (|x: i32| (x,x))(1); }}"
            ));
            let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
            assert_eq!(diags.len(), expected, "{annotation}: {diags:?}");
        }
    }

    /// Diagnoses destructuring with the wrong tuple arity.
    #[test]
    fn binding_multi_output_arity_mismatch_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell a: i32; cell b: i32; cell sum: i32; cell diff: i32; \
             relationship { (sum, diff) := a + b; } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a tuple body assigned to a declared scalar output.
    #[test]
    fn binding_single_output_with_a_tuple_shaped_body_is_a_diagnostic() {
        // Body is a 2-tuple but only 1 output is declared: `check_expr` would otherwise infer
        // `Ty::Any` for the tuple and let this slip through with no diagnostic at all.
        let sheet = parse(
            "sheet s { cell a: i32; cell b: i32; cell out: i32; \
             relationship { out := (a, b); } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses incompatible element types in a destructured result.
    #[test]
    fn binding_multi_output_per_element_type_mismatch_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell a: i32; cell b: i32; cell sum: i32; cell diff: f64; \
             relationship { (sum, diff) := (a + b, a - b); } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Retains operator diagnostics from relationship expressions.
    #[test]
    fn an_operator_error_inside_a_binding_body_surfaces() {
        let sheet = parse(
            "sheet s { cell name: String; cell count: i32; cell out: i32; \
             relationship { out := name + count; } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts valid branch bodies and diagnoses a distinct mismatch in each branch.
    #[test]
    fn conditional_branch_and_default_bindings_are_both_checked() {
        let sheet = parse(
            "sheet s { cell mode: i32; cell a: i32; cell b: i32; cell out: i32; \
             conditional mode { \
                 0i32 => { relationship { out := a; } } \
                 _ => { relationship { out := b; } } \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
        let invalid = parse(
            "sheet s { cell mode: i32; cell a: bool; cell b: f64; cell out: i32; \
             conditional mode { \
                 0i32 => { relationship { out := a; } } \
                 _ => { relationship { out := b; } } \
             } }",
        );
        let diags = check_sheet(&invalid, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 2);
    }

    /// Permits bindings to cells without explicit type annotations.
    #[test]
    fn a_cell_with_no_type_annotation_unifies_with_anything_used_in_a_binding() {
        // `cell a = 1;` has an initializer but no `: type_name` — declared_cell_types maps it to
        // Ty::Any, which must unify silently with `out`'s declared `i32`.
        let sheet = parse(
            "sheet s { cell a = 1; cell out: i32; \
             relationship { out := a; } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Skips syntax-recovery placeholders during semantic checking.
    #[test]
    fn recovered_error_items_are_skipped_without_panicking() {
        let sheet = AdamAstParser::new()
            .parse_str(
                "sheet s { cell good: i32 = 1; cell bad unknown_syntax cell after: i32 = 2; }",
            )
            .unwrap();
        assert!(
            !sheet.errors.is_empty(),
            "fixture must actually recover an error item"
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Accepts an output body matching its explicit annotation.
    #[test]
    fn out_body_matching_its_annotation_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; cell height: f64; \
             out area: f64 := width * height; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses an output body that conflicts with its annotation.
    #[test]
    fn out_body_mismatched_with_its_annotation_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; cell height: f64; \
             out area: i32 := width * height; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts an output whose type is inferred from its body.
    #[test]
    fn out_with_no_annotation_infers_its_type_and_has_no_diagnostic() {
        // No `: type_name` to cross-check against — nothing to flag, and a later reference to
        // `area`'s name (were one added) would resolve through the inferred f64, not Ty::Any.
        let sheet = parse(
            "sheet s { cell width: f64; cell height: f64; \
             out area := width * height; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Accepts a Boolean requirement body.
    #[test]
    fn requirement_with_bool_body_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; cell max_width: f64; \
             out area: f64 := width require { \
                 width <= max_width, max_width; \
             }; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses a non-Boolean labeled requirement.
    #[test]
    fn requirement_with_non_bool_body_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; \
             out area: f64 := width require { \
                 width, bogus; \
             }; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a non-Boolean unlabeled requirement.
    #[test]
    fn unlabeled_requirement_with_non_bool_body_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell width: f64; \
             out area: f64 := width require { \
                 width; \
             }; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts a tuple initializer matching its annotation.
    #[test]
    fn cell_tuple_initializer_matching_its_annotation_has_no_diagnostic() {
        let sheet = parse("sheet s { cell a: (i32, f64) = (1, 2.5); }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses tuple initializer arity mismatch.
    #[test]
    fn cell_tuple_initializer_arity_mismatch_is_a_diagnostic() {
        let sheet = parse("sheet s { cell a: (i32, f64, i32) = (1, 2.5); }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses tuple initializer element-type mismatch.
    #[test]
    fn cell_tuple_initializer_element_type_mismatch_is_a_diagnostic() {
        let sheet = parse("sheet s { cell a: (i32, i32) = (1, 2.5); }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts a nested tuple initializer matching its recursive annotation.
    #[test]
    fn cell_nested_tuple_initializer_matching_its_annotation_has_no_diagnostic() {
        let sheet = parse("sheet s { cell a: (i32, (f64, String)) = (1, (2.5, \"x\")); }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Accepts a cell filter with matching candidate and result types.
    #[test]
    fn filter_with_matching_types_has_no_diagnostic() {
        let sheet = parse("sheet s { cell a: i32 = 1 filter _; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Accepts a source filter with matching candidate and result types.
    #[test]
    fn filter_with_matching_types_on_a_source_has_no_diagnostic() {
        let sheet = parse("sheet s { source a: i32 = 1 filter _; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Resolves named cell dependencies within filters.
    #[test]
    fn filter_referencing_a_cell_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell hi: i32 = 100; cell a: i32 = 1 filter if _ > hi { hi } else { _ }; }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses a cell filter returning an incompatible type.
    #[test]
    fn filter_body_type_mismatch_is_a_diagnostic() {
        // Body is `bool`-typed (a comparison), but `a` is declared `i32`.
        let sheet = parse("sheet s { cell a: i32 = 1 filter _ > 0; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a non-range cell filter without a candidate reference.
    #[test]
    fn filter_without_underscore_is_a_diagnostic() {
        let sheet = parse("sheet s { cell a: i32 = 1 filter 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// A closure parameter hides value references, not labels or type names.
    #[test]
    fn closure_parameter_shadows_only_value_references() {
        for (source, references) in [
            ("|_: i32| _", false),
            ("|x: i32| _", true),
            ("|_: i32| value._", false),
            ("|_: i32| _ { x: value }", false),
            ("|x: i32| Record { x: _ }.x", true),
        ] {
            let expr =
                cel_parser::Parser::<cel_parser::AstContext>::new(cel_parser::OpLookup::new())
                    .parse_str_ast(source)
                    .unwrap();
            assert_eq!(expr_references_ident(&expr, "_"), references, "{source}");
        }
    }

    /// Verifies record values contribute dependencies, while constructor and field labels do not.
    #[test]
    fn record_filter_dependencies_only_visit_field_values() {
        let sheet = parse("sheet s { cell a: i32 = 1 filter Record { value: _ }; }");
        let diagnostics = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message().contains("unknown record type"));
        for source in [
            "sheet s { cell a: i32 = 1 filter Record { _: 1 }; }",
            "sheet s { cell a: i32 = 1 filter _ { value: 1 }; }",
        ] {
            let sheet = parse(source);
            let diagnostics =
                check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
            assert_eq!(diagnostics.len(), 1);
            assert!(diagnostics[0].message().contains("unknown record type"));
        }
    }

    /// Diagnoses an output filter returning an incompatible type.
    #[test]
    fn filter_body_type_mismatch_on_an_out_is_a_diagnostic() {
        // Mirrors `filter_body_type_mismatch_is_a_diagnostic`, but for an `out`'s filter clause:
        // body is `bool`-typed (a comparison), but `area` is declared `i32`.
        let sheet = parse("sheet s { cell width: i32 = 1; out area: i32 := width filter _ > 0; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a non-range output filter without a candidate reference.
    #[test]
    fn filter_without_underscore_on_an_out_is_a_diagnostic() {
        // Mirrors `filter_without_underscore_is_a_diagnostic`, but for an `out`'s filter clause.
        let sheet = parse("sheet s { cell width: i32 = 1; out area: i32 := width filter 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a source filter returning an incompatible type.
    #[test]
    fn filter_body_type_mismatch_on_a_source_is_a_diagnostic() {
        // Mirrors `filter_body_type_mismatch_is_a_diagnostic`, but for a `source`'s filter
        // clause: body is `bool`-typed (a comparison), but `a` is declared `i32`.
        let sheet = parse("sheet s { source a: i32 = 1 filter _ > 0; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses a non-range source filter without a candidate reference.
    #[test]
    fn filter_without_underscore_on_a_source_is_a_diagnostic() {
        // Mirrors `filter_without_underscore_is_a_diagnostic`, but for a `source`'s filter
        // clause.
        let sheet = parse("sheet s { source a: i32 = 1 filter 1; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts a filter on a tuple-valued cell.
    #[test]
    fn filter_on_a_tuple_typed_cell_is_supported() {
        let sheet = parse("sheet s { cell a: (i32, f64) = (1, 2.5) filter (_.0, _.1); }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Recognizes candidate references nested inside calls.
    #[test]
    fn filter_references_underscore_nested_inside_a_call_has_no_missing_underscore_diagnostic() {
        // `_` appears only inside an `if`'s then-branch, not as the whole body or a bare
        // operand — exercises `expr_references_ident`'s `Expr::If` arm specifically.
        let sheet = parse("sheet s { cell a: i32 = 1 filter if true { _ } else { 1 }; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Verifies filter identifier walks visit receivers and arguments, but not member labels.
    #[test]
    fn member_filter_references_are_operands_not_labels() {
        for body in ["_.accessor", "value.accessor(_)", "_.accessor()"] {
            let sheet = parse(&format!("sheet s {{ cell value: i32 = 1 filter {body}; }}"));
            assert!(
                check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new())
                    .iter()
                    .all(|error| !error.message().contains("must reference `_`")),
                "{body}"
            );
        }
        let sheet = parse("sheet s { cell value: i32 = 1 filter value._; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert!(diags.iter().any(|error| error.message().contains("cycle")));
    }

    /// Accepts a direct binding with a matching tuple-valued body.
    #[test]
    fn binding_single_tuple_typed_output_matching_body_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell a: i32; cell b: i32; cell pair: (i32, i32); \
             relationship { pair := (a, b); } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses an element mismatch in a directly assigned tuple.
    #[test]
    fn binding_single_tuple_typed_output_element_type_mismatch_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell a: i32; cell b: f64; cell pair: (i32, i32); \
             relationship { pair := (a, b); } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts matching tuple shapes in both conditional-expression arms.
    #[test]
    fn binding_single_tuple_typed_output_if_else_body_matching_both_branches_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell cond: bool; cell a: i32; cell b: i32; cell pair: (i32, i32); \
             relationship { pair := \
                 if cond { (a, b) } else { (b, a) }; \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Rejects a tuple-valued then arm against the implicit unit-valued else arm.
    #[test]
    fn binding_single_tuple_typed_output_without_else_rejects_implicit_unit() {
        let sheet = parse(
            "sheet s { cell cond: bool; cell a: i32; cell b: i32; cell pair: (i32, i32); \
             relationship { pair := \
                 if cond { (a, b) }; \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(
            diags
                .iter()
                .any(|error| error.message().contains("if branch type mismatch"))
        );
    }

    /// Accepts matching tuple shapes throughout an else-if chain.
    #[test]
    fn binding_single_tuple_typed_output_if_else_if_chain_matching_all_branches_has_no_diagnostic()
    {
        let sheet = parse(
            "sheet s { cell mode: i32; cell a: i32; cell b: i32; cell pair: (i32, i32); \
             relationship { pair := \
                 if mode == 0 { (a, b) } else if mode == 1 { (b, a) } else { (0, 0) }; \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Reports independent tuple-element mismatches from both conditional arms.
    #[test]
    fn binding_single_tuple_typed_output_if_else_body_element_mismatch_in_each_branch_is_two_diagnostics()
     {
        // Both branches use the same mismatched `c`, so a correctly recursing checker reports one
        // diagnostic per branch (2 total). The old catch-all — which never recursed into an
        // `Expr::If` at all — could only ever report exactly 1 diagnostic for the whole node
        // regardless of how many branches were wrong, so `diags.len() == 2` distinguishes the fix
        // from the bug (unlike asserting `== 1`, which both the buggy and fixed behavior satisfy
        // when only one branch mismatches).
        let sheet = parse(
            "sheet s { cell cond: bool; cell a: i32; cell c: f64; cell pair: (i32, i32); \
             relationship { pair := \
                 if cond { (a, c) } else { (a, c) }; \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 2);
    }

    /// Accepts matching destructured tuple shapes in both conditional arms.
    #[test]
    fn binding_multi_output_if_else_body_matching_both_branches_has_no_diagnostic() {
        let sheet = parse(
            "sheet s { cell cond: bool; cell a: i32; cell b: i32; cell sum: i32; cell diff: i32; \
             relationship { (sum, diff) := \
                 if cond { (a + b, a - b) } else { (a - b, a + b) }; \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses a destructured element mismatch in one conditional arm.
    #[test]
    fn binding_multi_output_if_else_body_element_mismatch_in_a_branch_is_a_diagnostic() {
        let sheet = parse(
            "sheet s { cell cond: bool; cell a: i32; cell b: i32; cell c: f64; \
             cell sum: i32; cell diff: i32; \
             relationship { (sum, diff) := \
                 if cond { (a, b) } else { (a, c) }; \
             } }",
        );
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts singleton tuple destructuring with a matching element.
    #[test]
    fn binding_single_element_tuple_destructure_has_no_diagnostic() {
        let sheet =
            parse("sheet s { cell a: i32; cell out: i32; relationship { (out,) := (a,); } }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Diagnoses the wrong element type in singleton tuple destructuring.
    #[test]
    fn binding_single_element_tuple_destructure_type_mismatch_is_a_diagnostic() {
        let sheet =
            parse("sheet s { cell a: f64; cell out: i32; relationship { (out,) := (a,); } }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Diagnoses the wrong arity in singleton tuple destructuring.
    #[test]
    fn binding_single_element_tuple_destructure_arity_mismatch_is_a_diagnostic() {
        let sheet = parse("sheet s { cell a: i32; cell out: i32; relationship { (out,) := a; } }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert_eq!(diags.len(), 1);
    }

    /// Accepts range filters without requiring a candidate placeholder.
    #[test]
    fn filter_range_inclusive_body_does_not_require_underscore() {
        let sheet = parse("sheet s { cell a: i32 filter 0..=100; }");
        let diags = check_sheet(&sheet, &TypeRegistry::new(), &cel_parser::OpLookup::new());
        assert!(diags.is_empty());
    }

    /// Range filters use their inferred endpoint identity, including callable-produced bounds.
    #[test]
    fn inferred_range_filters_agree_with_executable() {
        for source in [
            "sheet s { cell a: i32 filter (|x: i32| 0..=x)(100); }",
            "sheet s { source a: f64 = 1.0 filter 0.0..=100.0; }",
            "sheet s { out a: i32 := 1 filter (|x: i32| 0..=x)(100); }",
        ] {
            assert!(
                crate::AdamParser::new(TypeRegistry::new(), cel_parser::OpLookup::new())
                    .parse_str(source)
                    .is_ok(),
                "{source}"
            );
            let diags = check_sheet(
                &parse(source),
                &TypeRegistry::new(),
                &cel_parser::OpLookup::new(),
            );
            assert!(diags.is_empty(), "{source}: {diags:?}");
        }
        for source in [
            "sheet s { cell a: i32 filter 0.0..=100.0; }",
            "sheet s { source a: i32 = 1 filter (|x: f64| 0.0..=x)(100.0); }",
            "sheet s { out a: i32 := 1 filter 0.0..=100.0; }",
            "sheet s { cell a: i32 filter 0..100; }",
        ] {
            assert!(
                crate::AdamParser::new(TypeRegistry::new(), cel_parser::OpLookup::new())
                    .parse_str(source)
                    .is_err(),
                "{source}"
            );
            let diags = check_sheet(
                &parse(source),
                &TypeRegistry::new(),
                &cel_parser::OpLookup::new(),
            );
            assert!(!diags.is_empty(), "{source}");
        }
    }
}
