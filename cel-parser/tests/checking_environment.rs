//! Exercises callback-free checking and catalog-owned nominal identities.

use cel_parser::checking::{
    CheckingBuilder, CheckingEnvironment, MetadataAvailability, check_expr_with_environment,
};
use cel_parser::{
    AstContext, OpLookup, OperationSignature, Parser, RecordField, RecordSchema, ResolvedLeafType,
    Ty,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Supplies a distinct host leaf.
#[derive(Clone, Debug)]
struct First;
/// Supplies a second leaf with the same layout.
#[derive(Clone)]
struct Second;
/// Supplies a function marker.
#[derive(Clone)]
struct Function;

/// Visits every generic argument and distinguishes invalid syntax from unavailable leaves.
#[test]
fn task7_independent_annotation_findings_do_not_short_circuit() {
    let env = CheckingBuilder::new().finish().unwrap();
    let annotation = cel_parser::CELParser::new(OpLookup::new())
        .parse_type_expr_str("Opaque(Missing, Fn(i32, Absent), Other)")
        .unwrap();
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        let report = env.check_annotation(&annotation, availability);
        assert_eq!(report.value, Ty::Any);
        assert_eq!(
            report.diagnostics.len(),
            if availability == MetadataAvailability::Complete {
                4
            } else {
                1
            },
            "{:?}",
            report.diagnostics,
        );
        assert_eq!(
            report.incomplete.len(),
            if availability == MetadataAvailability::Unavailable {
                3
            } else {
                0
            },
        );
    }
}

/// Retains annotation structure and all independently unresolved leaves.
#[test]
fn task7_partial_annotations_preserve_siblings_and_consumers() {
    let env = CheckingBuilder::new().finish().unwrap();
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        let annotation = cel_parser::CELParser::new(OpLookup::new())
            .parse_type_expr_str("([Missing], Fn((Other, bool), [Absent]))")
            .unwrap();
        assert!(
            annotation
                .resolve(cel_parser::builtin_type_resolver().as_ref())
                .is_err()
        );
        let report = env.check_annotation(&annotation, availability);
        assert_eq!(
            report.value,
            Ty::Tuple(vec![
                Ty::Array(Box::new(Ty::Any)),
                Ty::Callable(
                    vec![Ty::Any, Ty::Bool],
                    Box::new(Ty::Array(Box::new(Ty::Any)))
                )
            ])
        );
        assert_eq!(
            report.diagnostics.len(),
            if availability == MetadataAvailability::Complete {
                3
            } else {
                0
            }
        );
        assert_eq!(
            report.incomplete.len(),
            if availability == MetadataAvailability::Unavailable {
                3
            } else {
                0
            }
        );
        for (source, finding) in [
            (
                "(|x: (Missing, bool)| x.1 + 1i32)((0i32, true))",
                "`+` is not defined",
            ),
            (
                "(|x: [[(Missing, bool)]]| x)([[(0i32, 1i32)]])",
                "callable argument type mismatch",
            ),
            (
                "(|f: Fn((Missing, bool), i32)| f(0i32, 1i32))(|a: i32, b: bool| 1i32)",
                "callable argument type mismatch",
            ),
            (
                "[(0i32, 1i32)]: [(Missing, bool)]",
                "array elements must match",
            ),
        ] {
            let expr = Parser::<AstContext>::new(OpLookup::new())
                .parse_str_ast(source)
                .unwrap_or_else(|error| panic!("{source}: {error:?}"));
            let report = check_expr_with_environment(&expr, &|_| None, &env, availability);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|e| e.message().contains(finding)),
                "{source}: {:?}",
                report.diagnostics
            );
            assert_eq!(
                report
                    .diagnostics
                    .iter()
                    .chain(&report.incomplete)
                    .filter(|e| e.message().contains("unknown type"))
                    .count(),
                1,
                "{source}: {:?}",
                report.diagnostics
            );
            let (_, legacy) = cel_parser::ty::check_expr_with_type_resolver(
                &expr,
                &|_| Ty::Any,
                cel_parser::builtin_type_resolver().as_ref(),
                &OpLookup::new(),
            );
            assert!(
                legacy.iter().any(|e| e.message().contains(finding)),
                "{source}: {legacy:?}"
            );
        }
    }
}

/// Separates sound partial result shapes from validity and metadata completeness.
#[test]
fn partial_result_shapes_do_not_certify_expression_validity() {
    let environment = CheckingBuilder::new().finish().unwrap();
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        for (source, expected) in [
            ("missing && true", Ty::Bool),
            ("missing as bool", Ty::Bool),
            ("(missing, true)", Ty::Tuple(vec![Ty::Any, Ty::Bool])),
            ("1 + true", Ty::Any),
            ("(1 + true, false)", Ty::Tuple(vec![Ty::Any, Ty::Bool])),
        ] {
            let expr = Parser::<AstContext>::new(OpLookup::new())
                .parse_str_ast(source)
                .unwrap();
            let report = check_expr_with_environment(&expr, &|_| None, &environment, availability);
            assert_eq!(report.value, expected, "{source}");
            if source.contains("missing") && availability == MetadataAvailability::Unavailable {
                assert!(
                    report.diagnostics.is_empty(),
                    "{source}: {:?}",
                    report.diagnostics
                );
                assert_eq!(report.incomplete.len(), 1);
            } else {
                assert_eq!(
                    report.diagnostics.len(),
                    1,
                    "{source}: {:?}",
                    report.diagnostics
                );
                assert!(report.incomplete.is_empty());
            }
        }
    }
}

/// Checks a parsed source against an owned catalog.
fn check(
    source: &str,
    environment: &CheckingEnvironment,
    resolve: &dyn Fn(&str) -> Option<Ty>,
) -> cel_parser::checking::CheckingReport<Ty> {
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast(source)
        .unwrap();
    check_expr_with_environment(&expr, resolve, environment, MetadataAvailability::Complete)
}

/// Aliases share identity, but equal layouts and independent imports do not.
#[test]
fn nominal_aliases_unify_but_distinct_leaves_and_catalogs_do_not() {
    let first = ResolvedLeafType::leaf::<First>("First").unwrap();
    let second = ResolvedLeafType::leaf::<Second>("Second").unwrap();
    let mut builder = CheckingBuilder::new();
    builder.register_type("First", &first, true).unwrap();
    builder.register_type("Alias", &first, true).unwrap();
    builder.register_type("Second", &second, false).unwrap();
    let env = builder.finish().unwrap();
    let imported = CheckingEnvironment::from_description(env.description().clone()).unwrap();
    let ty = env.resolve_type("First").unwrap();
    assert_eq!(ty, env.resolve_type("Alias").unwrap());
    assert!(ty.unifies_with(&env.resolve_type("Alias").unwrap()));
    assert!(!ty.unifies_with(&env.resolve_type("Second").unwrap()));
    assert!(!ty.unifies_with(&imported.resolve_type("First").unwrap()));
    assert_eq!(ty.clone(), ty);
}

/// Records, receiver-first dispatch, and marker aliases preserve recursive shapes.
#[test]
fn registered_records_members_and_function_aliases_keep_complete_shapes() {
    let first = ResolvedLeafType::leaf::<First>("First").unwrap();
    let i32_ty = ResolvedLeafType::leaf::<i32>("i32").unwrap();
    let nested = cel_parser::CELParser::new(OpLookup::new())
        .parse_type_expr_str("([(i32,)], Fn((i32,), [i32]))")
        .unwrap()
        .resolve(cel_parser::builtin_type_resolver().as_ref())
        .unwrap();
    let mut lookup = OpLookup::new();
    lookup.register_function("extract", Function).unwrap();
    lookup
        .register_record(RecordSchema {
            ty: first.clone(),
            fields: vec![RecordField {
                name: "value",
                ty: nested.clone(),
            }],
            emit: Box::new(|_, _, _, _| panic!("constructor executed")),
        })
        .unwrap();
    lookup
        .register_operation(OperationSignature {
            name: "extract",
            operands: vec![first.into(), i32_ty.into()],
            result: nested,
            emit: Box::new(|_, _| panic!("operation executed")),
        })
        .unwrap();
    let mut duplicate = CheckingBuilder::new();
    duplicate.register_lookup(&lookup).unwrap();
    assert!(duplicate.register_lookup(&lookup).is_err());
    let mut builder = CheckingBuilder::new();
    builder.register_lookup(&lookup).unwrap();
    let env = builder.finish().unwrap();
    let env = CheckingEnvironment::from_description(env.description().clone()).unwrap();
    let record = "First { value: ([(1i32,)], |x: i32| [x]) }";
    let report = check(&format!("{record}.extract(1i32)"), &env, &|_| None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(
        report.value,
        Ty::Tuple(vec![
            Ty::Array(Box::new(Ty::Tuple(vec![Ty::I32]))),
            Ty::Callable(vec![Ty::I32], Box::new(Ty::Array(Box::new(Ty::I32))))
        ])
    );
    let marker = check("extract", &env, &|_| None).value;
    let alias = check(&format!("alias({record}, 1i32)"), &env, &|name| {
        (name == "alias").then(|| marker.clone())
    });
    assert_eq!(alias.value, report.value);
    assert!(alias.diagnostics.is_empty());
    assert!(
        !check(&format!("extract(1i32, {record})"), &env, &|_| None)
            .diagnostics
            .is_empty()
    );
    assert!(
        !check("First { value: ([(true,)], |x: i32| [x]) }", &env, &|_| {
            None
        })
        .diagnostics
        .is_empty()
    );
}

/// Missing host facts are incomplete only when metadata is unavailable.
#[test]
fn unknown_metadata_is_incomplete_but_authoritative_unknowns_are_errors() {
    let env = CheckingBuilder::new().finish().unwrap();
    for source in [
        "missing",
        "missing(1i32)",
        "1i32.missing()",
        "Missing { value: 1i32 }",
        "[]: [Missing]",
        "1i32 as Missing",
    ] {
        let expr = Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(source)
            .unwrap();
        let complete =
            check_expr_with_environment(&expr, &|_| None, &env, MetadataAvailability::Complete);
        assert!(!complete.diagnostics.is_empty(), "{source}");
        assert!(complete.incomplete.is_empty());
        let unavailable =
            check_expr_with_environment(&expr, &|_| None, &env, MetadataAvailability::Unavailable);
        assert!(!unavailable.incomplete.is_empty(), "{source}");
    }
    let report = check("declared", &env, &|_| Some(Ty::Any));
    assert!(report.diagnostics.is_empty());
    let report = check("if true { 1i32 } else { false }", &env, &|_| None);
    assert!(!report.diagnostics.is_empty());
}

/// Projection reads signatures without probing host callbacks or opaque scopes.
#[test]
fn projection_does_not_invoke_emitters_and_rejects_callback_only_scopes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let mut lookup = OpLookup::new();
    lookup.register_function("make", Function).unwrap();
    lookup
        .register_operation(OperationSignature {
            name: "make",
            operands: vec![],
            result: ResolvedLeafType::leaf::<First>("First").unwrap().into(),
            emit: Box::new(move |_, _| {
                observed.fetch_add(1, Ordering::SeqCst);
                anyhow::bail!("unexpected emitter")
            }),
        })
        .unwrap();
    let mut builder = CheckingBuilder::new();
    builder.register_lookup(&lookup).unwrap();
    let env = builder.finish().unwrap();
    assert!(check("make()", &env, &|_| None).diagnostics.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let observed = calls.clone();
    lookup.push_scope(move |_, _, _, _| {
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(false)
    });
    assert!(CheckingBuilder::new().register_lookup(&lookup).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    lookup.pop_scope();
    let observed = calls.clone();
    lookup.push_library_scope(move |_, _, _, _| {
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(false)
    });
    assert!(CheckingBuilder::new().register_lookup(&lookup).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let mut legacy = OpLookup::new();
    legacy.register_tuple_op(cel_parser::op_table::TupleOpSignature {
        name: "first".into(),
        shape: vec![std::any::TypeId::of::<i32>()],
        tuple_operand_index: 0,
        operand_type_ids: vec![],
        op_fn: |segment, _| segment.tuple_index(0),
    });
    assert!(CheckingBuilder::new().register_lookup(&legacy).is_err());
}

/// Function names and type names occupy independent namespaces.
#[test]
fn function_names_do_not_replace_type_aliases() {
    let mut lookup = OpLookup::new();
    lookup.register_function("First", Function).unwrap();
    lookup
        .register_record(RecordSchema {
            ty: ResolvedLeafType::leaf::<First>("First").unwrap(),
            fields: vec![],
            emit: Box::new(|_, _, _, _| panic!("constructor executed")),
        })
        .unwrap();
    let mut builder = CheckingBuilder::new();
    builder.register_lookup(&lookup).unwrap();
    let env = builder.finish().unwrap();
    assert!(check("First {}", &env, &|_| None).diagnostics.is_empty());
    assert_ne!(
        check("First", &env, &|_| None).value,
        env.resolve_type("First").unwrap()
    );
}

/// Concrete generic registrations match resolved argument identities, not alias spelling.
#[test]
fn concrete_generic_aliases_preserve_argument_identity() {
    let mut builder = CheckingBuilder::new();
    builder
        .register_type(
            "Integer",
            &ResolvedLeafType::leaf::<i32>("i32").unwrap(),
            true,
        )
        .unwrap();
    let integer = ResolvedLeafType::leaf::<i32>("Integer").unwrap();
    let handle = ResolvedLeafType::leaf::<First>("Handle(Integer)").unwrap();
    builder
        .register_type_function("Handle", &[integer.clone().into()], &handle)
        .unwrap();
    builder
        .register_type(
            "Handle(Integer)",
            &ResolvedLeafType::leaf::<First>("Handle(Integer)").unwrap(),
            false,
        )
        .unwrap();
    let wrapper = "Wrapper([Handle(Integer)], Fn((Integer,), Handle(Integer)))";
    builder
        .register_type_function(
            "Wrapper",
            &[
                cel_parser::ResolvedType::Array {
                    element: Box::new(handle.clone().into()),
                },
                cel_parser::ResolvedType::Callable {
                    parameters: vec![integer.into()],
                    result: Box::new(handle.into()),
                },
            ],
            &ResolvedLeafType::leaf::<Second>("Second").unwrap(),
        )
        .unwrap();
    builder
        .register_type(
            wrapper,
            &ResolvedLeafType::leaf::<Second>("Second").unwrap(),
            false,
        )
        .unwrap();
    builder
        .register_type_function(
            "Empty",
            &[],
            &ResolvedLeafType::leaf::<Second>("Second").unwrap(),
        )
        .unwrap();
    builder
        .register_type(
            "Empty()",
            &ResolvedLeafType::leaf::<Second>("Second").unwrap(),
            false,
        )
        .unwrap();
    let env = builder.finish().unwrap();
    let report = check("[]: [Handle(i32)]", &env, &|_| None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(
        report.value,
        Ty::Array(Box::new(env.resolve_type("Handle(Integer)").unwrap()))
    );
    assert!(
        !check("[]: [Handle(bool)]", &env, &|_| None)
            .diagnostics
            .is_empty()
    );
    let nested = check(
        "[]: [Wrapper([Handle(i32)], Fn((i32,), Handle(Integer)))]",
        &env,
        &|_| None,
    );
    assert!(nested.diagnostics.is_empty(), "{:?}", nested.diagnostics);
    assert_eq!(
        nested.value,
        Ty::Array(Box::new(env.resolve_type(wrapper).unwrap()))
    );
    assert!(check("[]: [Empty]", &env, &|_| None).diagnostics.is_empty());
}

/// Projects retained descriptors and preserves finite overload identity without callbacks.
#[test]
fn type_function_identity_and_overload_contract() {
    use cel_parser::{ResolvedType, TypeResolver, type_functions::TypeFunctionRegistry};
    let first = ResolvedLeafType::leaf::<First>("Same").unwrap();
    let second = ResolvedLeafType::leaf::<Second>("Same").unwrap();
    let integer = ResolvedType::from(ResolvedLeafType::leaf::<i32>("Integer").unwrap());
    let array = ResolvedType::Array {
        element: Box::new(integer.clone()),
    };
    let tuple = ResolvedType::Tuple {
        elements: vec![array.clone(), integer.clone()],
    };
    let callable = ResolvedType::Callable {
        parameters: vec![tuple.clone()],
        result: Box::new(array.clone()),
    };
    let mut functions = TypeFunctionRegistry::new();
    for (arguments, result) in [
        (vec![], &first),
        (vec![integer.clone()], &first),
        (vec![array.clone()], &first),
        (vec![tuple.clone()], &first),
        (vec![callable.clone()], &second),
        (vec![first.clone().into()], &second),
        (vec![second.clone().into()], &first),
        (vec![integer.clone(), array], &second),
    ] {
        functions
            .register("Apply", &arguments, result.clone())
            .unwrap();
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let runtime_functions = functions.clone();
    let resolver = move |name: &str, arguments: &[ResolvedType]| {
        count.fetch_add(1, Ordering::Relaxed);
        runtime_functions.resolve(
            name,
            &arguments
                .iter()
                .map(ResolvedType::identity)
                .collect::<Vec<_>>(),
        )
    };
    assert!(resolver.resolve_named_type("Apply", &[]).is_some());
    calls.store(0, Ordering::Relaxed);
    let mut lookup = OpLookup::new();
    let count = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "host",
            operands: vec![],
            result: integer.clone(),
            emit: Box::new(move |segment, _| {
                count.fetch_add(1, Ordering::Relaxed);
                segment.op0(|| 1_i32);
                Ok(())
            }),
        })
        .unwrap();
    let mut builder = CheckingBuilder::new();
    builder
        .register_type(
            "Integer",
            match &integer {
                ResolvedType::Scalar(leaf) => leaf,
                _ => unreachable!(),
            },
            false,
        )
        .unwrap();
    builder.register_type("First", &first, false).unwrap();
    builder.register_type("Second", &second, false).unwrap();
    builder.register_type_functions(&functions).unwrap();
    builder.register_type_functions(&functions).unwrap();
    assert!(
        builder
            .register_type_function("Apply", &[integer], &second)
            .is_err()
    );
    builder.register_lookup(&lookup).unwrap();
    let environment = builder.finish().unwrap();
    let imported =
        CheckingEnvironment::from_description(environment.description().clone()).unwrap();
    for environment in [&environment, &imported] {
        for (source, accepted) in [
            ("[]: [Apply()]", true),
            ("[]: [Apply]", true),
            ("[]: [Apply(Integer)]", true),
            ("[]: [Apply(i32)]", true),
            ("[]: [Apply([Integer])]", true),
            ("[]: [Apply(([Integer], i32))]", true),
            ("[]: [Apply(Fn((([i32], i32),), [Integer]))]", true),
            ("[]: [Apply(Apply(i32))]", true),
            ("[]: [Apply(i32, [i32])]", true),
            ("[]: [Apply(First)]", true),
            ("[]: [Apply(Second)]", true),
            ("[]: [Apply(u32)]", false),
            ("[]: [Apply([u32])]", false),
            ("[]: [Apply(i32, i32)]", false),
            ("[]: [Apply(i32, i32, i32)]", false),
            ("[]: [Missing(i32)]", false),
        ] {
            let report = check(source, environment, &|_| None);
            assert_eq!(
                report.diagnostics.is_empty(),
                accepted,
                "{source}: {:?}",
                report.diagnostics
            );
            assert!(report.incomplete.is_empty());
        }
        assert_ne!(
            check("[]: [Apply(First)]", environment, &|_| None).value,
            check("[]: [Apply(Second)]", environment, &|_| None).value,
        );
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

/// Gives shared result identities deterministic names across signature insertion orders.
#[test]
fn type_function_projection_order_is_canonical() {
    let mut descriptions = Vec::new();
    for reverse in [false, true] {
        let mut builder = CheckingBuilder::new();
        let alpha = ResolvedLeafType::leaf::<First>("Alpha").unwrap();
        let zeta = ResolvedLeafType::leaf::<First>("Zeta").unwrap();
        let signatures = [("MakeAlpha", alpha), ("MakeZeta", zeta)];
        for index in if reverse { [1, 0] } else { [0, 1] } {
            let (name, result) = &signatures[index];
            builder.register_type_function(name, &[], result).unwrap();
        }
        descriptions.push(builder.finish().unwrap().description().clone());
    }
    assert_eq!(descriptions[0], descriptions[1]);
}

/// Reconciles repeated-key result and nested operand descriptors independently of alias order.
#[test]
fn repeated_type_function_descriptors_project_canonically() {
    use cel_parser::{ResolvedType, type_functions::TypeFunctionRegistry};
    use cel_runtime::{ValueType, value_type::Leaf};
    let mut catalogs = Vec::new();
    for reverse in [false, true] {
        let arguments = [
            ResolvedLeafType::new("AlphaOperand", ValueType::cloneable_leaf::<First>()),
            ResolvedLeafType::new(
                "ZetaOperand",
                ValueType::leaf::<First>()
                    .with_debug::<Leaf<First>>()
                    .unwrap(),
            ),
        ];
        let results = [
            ResolvedLeafType::new("AlphaResult", ValueType::cloneable_leaf::<Second>()),
            ResolvedLeafType::leaf::<Second>("ZetaResult").unwrap(),
        ];
        let mut functions = TypeFunctionRegistry::new();
        for index in if reverse { [1, 0] } else { [0, 1] } {
            let argument = ResolvedType::from(arguments[index].clone());
            let nested = ResolvedType::Tuple {
                elements: vec![
                    ResolvedType::Array {
                        element: Box::new(argument.clone()),
                    },
                    ResolvedType::Callable {
                        parameters: vec![argument.clone()],
                        result: Box::new(argument),
                    },
                ],
            };
            functions
                .register("Make", &[nested], results[index].clone())
                .unwrap();
        }
        let mut builder = CheckingBuilder::new();
        builder.register_type_functions(&functions).unwrap();
        let environment = builder.finish().unwrap();
        for (name, debug) in [("AlphaOperand", true), ("AlphaResult", false)] {
            let leaf = environment
                .description()
                .types
                .iter()
                .find(|ty| ty.name == name)
                .unwrap_or_else(|| panic!("missing effective {name}"));
            assert!(leaf.capabilities.cloneable);
            assert_eq!(leaf.capabilities.debuggable, debug);
        }
        catalogs.push(environment.description().clone());
    }
    assert_eq!(catalogs[0], catalogs[1]);
}

/// Rejects alias/zero-operand collisions in either registration order.
#[test]
fn zero_operand_type_function_alias_conflicts_are_rejected() {
    let first = ResolvedLeafType::leaf::<First>("First").unwrap();
    let second = ResolvedLeafType::leaf::<Second>("Second").unwrap();
    for alias_first in [false, true] {
        let mut builder = CheckingBuilder::new();
        if alias_first {
            builder.register_type("Maker", &first, false).unwrap();
            assert!(
                builder
                    .register_type_function("Maker", &[], &second)
                    .is_err()
            );
            builder
                .register_type_function("Maker", &[], &first)
                .unwrap();
        } else {
            builder
                .register_type_function("Maker", &[], &first)
                .unwrap();
            assert!(builder.register_type("Maker", &second, false).is_err());
            builder.register_type("Maker", &first, false).unwrap();
        }
        let environment = builder.finish().unwrap();
        let mut description = environment.description().clone();
        assert!(CheckingEnvironment::from_description(description.clone()).is_ok());
        let other_id = description
            .types
            .iter()
            .find(|ty| ty.primitive.as_deref() == Some("bool"))
            .unwrap()
            .id;
        description
            .type_functions
            .iter_mut()
            .find(|signature| signature.name == "Maker")
            .unwrap()
            .result = cel_parser::checking::CheckingType::Leaf(other_id);
        assert!(CheckingEnvironment::from_description(description).is_err());
    }
}

/// Rejects invalid direct registrations before publishing incomplete type metadata.
#[test]
fn type_function_builder_rejects_invalid_descriptors() {
    let mut builder = CheckingBuilder::new();
    let valid = ResolvedLeafType::leaf::<i32>("Integer").unwrap();
    let invalid = ResolvedLeafType::new(
        "Owner",
        cel_runtime::ValueType::leaf::<cel_runtime::OwnedValue>(),
    );
    assert!(
        builder
            .register_type_function("Apply", &[], &invalid)
            .is_err()
    );
    assert!(
        builder
            .register_type_function("Apply", &[invalid.into()], &valid)
            .is_err()
    );
    for name in ["", "Fn", "Apply(i32)", "two words"] {
        assert!(builder.register_type_function(name, &[], &valid).is_err());
    }
    let mut description = builder.finish().unwrap().description().clone();
    let mut shape = cel_parser::checking::CheckingType::Tuple(vec![]);
    for _ in 0..129 {
        shape = cel_parser::checking::CheckingType::Array(Box::new(shape));
    }
    description.type_functions[0].arguments = vec![shape];
    let error = CheckingEnvironment::from_description(description)
        .err()
        .unwrap();
    assert!(error.to_string().contains("maximum depth 128"));
}

/// Import validates references, primitive invariants, uniqueness, and structural depth.
#[test]
fn malformed_catalogs_are_rejected_before_use() {
    use cel_parser::checking::{CheckingType, FunctionDescription, OperationDescription};
    let description = CheckingBuilder::new()
        .finish()
        .unwrap()
        .description()
        .clone();
    let mut invalid = Vec::new();
    let mut copy = description.clone();
    copy.builtin_contract = 999;
    invalid.push(copy);
    let mut copy = description.clone();
    copy.types.push(copy.types[0].clone());
    invalid.push(copy);
    let mut copy = description.clone();
    let duplicate = copy.types[0].name.clone();
    copy.types[1].aliases.push(duplicate);
    invalid.push(copy);
    let mut copy = description.clone();
    copy.types[0].range_element = Some(u32::MAX);
    invalid.push(copy);
    let mut copy = description.clone();
    copy.operations.push(OperationDescription {
        name: "broken".into(),
        operands: vec![],
        result: CheckingType::Leaf(u32::MAX),
    });
    invalid.push(copy);
    let mut copy = description.clone();
    copy.functions.push(FunctionDescription {
        name: "broken".into(),
        marker: u32::MAX,
    });
    invalid.push(copy);
    let mut copy = description.clone();
    let mut nested = CheckingType::Leaf(copy.types[0].id);
    for _ in 0..130 {
        nested = CheckingType::Array(Box::new(nested));
    }
    copy.operations.push(OperationDescription {
        name: "deep".into(),
        operands: vec![],
        result: nested,
    });
    invalid.push(copy);
    let mut copy = description.clone();
    copy.types
        .retain(|ty| ty.primitive.as_deref() != Some("i32"));
    invalid.push(copy);
    let mut copy = description.clone();
    copy.types.clear();
    invalid.push(copy);
    let mut copy = description.clone();
    let other = copy.types[1].id;
    copy.types
        .iter_mut()
        .find(|ty| ty.primitive.is_some())
        .unwrap()
        .range_element = Some(other);
    invalid.push(copy);
    let mut copy = description.clone();
    copy.types[0]
        .aliases
        .push(format!("Bad{}i32{}", "(".repeat(200), ")".repeat(200)));
    invalid.push(copy);
    let mut copy = description.clone();
    copy.functions.push(FunctionDescription {
        name: "first".into(),
        marker: copy.types[0].id,
    });
    copy.functions.push(FunctionDescription {
        name: "second".into(),
        marker: copy.types[0].id,
    });
    invalid.push(copy);
    let mut copy = description.clone();
    let operation = OperationDescription {
        name: "duplicate".into(),
        operands: vec![CheckingType::Leaf(copy.types[0].id)],
        result: CheckingType::Leaf(copy.types[1].id),
    };
    copy.operations.extend([operation.clone(), operation]);
    invalid.push(copy);
    let mut copy = description.clone();
    copy.types
        .iter_mut()
        .find(|ty| ty.primitive.is_some())
        .unwrap()
        .capabilities
        .cloneable = false;
    invalid.push(copy);
    for (index, description) in invalid.into_iter().enumerate() {
        assert!(
            CheckingEnvironment::from_description(description).is_err(),
            "invalid case {index}"
        );
    }
}

/// Default, independent value operations, and inclusive-range element facts survive import.
#[test]
fn capabilities_and_range_elements_survive_projection_and_import() {
    let mut builder = CheckingBuilder::new();
    builder
        .register_type(
            "First",
            &ResolvedLeafType::leaf::<First>("First").unwrap(),
            false,
        )
        .unwrap();
    let value = ResolvedLeafType::leaf::<First>("First")
        .unwrap()
        .with_complete_value_type(
            cel_runtime::ValueType::cloneable_leaf::<First>()
                .with_debug::<cel_runtime::Leaf<First>>()
                .unwrap(),
        )
        .unwrap();
    let range = ResolvedLeafType::leaf::<Second>("HostRange").unwrap();
    builder.register_type("First", &value, true).unwrap();
    builder.register_range(&range, &value).unwrap();
    let environment = builder.finish().unwrap();
    let environment =
        CheckingEnvironment::from_description(environment.description().clone()).unwrap();
    let value = environment.resolve_type("First").unwrap();
    let range = environment.resolve_type("HostRange").unwrap();
    let capabilities = environment.capabilities(&value).unwrap();
    assert!(capabilities.default_available);
    assert!(capabilities.cloneable);
    assert!(capabilities.debuggable);
    assert!(!capabilities.comparable);
    assert_eq!(environment.range_element(&range), Some(value));
    let primitive = environment.resolve_type("i32").unwrap();
    assert!(
        environment
            .capabilities(&primitive)
            .unwrap()
            .default_available
    );
    assert!(environment.range_element(&primitive).is_none());
}

/// Builtins, casts, ranges, and noncapturing callable bodies retain checking semantics.
#[test]
fn imported_environment_preserves_builtin_rules_and_independent_errors() {
    let env = CheckingBuilder::new().finish().unwrap();
    let env = CheckingEnvironment::from_description(env.description().clone()).unwrap();
    for source in [
        "1i32 as f64",
        "1i32..=2i32",
        "[]: [RangeInclusive(i32)]",
        "(|x: i32| [x])(1i32)",
        "['a', 'b']: [char]",
    ] {
        let report = check(source, &env, &|_| None);
        assert!(
            report.diagnostics.is_empty(),
            "{source}: {:?}",
            report.diagnostics
        );
        assert_ne!(report.value, Ty::Any);
    }
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast("(missing, 1i32 + true)")
        .unwrap();
    let report =
        check_expr_with_environment(&expr, &|_| None, &env, MetadataAvailability::Unavailable);
    assert!(!report.incomplete.is_empty());
    assert!(!report.diagnostics.is_empty());
    let shadowed = check("extract(1i32)", &env, &|_| Some(Ty::Any));
    assert!(shadowed.diagnostics.is_empty());
}

/// JSON round trips retain checking contracts but create fresh nominal ownership.
#[test]
fn serialized_descriptions_retain_aliases_without_runtime_bindings() {
    let mut builder = CheckingBuilder::new();
    let first = ResolvedLeafType::leaf::<First>("First").unwrap();
    builder.register_type("First", &first, false).unwrap();
    builder.register_type("Alias", &first, false).unwrap();
    let environment = builder.finish().unwrap();
    let bytes = serde_json::to_vec(environment.description()).unwrap();
    let decoded = serde_json::from_slice(&bytes).unwrap();
    let imported = CheckingEnvironment::from_description(decoded).unwrap();
    let first = imported.resolve_type("First").unwrap();
    assert_eq!(first, imported.resolve_type("Alias").unwrap());
    assert_eq!(first.type_id(), None);
    assert_ne!(first, environment.resolve_type("First").unwrap());
    assert_eq!(environment.description(), imported.description());
}

/// Catalog-local IDs and aliases do not depend on host map iteration order.
#[test]
fn descriptions_are_deterministic_across_registration_orders() {
    let first = ResolvedLeafType::leaf::<First>("First").unwrap();
    let second = ResolvedLeafType::leaf::<Second>("Second").unwrap();
    let mut left = CheckingBuilder::new();
    left.register_type("First", &first, true).unwrap();
    left.register_type("Alias", &first, true).unwrap();
    left.register_range(&second, &first).unwrap();
    let mut right = CheckingBuilder::new();
    right.register_range(&second, &first).unwrap();
    right.register_type("Alias", &first, true).unwrap();
    right.register_type("First", &first, true).unwrap();
    let left = left.finish().unwrap();
    let right = right.finish().unwrap();
    assert_eq!(left.description(), right.description());
    assert_eq!(
        left.range_element(&left.resolve_type("Second").unwrap()),
        left.resolve_type("First")
    );
}

/// Diagnostic spelling does not introduce an unregistered source alias.
#[test]
fn diagnostic_names_do_not_create_type_aliases() {
    let mut builder = CheckingBuilder::new();
    builder
        .register_type(
            "First",
            &ResolvedLeafType::leaf::<First>("Same").unwrap(),
            false,
        )
        .unwrap();
    builder
        .register_type(
            "Second",
            &ResolvedLeafType::leaf::<Second>("Same").unwrap(),
            false,
        )
        .unwrap();
    let environment = builder.finish().unwrap();
    assert!(environment.resolve_type("Same").is_none());
    assert_ne!(
        environment.resolve_type("First"),
        environment.resolve_type("Second")
    );
}

/// Source aliases cannot replace structural types or the reserved callable constructor.
#[test]
fn aliases_obey_the_existing_named_type_grammar() {
    for alias in [
        "",
        "not a type",
        "[i32]",
        "(i32,)",
        "Fn((i32,), i32)",
        "Handle(i32,)",
    ] {
        let mut builder = CheckingBuilder::new();
        let leaf = ResolvedLeafType::leaf::<First>("First").unwrap();
        let result = builder
            .register_type(alias, &leaf, false)
            .and_then(|_| builder.finish().map(|_| ()));
        assert!(result.is_err(), "{alias}");
    }
}

/// The runtime adapter does not treat foreign catalog-local IDs as its own bindings.
#[test]
fn runtime_adapter_preserves_foreign_catalog_identity() {
    let mut builder = CheckingBuilder::new();
    builder
        .register_type(
            "First",
            &ResolvedLeafType::leaf::<First>("First").unwrap(),
            false,
        )
        .unwrap();
    let environment = builder.finish().unwrap();
    let foreign = environment.resolve_type("First").unwrap();
    let expr = Parser::<AstContext>::new(OpLookup::new())
        .parse_str_ast("value")
        .unwrap();
    let (result, diagnostics) = cel_parser::ty::check_expr(&expr, &|_| foreign.clone());
    assert!(diagnostics.is_empty());
    assert_eq!(result, foreign);
    let other = CheckingBuilder::new().finish().unwrap();
    assert_eq!(other.capabilities(&foreign), None);
    assert_eq!(other.range_element(&foreign), None);
}

/// Missing-only child diagnostics retain types needed to reject fields and member operands.
#[test]
fn missing_only_children_preserve_definite_field_and_member_mismatches() {
    let boolean = ResolvedLeafType::leaf::<bool>("bool").unwrap();
    let mut lookup = OpLookup::new();
    lookup
        .register_record(RecordSchema {
            ty: ResolvedLeafType::leaf::<First>("Flag").unwrap(),
            fields: vec![RecordField {
                name: "value",
                ty: boolean.clone().into(),
            }],
            emit: Box::new(|_, _, _, _| panic!("constructor executed")),
        })
        .unwrap();
    lookup
        .register_operation(OperationSignature {
            name: "bool_only",
            operands: vec![boolean.clone().into()],
            result: boolean.into(),
            emit: Box::new(|_, _| panic!("operation executed")),
        })
        .unwrap();
    let mut builder = CheckingBuilder::new();
    builder.register_lookup(&lookup).unwrap();
    let environment = builder.finish().unwrap();
    for (source, expected) in [
        ("Flag { value: if missing { 1i32 } else { 2i32 } }", Ty::Any),
        ("(if missing { 1i32 } else { 2i32 }).bool_only()", Ty::Any),
        (
            "Flag { value: if missing { true } else { false } }",
            environment.resolve_type("Flag").unwrap(),
        ),
        ("(if missing { true } else { false }).bool_only()", Ty::Bool),
    ] {
        let expr = Parser::<AstContext>::new(OpLookup::new())
            .parse_str_ast(source)
            .unwrap();
        let report = check_expr_with_environment(
            &expr,
            &|_| None,
            &environment,
            MetadataAvailability::Unavailable,
        );
        assert_eq!(report.incomplete.len(), 1, "{source}");
        assert_eq!(
            report.diagnostics.len(),
            usize::from(expected == Ty::Any),
            "{source}: {:?}",
            report.diagnostics
        );
        assert_eq!(report.value, expected, "{source}");
    }
    for source in ["Flag { value: 1i32 + true }", "(1i32 + true).bool_only()"] {
        let report = check(source, &environment, &|_| None);
        assert_eq!(
            report.diagnostics.len(),
            1,
            "{source}: {:?}",
            report.diagnostics
        );
    }
}

/// Required literal roles cannot share one nominal leaf, but each role may have aliases.
#[test]
fn imported_literal_roles_reject_merged_nominal_identities() {
    let environment = CheckingBuilder::new().finish().unwrap();
    let mut description = environment.description().clone();
    let character = description
        .types
        .iter_mut()
        .find(|ty| ty.aliases.iter().any(|name| name == "char"))
        .unwrap();
    character.aliases.push("Letter".into());
    let valid = CheckingEnvironment::from_description(description.clone()).unwrap();
    assert_eq!(valid.resolve_type("Letter"), valid.resolve_type("char"));
    let bytes = description
        .types
        .iter_mut()
        .find(|ty| ty.aliases.iter().any(|name| name == "byte string"))
        .unwrap();
    bytes.aliases.retain(|name| name != "byte string");
    description
        .types
        .iter_mut()
        .find(|ty| ty.aliases.iter().any(|name| name == "char"))
        .unwrap()
        .aliases
        .push("byte string".into());
    assert!(CheckingEnvironment::from_description(description).is_err());
}

/// Distinct noninclusive range roles remain nominally distinct after import.
#[test]
fn imported_range_roles_reject_merged_nominal_identities() {
    let environment = CheckingBuilder::new().finish().unwrap();
    for (target, merged) in [
        ("Range(i32)", "RangeFrom(i32)"),
        ("RangeTo(i32)", "RangeToInclusive(i32)"),
    ] {
        let mut description = environment.description().clone();
        description
            .types
            .iter_mut()
            .find(|ty| ty.aliases.iter().any(|name| name == merged))
            .unwrap()
            .aliases
            .retain(|name| name != merged);
        description
            .types
            .iter_mut()
            .find(|ty| ty.aliases.iter().any(|name| name == target))
            .unwrap()
            .aliases
            .push(merged.into());
        assert!(
            CheckingEnvironment::from_description(description).is_err(),
            "{target} and {merged}"
        );
    }
}

/// Projection rejects operation, record, and function duplicates accumulated across calls.
#[test]
fn repeated_projection_rejects_each_registration_category() {
    for category in ["operation", "record", "function"] {
        let mut lookup = OpLookup::new();
        match category {
            "operation" => lookup
                .register_operation(OperationSignature {
                    name: "same",
                    operands: vec![ResolvedLeafType::leaf::<First>("First").unwrap().into()],
                    result: ResolvedLeafType::leaf::<bool>("bool").unwrap().into(),
                    emit: Box::new(|_, _| panic!("operation executed")),
                })
                .unwrap(),
            "record" => lookup
                .register_record(RecordSchema {
                    ty: ResolvedLeafType::leaf::<First>("First").unwrap(),
                    fields: vec![],
                    emit: Box::new(|_, _, _, _| panic!("constructor executed")),
                })
                .unwrap(),
            "function" => lookup.register_function("same", Function).unwrap(),
            _ => unreachable!(),
        }
        let mut builder = CheckingBuilder::new();
        builder.register_lookup(&lookup).unwrap();
        let error = builder.register_lookup(&lookup).unwrap_err();
        assert!(
            error.to_string().contains(&format!("duplicate {category}")),
            "{error}"
        );
    }
}

/// Aliasless leaves with equal diagnostic names retain deterministic registration references.
#[test]
fn aliasless_nominal_descriptions_ignore_registration_order() {
    let mut descriptions = Vec::new();
    for reverse in [false, true] {
        let mut lookup = OpLookup::new();
        let mut registrations = [
            ("left", ResolvedLeafType::leaf::<First>("Same").unwrap()),
            ("right", ResolvedLeafType::leaf::<Second>("Same").unwrap()),
        ];
        if reverse {
            registrations.reverse();
        }
        for (name, leaf) in registrations {
            lookup
                .register_operation(OperationSignature {
                    name,
                    operands: vec![leaf.into()],
                    result: ResolvedLeafType::leaf::<bool>("bool").unwrap().into(),
                    emit: Box::new(|_, _| panic!("operation executed")),
                })
                .unwrap();
        }
        let mut builder = CheckingBuilder::new();
        builder.register_lookup(&lookup).unwrap();
        descriptions.push(builder.finish().unwrap().description().clone());
    }
    assert!(
        descriptions[0] == descriptions[1],
        "operation references differ: {:?} versus {:?}",
        descriptions[0].operations,
        descriptions[1].operations,
    );
}
