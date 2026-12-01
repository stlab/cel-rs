//! Cross-surface contracts for malformed names, deferred bounds, and source preservation.

use cel_parser::{
    AstContext, CELParser, Expr, FormatRustcStyle, OpLookup, Parser, SourceSpan, SpanContext,
};

/// Heterogeneous shifts accept the last valid bit and reject a count equal to the width.
#[test]
fn shifts_report_width_boundaries_without_wrapping() {
    for (source, expected) in [("1u8 << 7u128", 128u8), ("128u8 >> 7i128", 1u8)] {
        assert_eq!(
            CELParser::new(OpLookup::new())
                .parse_str(source)
                .unwrap()
                .call0::<u8>()
                .unwrap(),
            expected
        );
    }
    for source in ["1u8 << 8u128", "128u8 >> 8i128"] {
        assert!(
            CELParser::new(OpLookup::new())
                .parse_str(source)
                .unwrap()
                .call0::<u8>()
                .is_err(),
            "{source}"
        );
    }
}

/// Signed minima agree across runtime, retained syntax, and literal-pattern parsing.
#[test]
fn signed_literal_boundaries_agree_across_parser_surfaces() {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {$(
            for source in [
                format!("{}{}", <$ty>::MIN, stringify!($ty)),
                format!("-0x{:x}{}", <$ty>::MIN.unsigned_abs(), stringify!($ty)),
            ] {
                let expr = Parser::<AstContext>::new(OpLookup::new()).parse_str_ast(&source).unwrap();
                let mut retained = cel_parser::compile_expr(&expr, &OpLookup::new(), cel_parser::builtin_type_resolver().as_ref(), &mut |_, _, _| Ok(false)).unwrap();
                assert_eq!(retained.call0::<$ty>().unwrap(), <$ty>::MIN);
                assert_eq!(CELParser::new(OpLookup::new()).parse_str(&source).unwrap().call0::<$ty>().unwrap(), <$ty>::MIN);
                assert!(cel_parser::ty::check_expr(&expr, &|_| cel_parser::Ty::Any).1.is_empty());
                assert_eq!(cel_parser::format_expr(&expr, &source, 0), source);
                let tokens: proc_macro2::TokenStream = source.parse().unwrap();
                let mut parser = CELParser::new(OpLookup::new());
                parser.set_lex_tokens(cel_parser::lex_lexer::LexLexer::new(tokens.into_iter()).peekable());
                assert_eq!(parser.parse_literal_pattern().unwrap().call0::<$ty>().unwrap(), <$ty>::MIN);
            }
            for source in [
                format!("{}{}", <$ty>::MIN.unsigned_abs(), stringify!($ty)),
                format!("-{}{}", <$ty>::MIN.unsigned_abs().checked_add(1).unwrap(), stringify!($ty)),
            ] {
                assert!(CELParser::new(OpLookup::new()).parse_str(&source).is_err());
                assert!(Parser::<AstContext>::new(OpLookup::new()).parse_str_ast(&source).is_err());
                let tokens: proc_macro2::TokenStream = source.parse().unwrap();
                let mut parser = CELParser::new(OpLookup::new());
                parser.set_lex_tokens(cel_parser::lex_lexer::LexLexer::new(tokens.into_iter()).peekable());
                assert!(parser.parse_literal_pattern().is_err());
            }
        )*};
    }
    check!(i8, i16, i32, i64, i128, isize);
}

/// Unsuffixed minima use i32 and negation retains postfix precedence.
#[test]
fn signed_minima_preserve_default_width_and_postfix_precedence() {
    assert_eq!(
        CELParser::new(OpLookup::new())
            .parse_str("-2147483648")
            .unwrap()
            .call0::<i32>()
            .unwrap(),
        i32::MIN
    );
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast("-127i8.member()")
        .unwrap();
    assert!(matches!(expr, Expr::Op { name, operands, .. }
        if name == "-" && matches!(&operands[0], Expr::Member { .. })));
    assert!(
        Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast("-128i8.member()")
            .is_err()
    );
    let source = "(-128i8).member()";
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast(source)
        .unwrap();
    assert!(matches!(expr, Expr::Member { .. }));
    assert_eq!(cel_parser::format_expr(&expr, source, 0), source);
}

/// Ordinary negative literals still dispatch through a registered unary operator.
#[test]
fn negative_literals_preserve_custom_unary_dispatch() {
    for retained in [false, true] {
        let mut lookup = OpLookup::new();
        lookup.push_scope(|name, segment, arity, _| {
            if name == "-" && arity == 1 {
                segment.op1(|value: i32| value)?;
                return Ok(true);
            }
            Ok(false)
        });
        let mut segment = if retained {
            let expr = Parser::<AstContext>::new(OpLookup::new())
                .parse_str_ast("-1i32")
                .unwrap();
            cel_parser::compile_expr(
                &expr,
                &lookup,
                cel_parser::builtin_type_resolver().as_ref(),
                &mut |_, _, _| Ok(false),
            )
            .unwrap()
        } else {
            CELParser::new(lookup).parse_str("-1i32").unwrap()
        };
        assert_eq!(segment.call0::<i32>().unwrap(), 1);
    }
}

/// Postfix operations run before an unparenthesized negation.
#[test]
fn signed_literal_postfix_precedence_is_preserved_at_runtime() {
    for (source, expected) in [("-1i32.member()", -42), ("(-2147483648).member()", 42)] {
        let mut lookup = OpLookup::new();
        lookup.push_scope(|name, segment, arity, _| {
            if name == "member" && arity == 1 {
                segment.op1(|_: i32| 42i32)?;
                return Ok(true);
            }
            Ok(false)
        });
        assert_eq!(
            CELParser::new(lookup)
                .parse_str(source)
                .unwrap()
                .call0::<i32>()
                .unwrap(),
            expected
        );
    }
}

/// Duplicate parameters are malformed syntax, independently of parameter types or use.
#[test]
fn duplicate_parameters_are_rejected_by_both_parsers() {
    for source in ["|x: i32, x: bool| x", "|x: i32, x: i32| 1"] {
        assert!(
            CELParser::new(OpLookup::new()).parse_str(source).is_err(),
            "{source}"
        );
        assert!(
            Parser::<AstContext>::new(OpLookup::new())
                .parse_str_ast(source)
                .is_err(),
            "{source}"
        );
    }
}

/// Reserved value names cannot become parameters or ordinary references.
#[test]
fn reserved_value_names_are_rejected() {
    for source in [
        "|else: i32| else",
        "|as: i32| as",
        "|if: i32| 1",
        "else",
        "as",
    ] {
        assert!(
            Parser::<AstContext>::new(OpLookup::new())
                .parse_str_ast(source)
                .is_err(),
            "{source}"
        );
    }
}

/// Both parser targets retain the reserved identifier's complete source range.
///
/// - Complexity: Includes both parser targets' traversal and emission costs for `source`.
fn assert_reserved_value_name_range(source: &str, start: usize, end: usize) {
    [
        CELParser::new(OpLookup::new()).parse_str(source).err(),
        Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(source)
            .err(),
    ]
    .into_iter()
    .for_each(|error| {
        let error = error.expect("reserved value name must be rejected");
        assert!(error.message().contains("reserved keyword"));
        assert_eq!(
            (error.span().start(), error.span().end()),
            (
                proc_macro2::LineColumn {
                    line: 1,
                    column: start,
                },
                proc_macro2::LineColumn {
                    line: 1,
                    column: end,
                },
            ),
            "{source}"
        );
    });
}

/// A following token does not steal the reserved identifier's diagnostic range.
#[test]
fn reserved_value_name_error_precedes_another_token() {
    assert_reserved_value_name_range("else + 1", 0, 4);
}

/// End of input does not replace a reserved identifier's range with a call-site span.
#[test]
fn reserved_value_name_error_at_eof_keeps_full_range() {
    assert_reserved_value_name_range("1 + else", 4, 8);
}

/// Syntax retains every representable tuple index while execution validates bounds.
#[test]
fn maximum_tuple_index_is_deferred_without_a_sentinel_collision() {
    let source = format!("value.{}", usize::MAX);
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast(&source)
        .unwrap();
    assert!(matches!(
        expr,
        Expr::TupleIndex {
            index: usize::MAX,
            ..
        }
    ));
    let (_, diagnostics) =
        cel_parser::ty::check_expr(&expr, &|_| cel_parser::Ty::Tuple(vec![cel_parser::Ty::I32]));
    assert!(!diagnostics.is_empty());
    assert!(
        CELParser::new(OpLookup::new())
            .parse_str(&format!("(1,).{}", usize::MAX))
            .is_err()
    );
}

/// Formatting preserves annotation and tuple-suffix comments exactly once and stays stable.
#[test]
fn comments_in_types_and_tuple_suffixes_survive_formatting() {
    for source in [
        "[1]: /* keep */ [i32]",
        "[1]: [/* keep */ i32]",
        "|x: [/* keep */ i32]| x",
        "(1,). /* keep */ 0",
        "|x: [// keep\n i32]| x",
        "[1]: [/* 外 /* keep */ */ i32]",
        "[1]: (/* keep */ [i32])",
        "[1]: ([i32] /* keep */)",
        "|x: (/* keep */ i32)| x",
        "|x: (i32 /* keep */), y: i32| x",
    ] {
        let parse = |text: &str| {
            Parser::<AstContext>::new(OpLookup::new())
                .parse_str_ast(text)
                .unwrap()
        };
        let formatted = cel_parser::format_expr(&parse(source), source, 0);
        assert_eq!(
            formatted.matches("keep").count(),
            1,
            "{source} -> {formatted}"
        );
        assert_eq!(
            cel_parser::format_expr(&parse(&formatted), &formatted, 0),
            formatted
        );
    }
}

/// Formatting preserves multiple type and suffix comments in source order without changing values.
#[test]
fn comment_order_and_execution_survive_formatting() {
    let source = "(|x: (/* first */ i32 /* second */)| (x,). /* third */ 0)(11)";
    let parse = |text: &str| {
        Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(text)
            .unwrap()
    };
    let formatted = cel_parser::format_expr(&parse(source), source, 0);
    let mut previous = 0;
    for marker in ["first", "second", "third"] {
        assert_eq!(formatted.matches(marker).count(), 1);
        let next = formatted.find(marker).unwrap();
        assert!(next > previous);
        previous = next;
    }
    assert_eq!(
        CELParser::new(OpLookup::new())
            .parse_str(&formatted)
            .unwrap()
            .call0::<i32>()
            .unwrap(),
        11
    );
    assert_eq!(
        cel_parser::format_expr(&parse(&formatted), &formatted, 0),
        formatted
    );
}

/// Textual context outside location wrappers cannot hide the operation failure.
#[test]
fn nested_textual_error_context_preserves_the_failure() {
    let error = anyhow::anyhow!("arithmetic overflow")
        .context(SpanContext::new(SourceSpan::new(1, 0, 1, 1)))
        .context("inner operation")
        .context(SpanContext::new(SourceSpan::new(1, 0, 1, 1)))
        .context("outer operation");
    let rendered =
        error.format_rustc_style("1", "test.cel", 1, &annotate_snippets::Renderer::plain());
    assert!(
        rendered.contains("error: arithmetic overflow"),
        "{rendered}"
    );
    assert!(rendered.contains("test.cel"), "{rendered}");
}

/// Hand-built closures receive the same duplicate-name diagnostic as parsed closures.
#[test]
fn hand_built_duplicate_parameters_are_rejected() {
    let mut expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast("|x: i32, y: bool| x")
        .unwrap();
    let Expr::Closure { params, .. } = &mut expr else {
        unreachable!()
    };
    params[1].name = "x".to_owned();
    let (_, diagnostics) = cel_parser::ty::check_expr(&expr, &|_| cel_parser::Ty::Any);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.to_string().contains("duplicate"))
    );
    assert!(
        cel_parser::compile_expr(
            &expr,
            &OpLookup::new(),
            cel_parser::builtin_type_resolver().as_ref(),
            &mut |_, _, _| Ok(false)
        )
        .is_err()
    );
}

/// A real identifier named `range_full` does not become range syntax.
#[test]
fn range_full_identifier_and_operator_keep_distinct_spelling() {
    for source in ["range_full", ".."] {
        let expr = Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(source)
            .unwrap();
        assert_eq!(cel_parser::format_expr(&expr, source, 0), source);
    }
}

/// Full-range syntax remains an operator without recoverable source spelling.
#[test]
fn range_full_syntax_has_distinct_ast_identity() {
    for source in ["range_full", ".."] {
        let mut expr = Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(source)
            .unwrap();
        match (&mut expr, source) {
            (Expr::Ident { name, span }, "range_full") => {
                assert_eq!(name, "range_full");
                *span = cel_parser::ExprSpan {
                    start: proc_macro2::Span::call_site(),
                    end: proc_macro2::Span::call_site(),
                };
            }
            (
                Expr::Op {
                    name,
                    operands,
                    span,
                },
                "..",
            ) => {
                assert_eq!(name, "range_full");
                assert!(operands.is_empty());
                *span = cel_parser::ExprSpan {
                    start: proc_macro2::Span::call_site(),
                    end: proc_macro2::Span::call_site(),
                };
            }
            _ => panic!("incorrect AST identity for {source}: {expr:?}"),
        }
        assert_eq!(cel_parser::format_expr(&expr, "", 0), source);
    }
}

/// External identifier resolution does not replace full-range operator syntax.
#[test]
fn compiled_range_full_operator_bypasses_external_identifier_resolution() {
    for source in ["range_full", ".."] {
        let expr = Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(source)
            .unwrap();
        let mut resolved = false;
        let mut segment = cel_parser::compile_expr(
            &expr,
            &OpLookup::new(),
            cel_parser::builtin_type_resolver().as_ref(),
            &mut |name, segment, _| {
                assert_eq!(name, "range_full");
                resolved = true;
                segment.just(42i32);
                Ok(true)
            },
        )
        .unwrap();
        if source == "range_full" {
            assert!(resolved);
            assert_eq!(segment.call0::<i32>().unwrap(), 42);
        } else {
            assert!(!resolved);
            assert_eq!(segment.call0::<std::ops::RangeFull>().unwrap(), ..);
        }
    }
}

/// Nested noncapturing closures cannot infer captured formals as their own result.
#[test]
fn nested_closure_checking_does_not_capture_outer_formals() {
    let source = "|x: i32| || x";
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast(source)
        .unwrap();
    let (ty, _) = cel_parser::ty::check_expr(&expr, &|_| cel_parser::Ty::F64);
    assert_eq!(
        ty,
        cel_parser::Ty::Callable(
            vec![cel_parser::Ty::I32],
            Box::new(cel_parser::Ty::Callable(
                vec![],
                Box::new(cel_parser::Ty::Any)
            ))
        )
    );
    assert!(CELParser::new(OpLookup::new()).parse_str(source).is_err());
    assert!(
        cel_parser::compile_expr(
            &expr,
            &OpLookup::new(),
            cel_parser::builtin_type_resolver().as_ref(),
            &mut |_, _, _| Ok(false)
        )
        .is_err()
    );
}
