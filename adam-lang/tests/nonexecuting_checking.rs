//! Verifies callback-free structural checking through both public entry points.

use adam_lang::{AdamAstParser, AdamParser, ModuleSet, TypeRegistry, check_module, check_sheet};
use cel_parser::{OpLookup, OperationSignature, ResolvedLeafType};
use cel_runtime::ValueType;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Keeps executable and complete offline Adam storage membership in agreement.
#[test]
fn adam_storage_membership_runtime_checking_import_parity() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use adam_lang::{ModuleCompiler, check_sheet_with_environment};
    use cel_parser::checking::MetadataAvailability;

    let mut missing_storage_errors = Vec::new();
    for registered in [false, true] {
        let mut types = TypeRegistry::new();
        if registered {
            types
                .register_no_default::<std::ops::Range<i32>>("Range(i32)")
                .unwrap();
        }
        let identity = EnvironmentIdentity {
            application: "storage-membership".into(),
            revision: "1".into(),
        };
        let projected = adam_lang::checking_environment(&types, &OpLookup::new()).unwrap();
        let text = export_checking_metadata(&types, &OpLookup::new(), &identity).unwrap();
        let imported = import_checking_metadata(&text, &identity).unwrap();
        for (source, accepted) in [
            ("sheet s { cell r = 0..10; }", registered),
            (
                "sheet s { cell r: [Range(i32)] = []: [Range(i32)]; }",
                registered,
            ),
            ("sheet s { cell r: [Range(i32)]; }", registered),
            ("sheet s { cell r: Range(i32); }", false),
            ("sheet s { cell n = 1 filter 0..=10; }", true),
        ] {
            let runtime = AdamParser::new(types.clone(), OpLookup::new()).parse_str(source);
            assert_eq!(runtime.is_ok(), accepted, "{source}: {:?}", runtime.err());
            let mut modules = ModuleSet::new();
            modules
                .insert_source("s".parse().unwrap(), "s.adm2", source)
                .unwrap();
            let ast = AdamAstParser::new().parse_str(source).unwrap();
            for environment in [&projected, &imported] {
                let report =
                    check_sheet_with_environment(&ast, environment, MetadataAvailability::Complete);
                if report.diagnostics.is_empty() != accepted {
                    missing_storage_errors
                        .push(format!("sheet {source}: {:?}", report.diagnostics));
                }
                assert!(report.incomplete.is_empty());
                let report = adam_lang::check_module_with_environment(
                    &"s".parse().unwrap(),
                    &modules,
                    environment,
                    MetadataAvailability::Complete,
                );
                if report.diagnostics.is_empty() != accepted {
                    missing_storage_errors
                        .push(format!("module {source}: {:?}", report.diagnostics));
                }
                assert!(report.incomplete.is_empty());
                let mut sources = adam_lang::SourceMap::new();
                let source_id = sources.insert("s.adm2", source);
                let report = adam_lang::check_recovered_source_with_environment(
                    &source_id,
                    environment,
                    MetadataAvailability::Complete,
                );
                if report.diagnostics.is_empty() != accepted {
                    missing_storage_errors
                        .push(format!("source {source}: {:?}", report.diagnostics));
                }
                assert_eq!(report.incomplete.len(), 1);
                assert!(
                    report.incomplete[0]
                        .message
                        .contains("source installation failed")
                );
            }
            let compiled = ModuleCompiler::new(types.clone(), OpLookup::new()).compile(modules);
            assert_eq!(compiled.is_ok(), accepted, "{source}: {:?}", compiled.err());
        }
    }
    assert!(
        missing_storage_errors.is_empty(),
        "missing checker storage errors: {missing_storage_errors:#?}"
    );
}

/// Keeps recursive storage rejection distinct from defaults and unavailable sibling facts.
#[test]
fn adam_storage_shapes_and_partial_annotations() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use adam_lang::{check_sheet_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    let identity = EnvironmentIdentity {
        application: "storage-shapes".into(),
        revision: "1".into(),
    };
    let types = TypeRegistry::new();
    let projected = checking_environment(&types, &OpLookup::new()).unwrap();
    let imported = import_checking_metadata(
        &export_checking_metadata(&types, &OpLookup::new(), &identity).unwrap(),
        &identity,
    )
    .unwrap();
    for source in [
        "sheet s { cell r: [Range(i32)]; }",
        "sheet s { cell r = (0..10, true); }",
        "sheet s { cell r: [[(Range(i32), bool)]] = []: [[(Range(i32), bool)]]; }",
        "sheet s { cell r: Fn((Range(i32),), i32) = |r: Range(i32)| 1; }",
        "sheet s { cell r: Fn((i32,), Range(i32)) = |n: i32| 0..n; }",
    ] {
        assert!(
            AdamParser::new(types.clone(), OpLookup::new())
                .parse_str(source)
                .is_err(),
            "{source}"
        );
        let ast = AdamAstParser::new().parse_str(source).unwrap();
        assert!(ast.errors.is_empty(), "{source}: {:?}", ast.errors);
        for environment in [&projected, &imported] {
            let report =
                check_sheet_with_environment(&ast, environment, MetadataAvailability::Complete);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|e| e.message().contains("unregistered Adam cell storage")),
                "{source}: {:?}",
                report.diagnostics
            );
            assert!(report.incomplete.is_empty());
        }
    }
    for source in [
        "sheet s { cell r: (Missing, Range(i32), bool) = (0, 0..10, 1); }",
        "sheet s { cell r: [[(Missing, Range(i32), bool)]] = [[(0, 0..10, 1)]]; }",
        "sheet s { cell r: Fn((Missing, Range(i32)), i32) = |a: i32, b: Range(i32)| 1; }",
    ] {
        let ast = AdamAstParser::new().parse_str(source).unwrap();
        for environment in [&projected, &imported] {
            for availability in [
                MetadataAvailability::Complete,
                MetadataAvailability::Unavailable,
            ] {
                let report = check_sheet_with_environment(&ast, environment, availability);
                let complete = availability == MetadataAvailability::Complete;
                let storage = if complete {
                    &report.diagnostics
                } else {
                    &report.incomplete
                };
                assert!(
                    storage
                        .iter()
                        .any(|e| e.message().contains("unregistered Adam cell storage")),
                    "{source}: {:?}",
                    storage
                );
                assert!(
                    !report.diagnostics.is_empty(),
                    "independent type/capability error: {source}"
                );
                assert_eq!(report.incomplete.is_empty(), complete);
            }
        }
    }
}

/// Keeps operation-only nominal leaves temporary until Adam explicitly registers them.
#[test]
fn adam_operation_descriptors_do_not_register_storage() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use adam_lang::{check_sheet_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    use cel_runtime::Leaf;
    /// Supplies a cloneable and comparable CEL leaf without implicit Adam membership.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Temporary;
    /// Marks the host's temporary-value constructor.
    #[derive(Clone)]
    struct MakeTemporary;
    for registered in [false, true] {
        let mut types = TypeRegistry::new();
        if registered {
            types.register::<Temporary>("Temporary").unwrap();
        }
        let lookup = || {
            let mut lookup = OpLookup::new();
            lookup
                .register_function("temporary", MakeTemporary)
                .unwrap();
            lookup
                .register_operation(OperationSignature {
                    name: "temporary",
                    operands: vec![],
                    result: ResolvedLeafType::new(
                        "Temporary",
                        ValueType::cloneable_leaf::<Temporary>()
                            .with_equality::<Leaf<Temporary>>()
                            .unwrap(),
                    )
                    .into(),
                    emit: Box::new(|segment, _| {
                        segment.op0(|| Temporary);
                        Ok(())
                    }),
                })
                .unwrap();
            lookup
                .register_operation(OperationSignature {
                    name: "consume",
                    operands: vec![
                        ResolvedLeafType::new(
                            "Temporary",
                            ValueType::cloneable_leaf::<Temporary>()
                                .with_equality::<Leaf<Temporary>>()
                                .unwrap(),
                        )
                        .into(),
                    ],
                    result: ResolvedLeafType::leaf::<i32>("i32").unwrap().into(),
                    emit: Box::new(|segment, _| segment.op1(|_: Temporary| 1_i32)),
                })
                .unwrap();
            lookup
        };
        let checking_lookup = lookup();
        let identity = EnvironmentIdentity {
            application: "op-storage".into(),
            revision: "1".into(),
        };
        let projected = checking_environment(&types, &checking_lookup).unwrap();
        let imported = import_checking_metadata(
            &export_checking_metadata(&types, &checking_lookup, &identity).unwrap(),
            &identity,
        )
        .unwrap();
        for (source, accepted) in [
            ("sheet s { cell t = temporary(); }", registered),
            (
                "sheet s { cell t: [Temporary] = []: [Temporary]; }",
                registered,
            ),
            ("sheet s { cell t = (temporary(), true); }", registered),
            ("sheet s { cell n = temporary().consume(); }", true),
        ] {
            let runtime = AdamParser::new(types.clone(), lookup()).parse_str(source);
            assert_eq!(runtime.is_ok(), accepted, "{source}: {:?}", runtime.err());
            let ast = AdamAstParser::new().parse_str(source).unwrap();
            assert!(ast.errors.is_empty(), "{source}: {:?}", ast.errors);
            for environment in [&projected, &imported] {
                let report =
                    check_sheet_with_environment(&ast, environment, MetadataAvailability::Complete);
                assert_eq!(
                    report.diagnostics.is_empty(),
                    accepted,
                    "{source}: {:?}",
                    report.diagnostics
                );
                assert!(report.incomplete.is_empty());
            }
        }
    }
}

/// Preserves known native storage failures beside a sibling lacking a catalog binding.
#[test]
fn native_storage_membership_survives_partial_binding() {
    use adam_lang::type_registry::TypeShape;
    use adam_lang::{AdamCheckingEnvironment, CompositionBuilder, check_module_with_environment};
    use cel_parser::checking::{CheckingEnvironment, HostTypeBinding, MetadataAvailability};
    use std::any::TypeId;
    /// Supplies a native leaf with an explicit host binding.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Native;
    let mut types = TypeRegistry::new();
    types.register::<Native>("Native").unwrap();
    let mut builder = CompositionBuilder::new(types.clone());
    builder
        .parameter(
            "pair",
            TypeShape::Tuple(vec![
                TypeShape::Named(TypeId::of::<Native>()),
                TypeShape::Named(TypeId::of::<i32>()),
            ]),
        )
        .unwrap();
    let mut modules = ModuleSet::new();
    modules
        .insert_template("app".parse().unwrap(), "native", builder.finish().unwrap())
        .unwrap();
    let projected = adam_lang::checking_environment(&types, &OpLookup::new()).unwrap();
    let environment = AdamCheckingEnvironment::from_parts(
        CheckingEnvironment::from_description(projected.cel().description().clone()).unwrap(),
        vec![],
    )
    .unwrap();
    let mut binding = HostTypeBinding::new(environment.cel());
    binding
        .bind::<Native>(
            environment.cel(),
            environment.cel().resolve_type("Native").unwrap(),
        )
        .unwrap();
    modules.set_native_binding(binding);
    let report = check_module_with_environment(
        &"app".parse().unwrap(),
        &modules,
        &environment,
        MetadataAvailability::Complete,
    );
    assert!(
        report.diagnostics.iter().any(|d| d
            .message
            .contains("unregistered Adam cell storage type `Native`")),
        "{:?}",
        report.diagnostics
    );
    assert!(
        report
            .incomplete
            .iter()
            .any(|d| d.message.contains("explicit binding"))
    );
}

/// Consumes custom annotated arguments with the same capabilities as their nominal registrations.
#[test]
fn type_function_consumed_argument_descriptor_parity() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use adam_lang::{ModuleCompiler, check_sheet_with_environment};
    use cel_parser::checking::MetadataAvailability;
    use std::ops::RangeInclusive;
    for storage_first in [false, true] {
        let mut types = TypeRegistry::new();
        if storage_first {
            types
                .register_no_default::<RangeInclusive<i32>>("Bounds(i32)")
                .unwrap();
        }
        types
            .register_type_function(
                "Bounds",
                &[ResolvedLeafType::leaf::<i32>("Integer").unwrap().into()],
                ResolvedLeafType::leaf::<RangeInclusive<i32>>("Bounds(i32)").unwrap(),
            )
            .unwrap();
        if !storage_first {
            types
                .register_no_default::<RangeInclusive<i32>>("Bounds(i32)")
                .unwrap();
        }
        let identity = EnvironmentIdentity {
            application: "consumed-argument".into(),
            revision: "1".into(),
        };
        let projected = adam_lang::checking_environment(&types, &OpLookup::new()).unwrap();
        let text = export_checking_metadata(&types, &OpLookup::new(), &identity).unwrap();
        let imported = import_checking_metadata(&text, &identity).unwrap();
        for constructor in ["RangeInclusive", "Bounds"] {
            let source = format!("sheet s {{ cell n = (|r: {constructor}(i32)| r)(0..=1); }}");
            let mut modules = ModuleSet::new();
            modules
                .insert_source("s".parse().unwrap(), "s.adm2", &source)
                .unwrap();
            let compiled = ModuleCompiler::new(types.clone(), OpLookup::new()).compile(modules);
            assert!(compiled.is_ok(), "{constructor}: {:?}", compiled.err());
            let runtime = AdamParser::new(types.clone(), OpLookup::new()).parse_str(&source);
            assert!(runtime.is_ok(), "{constructor}: {:?}", runtime.err());
            let sheet = runtime.unwrap();
            assert_eq!(
                *sheet
                    .read::<RangeInclusive<i32>>(sheet.cell_names["n"].0)
                    .unwrap(),
                0..=1
            );
            let ast = AdamAstParser::new().parse_str(&source).unwrap();
            for environment in [&projected, &imported] {
                let report =
                    check_sheet_with_environment(&ast, environment, MetadataAvailability::Complete);
                assert!(
                    report.diagnostics.is_empty(),
                    "{constructor}: {:?}",
                    report.diagnostics
                );
                assert!(report.incomplete.is_empty());
            }
        }
    }
}

/// Resolves generic arguments by identity in executable and offline environments.
#[test]
fn type_function_alias_runtime_checking_import_parity() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use adam_lang::{ModuleCompiler, check_sheet_with_environment};
    use cel_parser::checking::MetadataAvailability;

    for argument in ["i32", "Integer"] {
        let mut types = TypeRegistry::new();
        types.register::<i32>("Integer").unwrap();
        let source = format!("sheet s {{ cell n = (|r: RangeInclusive({argument})| 1)(0..=1); }}");
        let mut modules = ModuleSet::new();
        modules
            .insert_source("s".parse().unwrap(), "s.adm2", &source)
            .unwrap();
        let compiled = ModuleCompiler::new(types.clone(), OpLookup::new()).compile(modules);
        assert!(
            compiled.is_ok(),
            "runtime compilation for {argument}: {:?}",
            compiled.err()
        );
        assert!(
            AdamParser::new(types.clone(), OpLookup::new())
                .parse_str(&source)
                .is_ok()
        );
        let identity = EnvironmentIdentity {
            application: "alias-parity".into(),
            revision: "1".into(),
        };
        let projected = adam_lang::checking_environment(&types, &OpLookup::new()).unwrap();
        let text = export_checking_metadata(&types, &OpLookup::new(), &identity).unwrap();
        let imported = import_checking_metadata(&text, &identity).unwrap();
        let sheet = AdamAstParser::new().parse_str(&source).unwrap();
        for environment in [&projected, &imported] {
            let report =
                check_sheet_with_environment(&sheet, environment, MetadataAvailability::Complete);
            assert!(
                report.diagnostics.is_empty(),
                "{argument}: {:?}",
                report.diagnostics
            );
            assert!(
                report.incomplete.is_empty(),
                "{argument}: {:?}",
                report.incomplete
            );
        }
    }
}

/// Supplies a host value with an ordinary registered call operator.
#[derive(Clone, Default)]
struct Functor;

/// Registers real executable signatures without invoking callbacks during checking.
///
/// - Complexity: O(1), apart from registry initialization.
fn task7_functor_lookup(calls: &Arc<AtomicUsize>) -> OpLookup {
    let mut lookup = OpLookup::new();
    let observed = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "functor",
            operands: vec![],
            result: ResolvedLeafType::leaf::<Functor>("Functor").unwrap().into(),
            emit: Box::new(move |segment, _| {
                observed.fetch_add(1, Ordering::SeqCst);
                segment.op0(|| Functor);
                Ok(())
            }),
        })
        .unwrap();
    let observed = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "()",
            operands: vec![
                ResolvedLeafType::leaf::<Functor>("Functor").unwrap().into(),
                ResolvedLeafType::leaf::<i32>("i32").unwrap().into(),
            ],
            result: ResolvedLeafType::leaf::<i32>("i32").unwrap().into(),
            emit: Box::new(move |segment, _| {
                observed.fetch_add(1, Ordering::SeqCst);
                segment.op2(|_: Functor, value: i32| value)
            }),
        })
        .unwrap();
    lookup
}

/// Registers collisions that distinguish marker dispatch from ordinary and closure calls.
///
/// - Complexity: O(1), apart from registry initialization.
fn task7_precedence_lookup(calls: &Arc<AtomicUsize>) -> OpLookup {
    /// Marks a named function with competing ordinary call signatures.
    #[derive(Clone)]
    struct Marker;
    let mut lookup = OpLookup::new();
    lookup.register_function("marked", Marker).unwrap();
    let integer = ResolvedLeafType::leaf::<i32>("i32").unwrap();
    let boolean = ResolvedLeafType::leaf::<bool>("bool").unwrap();
    let observed = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "marked",
            operands: vec![integer.clone().into()],
            result: boolean.clone().into(),
            emit: Box::new(move |segment, _| {
                observed.fetch_add(1, Ordering::SeqCst);
                segment.op1(|_: i32| true)
            }),
        })
        .unwrap();
    for operand in [integer.clone(), boolean.clone()] {
        let is_integer = operand == integer;
        let observed = calls.clone();
        lookup
            .register_operation(OperationSignature {
                name: "()",
                operands: vec![
                    ResolvedLeafType::leaf::<Marker>("Marker").unwrap().into(),
                    operand.into(),
                ],
                result: integer.clone().into(),
                emit: Box::new(move |segment, _| {
                    observed.fetch_add(1, Ordering::SeqCst);
                    if is_integer {
                        segment.op2(|_: Marker, x: i32| x)
                    } else {
                        segment.op2(|_: Marker, _: bool| 1i32)
                    }
                }),
            })
            .unwrap();
    }
    let closure = cel_parser::CELParser::new(OpLookup::new())
        .parse_type_expr_str("Fn((i32,), i32)")
        .unwrap()
        .resolve(cel_parser::builtin_type_resolver().as_ref())
        .unwrap();
    let observed = calls.clone();
    lookup
        .register_operation(OperationSignature {
            name: "()",
            operands: vec![closure, integer.into()],
            result: boolean.into(),
            emit: Box::new(move |segment, _| {
                observed.fetch_add(1, Ordering::SeqCst);
                segment.op2_repr::<cel_runtime::FnOf<
                    cel_runtime::Cons<cel_runtime::Leaf<i32>, cel_runtime::Nil>,
                    cel_runtime::Leaf<i32>,
                >, cel_runtime::Leaf<i32>, cel_runtime::Leaf<bool>, _>(
                    |_, _| true
                )
            }),
        })
        .unwrap();
    lookup
}

/// Preserves executable marker priority and ordinary-call priority over structural closure calls.
#[test]
fn task7_call_dispatch_precedence_matches_compiler() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use cel_parser::checking::MetadataAvailability;
    for (expression, accepted) in [
        ("marked(7)", true),
        ("marked(true)", false),
        ("marked()", false),
        ("marked(1, 2)", false),
        ("(|x: i32| x)(7)", true),
        ("(|x: i32| x)(true)", false),
        ("(|x: bool| x)(true)", true),
        ("(|x: bool| x)()", false),
    ] {
        let source = format!("sheet app {{ cell x: bool = {expression}; }}");
        let runtime = AdamParser::new(
            TypeRegistry::new(),
            task7_precedence_lookup(&Arc::new(AtomicUsize::new(0))),
        )
        .parse_str(&source);
        assert_eq!(runtime.is_ok(), accepted, "{source}: {:?}", runtime.err());
        let sheet = AdamAstParser::new().parse_str(&source).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let types = TypeRegistry::new();
        let lookup = task7_precedence_lookup(&calls);
        let diagnostics = check_sheet(&sheet, &types, &lookup);
        assert_eq!(
            diagnostics.is_empty(),
            accepted,
            "{source}: {diagnostics:?}"
        );
        let identity = EnvironmentIdentity {
            application: "task7-precedence".into(),
            revision: "1".into(),
        };
        let text = export_checking_metadata(&types, &lookup, &identity).unwrap();
        let imported = import_checking_metadata(&text, &identity).unwrap();
        let report = adam_lang::check_sheet_with_environment(
            &sheet,
            &imported,
            MetadataAvailability::Complete,
        );
        assert_eq!(
            report.diagnostics.is_empty(),
            accepted,
            "{source}: {:?}",
            report.diagnostics
        );
        assert!(report.incomplete.is_empty());
        let mut modules = ModuleSet::new();
        modules
            .insert_source("app".parse().unwrap(), "precedence.adm2", &source)
            .unwrap();
        let report = adam_lang::check_module_with_environment(
            &"app".parse().unwrap(),
            &modules,
            &imported,
            MetadataAvailability::Complete,
        );
        assert_eq!(
            report.diagnostics.is_empty(),
            accepted,
            "{source}: {:?}",
            report.diagnostics
        );
        assert!(report.incomplete.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}

/// Matches executable ordinary calls through sheet, module and imported checking.
#[test]
fn task7_registered_call_runtime_sheet_module_import_parity() {
    use adam_lang::checking::metadata::{
        EnvironmentIdentity, export_checking_metadata, import_checking_metadata,
    };
    use adam_lang::{check_module_with_environment, check_sheet_with_environment};
    use cel_parser::checking::MetadataAvailability;
    for (expression, accepted) in [
        ("functor(7)", true),
        ("functor(true)", false),
        ("functor()", false),
        ("functor(1, 2)", false),
        ("(|x: i32| x)(7)", true),
        ("(|x: i32| x)(true)", false),
        ("(|x: i32| x)()", false),
    ] {
        let source = format!("sheet app {{ out x := {expression}; }}");
        let calls = Arc::new(AtomicUsize::new(0));
        let lookup = task7_functor_lookup(&calls);
        let types = TypeRegistry::new();
        let sheet = AdamAstParser::new().parse_str(&source).unwrap();
        let identity = EnvironmentIdentity {
            application: "task7".into(),
            revision: "1".into(),
        };
        let text = export_checking_metadata(&types, &lookup, &identity).unwrap();
        let imported = import_checking_metadata(&text, &identity).unwrap();
        let environment = adam_lang::checking_environment(&types, &lookup).unwrap();
        let mut modules = ModuleSet::new();
        modules
            .insert_source("app".parse().unwrap(), "app.adm2", &source)
            .unwrap();
        let runtime = AdamParser::new(
            TypeRegistry::new(),
            task7_functor_lookup(&Arc::new(AtomicUsize::new(0))),
        )
        .parse_str(&source);
        assert_eq!(runtime.is_ok(), accepted, "{source}: {:?}", runtime.err());
        for env in [&environment, &imported] {
            let report = check_sheet_with_environment(&sheet, env, MetadataAvailability::Complete);
            assert_eq!(
                report.diagnostics.is_empty(),
                accepted,
                "{source}: {:?}",
                report.diagnostics
            );
            assert!(report.incomplete.is_empty());
            let report = check_module_with_environment(
                &"app".parse().unwrap(),
                &modules,
                env,
                MetadataAvailability::Complete,
            );
            assert_eq!(
                report.diagnostics.is_empty(),
                accepted,
                "{source}: {:?}",
                report.diagnostics
            );
            assert!(report.incomplete.is_empty());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}

/// Builds a compact depth-30 doubling DAG with a nonempty leaf.
///
/// - Complexity: O(L) time and storage for the returned source length L.
fn doubling_structure(formal_only: bool) -> String {
    let (parameters, bindings, leaf) = if formal_only {
        ("a: i32, b: i32", "a: a, b: b", "relationship { b := a; }")
    } else {
        ("", "", "cell private: i32; relationship { private := 1; }")
    };
    let mut source = format!("sheet level0({parameters}) {{ {leaf} }}\n");
    for level in 1..=30 {
        let child = level - 1;
        source.push_str(&format!(
            "sheet level{level}({parameters}) {{ relationship level{child}({bindings}); relationship level{child}({bindings}); }}\n"
        ));
    }
    source
}

/// Checks shared nonempty DAGs completely and still rejects independent guard cycles.
///
/// Restoring occurrence expansion makes these compact inputs fail to complete.
#[test]
fn shared_nonempty_doubling_dags_complete() {
    use adam_lang::{check_module_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    let environment = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    for formal_only in [false, true] {
        let mut source = doubling_structure(formal_only);
        for invalid in [false, true] {
            if invalid {
                source.push_str("sheet invalid { cell a: i32 filter _ + a; }");
            }
            let mut modules = ModuleSet::new();
            let path = "app".parse().unwrap();
            modules.insert_source(path, "dag.adm2", &source).unwrap();
            let report = check_module_with_environment(
                &"app".parse().unwrap(),
                &modules,
                &environment,
                MetadataAvailability::Complete,
            );
            assert!(report.incomplete.is_empty(), "{:?}", report.incomplete);
            assert_eq!(
                report
                    .diagnostics
                    .iter()
                    .any(|error| error.message.contains("cycle")),
                invalid,
                "{:?}",
                report.diagnostics
            );
            if !invalid {
                assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
            }
        }
    }
}

/// Preserves specialization, cross-use guard paths, and synthetic conditional write entries.
#[test]
fn reusable_summaries_preserve_composed_guard_semantics() {
    for (source, cycle, empty) in [
        // Distinct private occurrences do not connect the two uses.
        (
            "sheet part(a: i32, b: i32) { cell p: i32 filter _ + a; relationship { b := p; } }
          sheet app { cell x: i32; cell y: i32; cell z: i32;
          relationship part(a:x,b:y); relationship part(a:y,b:z); }",
            false,
            false,
        ),
        // Swapping the second use closes a cycle through both private instances.
        (
            "sheet part(a: i32, b: i32) { cell p: i32 filter _ + a; relationship { b := p; } }
          sheet app { cell x: i32; cell y: i32;
          relationship part(a:x,b:y); relationship part(a:y,b:x); }",
            true,
            false,
        ),
        // Ordinary-only cycles remain legal across summary boundaries.
        (
            "sheet copy(a: i32, b: i32) { relationship { b := a; } }
          sheet app { cell x: i32; cell y: i32;
          relationship copy(a:x,b:y); relationship copy(a:y,b:x); }",
            false,
            false,
        ),
        // Whole-method source pruning differs for two uses of the same definition.
        (
            "sheet part(a: i32, b: i32) { relationship { b := a; } }
          sheet app { source fixed: i32; cell x: i32; cell y: i32;
          relationship part(a:fixed,b:x); relationship part(a:y,b:fixed); }",
            false,
            true,
        ),
        // Input/output overlap removes the input's entire outgoing method fanout.
        (
            "sheet part(a: i32, b: i32, c: i32) { relationship { (a,b) := (a+c,c); } }
          sheet app { cell x: i32; cell y: i32; cell z: i32 filter _ + y;
          relationship part(a:z,b:y,c:x); }",
            false,
            false,
        ),
        // Both reachability kinds must survive projection, even for the same endpoints.
        (
            "sheet part(a: i32, b: i32) {
            cell p: i32 filter _ + a; relationship { b := p; }
            relationship { b := a; } }
          sheet app { cell x: i32; cell y: i32;
          relationship part(a:x,b:y); relationship { x := y; } }",
            true,
            false,
        ),
        // A conditional must guard a nested child's surviving writes.
        (
            "sheet leaf(a: i32, b: i32) { relationship { b := a; } }
          sheet middle(a: i32, b: i32) { relationship leaf(a:a,b:b); }
          sheet app { cell x: i32; cell y: i32;
          conditional y { 0 => { relationship middle(a:x,b:y); } } }",
            true,
            false,
        ),
        // Private declarations make this use ineligible, but must not suppress
        // the independently decidable structural cycle.
        (
            "sheet leaf(a: i32) { cell p: i32 filter _ + a; relationship { a := p; } }
          sheet middle(a: i32) { relationship leaf(a:a); }
          sheet app { cell x: i32;
          conditional x { 0 => { relationship middle(a:x); } } }",
            true,
            false,
        ),
    ] {
        let mut modules = ModuleSet::new();
        modules
            .insert_source("app".parse().unwrap(), "summary.adm2", source)
            .unwrap();
        let errors = check_module(
            &"app".parse().unwrap(),
            &modules,
            &TypeRegistry::new(),
            &OpLookup::new(),
        );
        assert_eq!(
            errors.iter().any(|e| e.message.contains("cycle")),
            cycle,
            "{errors:?}"
        );
        assert_eq!(
            errors
                .iter()
                .any(|e| e.message.contains("empty relationship")),
            empty,
            "{errors:?}"
        );
        if !cycle && !empty {
            assert!(errors.is_empty(), "{errors:?}");
        }
    }
}

/// Retains one authored failure and a stack-safe representative deep invocation chain.
#[test]
fn deep_summary_witnesses_are_iterative_and_deduplicated() {
    let mut source = String::from("sheet level0() { cell p: i32 filter _ + p; }\n");
    for depth in 1..=4096 {
        source.push_str(&format!(
            "sheet level{depth}() {{ relationship level{}(); }}\n",
            depth - 1
        ));
    }
    let mut modules = ModuleSet::new();
    modules
        .insert_source("app".parse().unwrap(), "deep.adm2", &source)
        .unwrap();
    let errors = check_module(
        &"app".parse().unwrap(),
        &modules,
        &TypeRegistry::new(),
        &OpLookup::new(),
    );
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("cycle"));
    let uses = errors[0]
        .labels
        .iter()
        .filter(|label| label.label == "component use")
        .count();
    assert_eq!(uses, 4096);
    for (index, label) in errors[0].labels.iter().enumerate() {
        assert!(!errors[0].labels[..index].contains(label));
    }
}

/// Preserves nested private writes without inventing a cycle through their use's write entry.
#[test]
fn conditional_private_writes_do_not_invent_boundary_cycles() {
    use adam_lang::{CompositionBuilder, type_registry::TypeShape};
    use cel_runtime::DynSegment;
    let shape = TypeShape::Named(std::any::TypeId::of::<i32>());
    let mut builder = CompositionBuilder::new(TypeRegistry::new());
    builder.parameter("a", shape.clone()).unwrap();
    let constant = || {
        let mut segment = DynSegment::new::<()>();
        segment.op0(|| 0i32);
        Ok(segment)
    };
    let p = builder.cell("private", shape.clone(), constant).unwrap();
    let method = builder
        .method(&[], std::slice::from_ref(&p), constant)
        .unwrap();
    builder.relationship(vec![method]).unwrap();
    let mut template = builder.finish().unwrap();
    for _ in 0..2 {
        let mut builder = CompositionBuilder::new(TypeRegistry::new());
        let a = builder.parameter("a", shape.clone()).unwrap();
        builder.include(&template, &[("a", a)]).unwrap();
        template = builder.finish().unwrap();
    }
    for conditional in [false, true] {
        let mut modules = ModuleSet::new();
        modules
            .insert_template("native".parse().unwrap(), "part", template.clone())
            .unwrap();
        let body = if conditional {
            "conditional x { 0 => { relationship part(a:x); } }"
        } else {
            "relationship part(a:x);"
        };
        modules
            .insert_source(
                "app".parse().unwrap(),
                "private-write.adm2",
                &format!("use native::part; sheet app {{ cell x: i32; {body} }}"),
            )
            .unwrap();
        let errors = check_module(
            &"app".parse().unwrap(),
            &modules,
            &TypeRegistry::new(),
            &OpLookup::new(),
        );
        assert!(
            !errors.iter().any(|error| error.message.contains("cycle")),
            "{errors:?}"
        );
        assert_eq!(
            errors
                .iter()
                .any(|error| error.message.contains("relationship-only")),
            conditional,
            "{errors:?}"
        );
        if !conditional {
            assert!(errors.is_empty(), "{errors:?}");
        }
    }
}

/// Rejects guard cycles with authored cell and relationship provenance, without evaluation.
#[test]
fn guard_cycles_are_reported_without_execution() {
    for source in [
        "sheet app { cell a: i32; cell b: i32; conditional a { 0 => { relationship { a := b; b := a; } } } }",
        "sheet app { cell a: i32; cell b: i32 filter _ + a; relationship { a := b; } }",
    ] {
        assert!(
            AdamParser::new(TypeRegistry::new(), OpLookup::new())
                .parse_str(source)
                .is_err()
        );
        let sheet = AdamAstParser::new().parse_str(source).unwrap();
        let errors = check_sheet(&sheet, &TypeRegistry::new(), &OpLookup::new());
        assert!(
            errors.iter().any(|e| e.message().contains("cycle")),
            "{errors:?}"
        );
        assert!(
            errors
                .iter()
                .filter(|error| error.message().contains("cycle"))
                .any(|error| error
                    .secondary()
                    .iter()
                    .any(|site| site.label.contains("guard"))),
            "{errors:?}"
        );
        let path = "app".parse().unwrap();
        let mut modules = ModuleSet::new();
        modules.insert_source(path, "app.adm2", source).unwrap();
        let errors = check_module(
            &"app".parse().unwrap(),
            &modules,
            &TypeRegistry::new(),
            &OpLookup::new(),
        );
        let cycle = errors
            .iter()
            .find(|e| e.message.contains("cycle"))
            .expect("static cycle");
        assert!(cycle.labels.len() >= 2, "{cycle:?}");
        let site = cycle.labels[0].location.as_ref().unwrap();
        assert_eq!(site.source.file_name(), "app.adm2");
        let governed = source[site.span.start.column..site.span.end.column].trim();
        assert!(matches!(governed, "a" | "b"), "{governed:?}");
    }
}

/// Checks emitter-backed expressions without invoking their executable registration.
#[test]
fn checking_never_invokes_application_callbacks() {
    let emitted = Arc::new(AtomicUsize::new(0));
    let executed = Arc::new(AtomicUsize::new(0));
    static DEFAULTS: AtomicUsize = AtomicUsize::new(0);
    /// Supplies a host record whose default construction is observable.
    #[derive(Clone, Debug, PartialEq)]
    struct Record {
        value: i32,
    }
    impl Default for Record {
        /// Counts actual default construction.
        fn default() -> Self {
            DEFAULTS.fetch_add(1, Ordering::Relaxed);
            Self { value: 0 }
        }
    }
    let mut types = TypeRegistry::new();
    types.register::<Record>("Record").unwrap();
    let mut lookup = OpLookup::new();
    /// Marks the counted host operation as a callable function value.
    #[derive(Clone)]
    struct Host;
    lookup.register_function("host", Host).unwrap();
    let count = emitted.clone();
    let run = executed.clone();
    lookup
        .register_operation(OperationSignature {
            name: "host",
            operands: vec![ResolvedLeafType::new("i32", ValueType::leaf::<i32>()).into()],
            result: ResolvedLeafType::new("i32", ValueType::leaf::<i32>()).into(),
            emit: Box::new(move |segment, _| {
                count.fetch_add(1, Ordering::Relaxed);
                let run = run.clone();
                segment.op1(move |x: i32| {
                    run.fetch_add(1, Ordering::Relaxed);
                    x
                })
            }),
        })
        .unwrap();
    let count = emitted.clone();
    let run = executed.clone();
    lookup
        .register_record(cel_parser::RecordSchema {
            ty: ResolvedLeafType::new("Record", ValueType::leaf::<Record>()),
            fields: vec![cel_parser::RecordField {
                name: "value",
                ty: ResolvedLeafType::new("i32", ValueType::leaf::<i32>()).into(),
            }],
            emit: Box::new(move |segment, _, _, _| {
                count.fetch_add(1, Ordering::Relaxed);
                let run = run.clone();
                segment.op1(move |value: i32| {
                    run.fetch_add(1, Ordering::Relaxed);
                    Record { value }
                })
            }),
        })
        .unwrap();
    let source = "sheet app {
        cell a: i32 = host(1) filter _ + host(0) require { host(a) == a, named; };
        cell defaults: Record;
        cell initialized: Record = Record { value: host(1) };
        out nested := Record { value: a };
        cell b: i32;
        out c := host(a);
        relationship { b := host(a); }
        conditional host(a) { 0 => { relationship { b := host(a); } } _ => {} }
    }";
    let sheet = AdamAstParser::new().parse_str(source).unwrap();
    assert!(check_sheet(&sheet, &types, &lookup).is_empty());
    let path = "app".parse().unwrap();
    let mut modules = ModuleSet::new();
    modules.insert_source(path, "app.adm2", source).unwrap();
    assert!(check_module(&"app".parse().unwrap(), &modules, &types, &lookup,).is_empty());
    let environment = adam_lang::checking_environment(&types, &lookup).unwrap();
    let recovered = format!("use absent::thing; {source} sheet malformed {{ cell x broken; }}");
    let owner = adam_lang::SourceMap::new().insert("actual.adm2", &recovered);
    let report = adam_lang::check_recovered_source_with_environment(
        &owner,
        &environment,
        cel_parser::checking::MetadataAvailability::Complete,
    );
    assert_eq!(report.diagnostics.len(), 1, "{:?}", report.diagnostics);
    assert!(!report.incomplete.is_empty());
    assert_eq!(
        emitted.load(Ordering::Relaxed),
        0,
        "checking must not emit executable operations"
    );
    assert_eq!(executed.load(Ordering::Relaxed), 0);
    assert_eq!(DEFAULTS.load(Ordering::Relaxed), 0);
}

/// Keeps independently checkable bodies when resolution or metadata fails.
#[test]
fn failed_prerequisites_preserve_independent_body_errors() {
    use adam_lang::{check_module_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    let environment = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    for source in [
        "use missing::copy; sheet app { cell x: i32 = true; out y := 1 + true; }",
        "sheet bad(a: Missing) { relationship { a := 1 + true; } } sheet app { cell x: i32 = true; }",
        "use missing::copy; sheet app { cell a: i32; cell b: i32; conditional a { 0 => { relationship { a := b; b := a; } } } }",
    ] {
        let mut modules = ModuleSet::new();
        modules
            .insert_source("app".parse().unwrap(), "app.adm2", source)
            .unwrap();
        let report = check_module_with_environment(
            &"app".parse().unwrap(),
            &modules,
            &environment,
            MetadataAvailability::Unavailable,
        );
        assert!(report.diagnostics.len() >= 2, "{:?}", report.diagnostics);
        assert!(!report.incomplete.is_empty());
    }
}

/// Checks independent conditional-expression results even after another arm fails.
#[test]
fn conditional_expression_results_retain_independent_errors() {
    for expression in [
        "if true { true } else { 1.0 }",
        "if true { Missing {} } else { true }",
    ] {
        let source =
            format!("sheet app {{ cell result: i32; relationship {{ result := {expression}; }} }}");
        let sheet = AdamAstParser::new().parse_str(&source).unwrap();
        let errors = check_sheet(&sheet, &TypeRegistry::new(), &OpLookup::new());
        assert_eq!(errors.len(), 2, "{source}: {errors:?}");
    }
}

/// Preserves Boolean logical results through both checkers after an operand fails.
#[test]
fn independently_known_results_survive_failed_operands() {
    for expression in ["missing && true", "missing || false"] {
        let source = format!("sheet app {{ cell x: i32 = {expression}; }}");
        assert_independent_findings(&source, &[("type mismatch", expression)], true);
    }
}

/// Preserves a cast's declared result through both checkers after its source fails.
#[test]
fn independently_known_cast_results_survive_failed_operands() {
    assert_independent_findings(
        "sheet app { cell x: i32 = missing as bool; }",
        &[("type mismatch", "missing as bool")],
        true,
    );
}

/// Preserves known logical and cast results inside disjoint contextual result shapes.
#[test]
fn nested_known_results_survive_failed_operands() {
    for (source, expected) in [
        (
            "sheet app { cell x: (i32, i32) = (missing && true, 0); }",
            vec![("type mismatch", "missing && true")],
        ),
        (
            "sheet app { cell x: i32 = if true { missing as bool } else { false }; }",
            vec![
                ("type mismatch", "missing as bool"),
                ("type mismatch", "false"),
            ],
        ),
    ] {
        assert_independent_findings(source, &expected, true);
    }
}

/// Suppresses contextual cascades when an invalid operation has no sound result.
#[test]
fn invalid_operations_do_not_invent_contextual_results() {
    let source = "sheet app { cell x: bool = 1 + true; }";
    let sheet = AdamAstParser::new().parse_str(source).unwrap();
    let errors = check_sheet(&sheet, &TypeRegistry::new(), &OpLookup::new());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message().contains("not defined"));
    let mut modules = ModuleSet::new();
    modules
        .insert_source("app".parse().unwrap(), "app.adm2", source)
        .unwrap();
    let errors = check_module(
        &"app".parse().unwrap(),
        &modules,
        &TypeRegistry::new(),
        &OpLookup::new(),
    );
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("not defined"));
}

/// Retains syntax, independent semantics, and genuine ownership without resolving imports.
#[test]
fn recovered_source_checks_bodies_without_certifying_composition() {
    use adam_lang::{SourceMap, check_recovered_source_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    let source = "use absent::thing; sheet component(a: i32) { cell x: i32 = true; cell y malformed; relationship thing(a: a); } sheet other {}";
    let owner = SourceMap::new().insert("file:///actual.adm2", source);
    let environment = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        let report = check_recovered_source_with_environment(&owner, &environment, availability);
        assert_eq!(report.diagnostics.len(), 2, "{:?}", report.diagnostics);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.message.contains("expected `:`"))
        );
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.message.contains("type mismatch"))
        );
        assert!(!report.incomplete.is_empty());
        for finding in report.diagnostics.iter().chain(&report.incomplete) {
            for label in &finding.labels {
                let location = label
                    .location
                    .as_ref()
                    .expect("recovery retains source ownership");
                assert_eq!(location.source, owner);
                assert_eq!(location.source.text(), source);
            }
        }
    }
}

/// Retains local guard facts during syntax recovery without composing unresolved uses.
#[test]
fn recovered_source_retains_independent_guard_cycles() {
    use adam_lang::{SourceMap, check_recovered_source_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    let environment = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    for (body, cycle) in [
        ("sheet app { cell a: i32 filter _ + a; }", true),
        (
            "sheet app { cell a: i32; cell b: i32 filter _ + a; relationship { a := b; } }",
            true,
        ),
        (
            "sheet part(a: i32, b: i32) { relationship { a := b; } }
             sheet app { cell a: i32; cell b: i32 filter _ + a; relationship part(a: a, b: b); }",
            false,
        ),
    ] {
        let source = format!("{body} sheet other {{ cell x broken; }}");
        let owner = SourceMap::new().insert("file:///recovered.adm2", &source);
        for availability in [
            MetadataAvailability::Complete,
            MetadataAvailability::Unavailable,
        ] {
            let report =
                check_recovered_source_with_environment(&owner, &environment, availability);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.message.contains("expected `:`")),
                "{:?}",
                report.diagnostics
            );
            let cycles: Vec<_> = report
                .diagnostics
                .iter()
                .filter(|d| d.message.contains("cycle"))
                .collect();
            assert_eq!(cycles.len(), usize::from(cycle), "{:?}", report.diagnostics);
            if cycle {
                assert!(
                    cycles[0]
                        .labels
                        .iter()
                        .any(|site| site.label.contains("guard"))
                );
            }
            assert!(!report.incomplete.is_empty());
            for diagnostic in report.diagnostics.iter().chain(&report.incomplete) {
                for site in &diagnostic.labels {
                    assert_eq!(site.location.as_ref().unwrap().source, owner);
                }
            }
        }
    }
}

/// Retains resolved guard edges despite unknown results without inventing cell bindings.
#[test]
fn incomplete_filters_retain_independent_guard_cycles() {
    use adam_lang::{check_module_with_environment, checking_environment};
    use cel_parser::checking::MetadataAvailability;
    let environment = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    for (source, cycle) in [
        ("sheet app { cell a: i32 filter _ + a + missing(); }", true),
        (
            "sheet app { cell a: i32; cell b: i32 filter _ + a + missing(); relationship { a := b; } }",
            true,
        ),
        (
            "sheet app { cell a: i32 filter _ + absent + missing(); }",
            false,
        ),
        (
            "sheet app { cell a: i32; cell a: i32 filter _ + a + missing(); }",
            false,
        ),
    ] {
        let mut modules = ModuleSet::new();
        modules
            .insert_source("app".parse().unwrap(), "file:///incomplete.adm2", source)
            .unwrap();
        let report = check_module_with_environment(
            &"app".parse().unwrap(),
            &modules,
            &environment,
            MetadataAvailability::Unavailable,
        );
        assert_eq!(
            report
                .diagnostics
                .iter()
                .filter(|d| d.message.contains("cycle"))
                .count(),
            usize::from(cycle),
            "{source}: {:?}",
            report.diagnostics
        );
        assert!(
            report
                .incomplete
                .iter()
                .any(|d| d.message.contains("missing")),
            "{:?}",
            report.incomplete
        );
    }
}

/// Preserves definite tuple siblings through both checkers.
#[test]
fn partial_results_preserve_independent_context_errors() {
    for (source, authored) in [
        (
            "sheet app { cell result: (i32, i32); relationship { result := (Missing {}, true); } }",
            "true",
        ),
        (
            "sheet app { cell result: (i32, (i32, i32)); relationship { result := (0, (Missing {}, true)); } }",
            "true",
        ),
    ] {
        assert_independent_findings(source, &[("type mismatch", authored)], true);
    }
}

/// Checks each Boolean requirement result despite missing facts in another arm.
#[test]
fn requirements_preserve_independent_result_errors() {
    assert_independent_findings(
        "sheet app { cell x: i32 require { if true { Missing {} } else { 1 }; }; }",
        &[("type mismatch", "1")],
        true,
    );
}

/// Retains child conditional errors when contextual checking diagnoses a tuple sibling.
#[test]
fn tuple_context_preserves_nested_child_errors() {
    let source = "sheet app { cell x: (bool, i32); relationship { x := ((if true { true } else { 1 }) == true, true); } }";
    let sheet = AdamAstParser::new().parse_str(source).unwrap();
    let errors = check_sheet(&sheet, &TypeRegistry::new(), &OpLookup::new());
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors
            .iter()
            .any(|e| e.message() == "if branch type mismatch")
    );
    let mut modules = ModuleSet::new();
    modules
        .insert_source("app".parse().unwrap(), "app.adm2", source)
        .unwrap();
    let errors = check_module(
        &"app".parse().unwrap(),
        &modules,
        &TypeRegistry::new(),
        &OpLookup::new(),
    );
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors
            .iter()
            .any(|e| e.message == "if branch type mismatch")
    );
}

/// Checks rejected policies using their own candidate type without installing graph guards.
#[test]
fn duplicate_declarations_preserve_independent_policy_errors() {
    for source in [
        "sheet app { cell x: i32; cell x: i32 filter _ + true require { 1; }; }",
        "sheet app { cell x: bool; cell x: i32 filter _ + true require { 1; }; }",
        "sheet app { cell x: i32; cell x: i32 filter _ + x require { 1; }; }",
    ] {
        assert_independent_findings(
            source,
            &[("duplicate cell", "x"), ("requirement", "1")],
            false,
        );
    }
}

/// Verifies authored ranges and metadata classification through both public checking entry points.
fn assert_independent_findings(source: &str, expected: &[(&str, &str)], missing: bool) {
    use adam_lang::{
        check_module_with_environment, check_sheet_with_environment, checking_environment,
    };
    use cel_parser::{SourceSpan, checking::MetadataAvailability};
    let environment = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    let sheet = AdamAstParser::new().parse_str(source).unwrap();
    let mut modules = ModuleSet::new();
    modules
        .insert_source("app".parse().unwrap(), "app.adm2", source)
        .unwrap();
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        let standalone = check_sheet_with_environment(&sheet, &environment, availability);
        let module = check_module_with_environment(
            &"app".parse().unwrap(),
            &modules,
            &environment,
            availability,
        );
        let standalone_findings: Vec<_> = standalone
            .diagnostics
            .iter()
            .map(|error| {
                (
                    error.message(),
                    SourceSpan::from_proc_macro2_range(
                        error.span(),
                        error.end_span().unwrap_or(error.span()),
                    ),
                )
            })
            .collect();
        let module_findings: Vec<_> = module
            .diagnostics
            .iter()
            .map(|error| {
                (
                    error.message.as_str(),
                    error.labels[0].location.as_ref().unwrap().span,
                )
            })
            .collect();
        for findings in [&standalone_findings, &module_findings] {
            if missing {
                let missing_diagnostic =
                    usize::from(availability == MetadataAvailability::Complete);
                assert_eq!(
                    findings.len(),
                    expected.len() + missing_diagnostic,
                    "{findings:?}"
                );
            }
            for &(message, authored) in expected {
                assert!(
                    findings.iter().any(|(text, span)| text.contains(message)
                        && &source[span.start.column..span.end.column] == authored),
                    "{source}: {findings:?}"
                );
            }
        }
        if missing && availability == MetadataAvailability::Unavailable {
            assert!(
                standalone
                    .incomplete
                    .iter()
                    .any(|e| e.message().contains("unknown"))
            );
            assert!(
                module
                    .incomplete
                    .iter()
                    .any(|e| e.message.contains("unknown"))
            );
        } else if missing {
            assert!(
                standalone
                    .diagnostics
                    .iter()
                    .any(|e| e.message().contains("unknown"))
            );
            assert!(
                module
                    .diagnostics
                    .iter()
                    .any(|e| e.message.contains("unknown"))
            );
        } else {
            assert!(!standalone.incomplete.is_empty());
            assert!(!module.incomplete.is_empty());
            assert!(
                !standalone
                    .diagnostics
                    .iter()
                    .any(|e| e.message().contains("cycle"))
            );
            assert!(
                !module
                    .diagnostics
                    .iter()
                    .any(|e| e.message.contains("cycle"))
            );
            if source.contains("_ + true") {
                for findings in [&standalone_findings, &module_findings] {
                    assert!(
                        findings.iter().any(|(message, _)| message.contains("i32")
                            && message.contains("bool")
                            && !message.contains("requirement")),
                        "{findings:?}"
                    );
                }
            }
        }
    }
}

/// Projects the effective default policy rather than unioning historical aliases.
#[test]
fn effective_default_availability_matches_runtime() {
    /// Supplies a host leaf with replaceable default registration.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Value;
    for primitive in [false, true] {
        let mut types = TypeRegistry::new();
        let name = if primitive {
            types.register_no_default::<i32>("i32").unwrap();
            "i32"
        } else {
            types.register::<Value>("OldName").unwrap();
            types.register_no_default::<Value>("Value").unwrap();
            "OldName"
        };
        let source = format!("sheet app {{ cell x: {name}; }}");
        let sheet = AdamAstParser::new().parse_str(&source).unwrap();
        let errors = check_sheet(&sheet, &types, &OpLookup::new());
        assert!(
            errors
                .iter()
                .any(|error| error.message().contains("has no default")),
            "{errors:?}"
        );
        assert!(
            AdamParser::new(types, OpLookup::new())
                .parse_str(&source)
                .is_err()
        );
    }
}

/// Preserves ordinary relationship cycles and ignores non-value syntax and closure-local names.
#[test]
fn symbolic_component_aliases_and_lexical_dependencies_are_exact() {
    let source = "sheet copy(a: i32, b: i32) {
        cell private: i32 filter _ + a require { true, b; };
        out local := (|b: i32| b)(1);
        relationship { b := a; }
    }

    sheet app {
        source fixed: i32;
        cell x: i32;
        cell y: i32;
        relationship copy(a: fixed, b: x);
        relationship copy(a: fixed, b: y);
        relationship { x := y; y := x; }
        conditional fixed { 0 => { relationship { x := y; y := x; } } _ => {} }
    }";
    let path = "app".parse().unwrap();
    let mut modules = ModuleSet::new();
    modules.insert_source(path, "app.adm2", source).unwrap();
    let errors = check_module(
        &"app".parse().unwrap(),
        &modules,
        &TypeRegistry::new(),
        &OpLookup::new(),
    );
    assert!(errors.is_empty(), "{errors:?}");
}

/// Keeps private identities distinct and applies specialization to every branch.
#[test]
fn symbolic_specializations_branches_and_private_cells_match_runtime() {
    let valid = "sheet copy(a: i32, b: i32) {
        cell private: i32 filter (|b: i32| b)(_) + a require { true, b; };
        relationship { b := private; }
    }
    sheet app { cell x: i32; cell y: i32; cell z: i32;
        relationship copy(a: x, b: y);
        relationship copy(a: y, b: z);
    }";
    let mut modules = ModuleSet::new();
    modules
        .insert_source("app".parse().unwrap(), "app.adm2", valid)
        .unwrap();
    assert!(
        check_module(
            &"app".parse().unwrap(),
            &modules,
            &TypeRegistry::new(),
            &OpLookup::new()
        )
        .is_empty()
    );
    assert!(
        AdamParser::new(TypeRegistry::new(), OpLookup::new())
            .parse_str(valid)
            .is_ok()
    );
    for source in [
        "sheet app { cell a: i32; cell b: i32; conditional a { 1 => {} _ => { relationship { a := b; b := a; } } } }",
        "sheet pair(a: i32, b: i32) { relationship { a := b; b := a; } } sheet app { source a: i32; source b: i32; conditional false { true => {} _ => { relationship pair(a: a, b: b); } } }",
        "sheet pair(a: i32, b: i32, c: i32) { relationship { (a,b) := (c,c); c := a+b; } } sheet app { source a: i32; cell b: i32; source c: i32; relationship pair(a:a,b:b,c:c); }",
    ] {
        let mut modules = ModuleSet::new();
        modules
            .insert_source("app".parse().unwrap(), "app.adm2", source)
            .unwrap();
        assert!(
            !check_module(
                &"app".parse().unwrap(),
                &modules,
                &TypeRegistry::new(),
                &OpLookup::new()
            )
            .is_empty(),
            "{source}"
        );
        assert!(
            AdamParser::new(TypeRegistry::new(), OpLookup::new())
                .parse_str(source)
                .is_err(),
            "{source}"
        );
    }
}

/// Checks native filter/conditional guards while excluding requirements and pruned methods.
#[test]
fn native_structural_guards_and_factories_are_checked_without_execution() {
    use adam_lang::{CompositionBuilder, type_registry::TypeShape};
    use cel_runtime::DynSegment;
    let emitted = Arc::new(AtomicUsize::new(0));
    for cycle in [false, true] {
        let mut builder = CompositionBuilder::new(TypeRegistry::new());
        let shape = TypeShape::Named(std::any::TypeId::of::<i32>());
        let a = builder.parameter("a", shape.clone()).unwrap();
        let b = builder
            .cell("b", shape, {
                let emitted = emitted.clone();
                move || {
                    emitted.fetch_add(1, Ordering::Relaxed);
                    let mut segment = DynSegment::new::<()>();
                    segment.op0(|| 0i32);
                    Ok(segment)
                }
            })
            .unwrap();
        let method = builder
            .method(std::slice::from_ref(&b), std::slice::from_ref(&a), {
                let emitted = emitted.clone();
                move || {
                    emitted.fetch_add(1, Ordering::Relaxed);
                    let mut segment = DynSegment::new::<()>();
                    segment.push_arg::<i32>(0);
                    Ok(segment)
                }
            })
            .unwrap();
        let group = builder.relationship(vec![method]).unwrap();
        if cycle {
            builder
                .filter(&b, std::slice::from_ref(&a), {
                    let emitted = emitted.clone();
                    move || {
                        emitted.fetch_add(1, Ordering::Relaxed);
                        let mut segment = DynSegment::new::<()>();
                        segment.push_arg::<i32>(0);
                        segment.push_arg::<i32>(1);
                        segment.op2r(|a: i32, b: i32| {
                            a.checked_add(b).ok_or_else(|| anyhow::anyhow!("overflow"))
                        })?;
                        Ok(segment)
                    }
                })
                .unwrap();
        } else {
            builder
                .require(&b, std::slice::from_ref(&a), {
                    let emitted = emitted.clone();
                    move || {
                        emitted.fetch_add(1, Ordering::Relaxed);
                        let mut segment = DynSegment::new::<()>();
                        segment.push_arg::<i32>(0);
                        segment.op1(|_: i32| true)?;
                        Ok(segment)
                    }
                })
                .unwrap();
            builder
                .conditional(
                    &[],
                    {
                        let emitted = emitted.clone();
                        move || {
                            emitted.fetch_add(1, Ordering::Relaxed);
                            let mut segment = DynSegment::new::<()>();
                            segment.op0(|| 1i32);
                            Ok(segment)
                        }
                    },
                    vec![(vec![0i32], vec![])],
                    vec![group],
                )
                .unwrap();
        }
        let mut template = builder.finish().unwrap();
        for _ in 0..2 {
            let mut wrapper = CompositionBuilder::new(TypeRegistry::new());
            let a = wrapper
                .parameter("a", TypeShape::Named(std::any::TypeId::of::<i32>()))
                .unwrap();
            wrapper.include(&template, &[("a", a.clone())]).unwrap();
            wrapper.include(&template, &[("a", a)]).unwrap();
            template = wrapper.finish().unwrap();
        }
        let mut modules = ModuleSet::new();
        modules
            .insert_template("native".parse().unwrap(), "copy", template)
            .unwrap();
        modules
            .insert_source(
                "app".parse().unwrap(),
                "app.adm2",
                "use native::copy; sheet app { cell x: i32; relationship copy(a: x); }",
            )
            .unwrap();
        emitted.store(0, Ordering::Relaxed);
        let errors = check_module(
            &"app".parse().unwrap(),
            &modules,
            &TypeRegistry::new(),
            &OpLookup::new(),
        );
        assert_eq!(
            errors.iter().any(|error| error.message.contains("cycle")),
            cycle,
            "{errors:?}"
        );
        assert_eq!(emitted.load(Ordering::Relaxed), 0);
        if cycle {
            modules
                .insert_source(
                    "broken".parse().unwrap(),
                    "broken.adm2",
                    "use missing::thing; sheet broken {}",
                )
                .unwrap();
            let errors = check_module(
                &"app".parse().unwrap(),
                &modules,
                &TypeRegistry::new(),
                &OpLookup::new(),
            );
            assert!(
                errors.iter().any(|error| error.message.contains("cycle")),
                "{errors:?}"
            );
            assert_eq!(emitted.load(Ordering::Relaxed), 0);
        }
    }
}

/// Requires explicit native identity binding and retains unrelated parsed errors.
#[test]
fn native_catalog_binding_is_explicit_and_environment_owned() {
    use adam_lang::type_registry::TypeShape;
    use adam_lang::{
        CompositionBuilder, check_module_with_environment, checking_environment_with_binding,
    };
    use cel_parser::checking::{CheckingEnvironment, HostTypeBinding, MetadataAvailability};
    /// Supplies a nominal native parameter distinct from every language primitive.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Native;
    let mut types = TypeRegistry::new();
    types.register::<Native>("Native").unwrap();
    let mut builder = CompositionBuilder::new(types.clone());
    builder
        .parameter("value", TypeShape::Named(std::any::TypeId::of::<Native>()))
        .unwrap();
    let mut modules = ModuleSet::new();
    let path = "app".parse().unwrap();
    modules
        .insert_template(path, "native", builder.finish().unwrap())
        .unwrap();
    let (environment, binding) =
        checking_environment_with_binding(&types, &OpLookup::new()).unwrap();
    modules.set_native_binding(binding);
    let report = check_module_with_environment(
        &"app".parse().unwrap(),
        &modules,
        &environment,
        MetadataAvailability::Complete,
    );
    assert!(report.diagnostics.is_empty() && report.incomplete.is_empty());
    let imported = adam_lang::AdamCheckingEnvironment::from_parts(
        CheckingEnvironment::from_description(environment.cel().description().clone()).unwrap(),
        environment.cell_types().to_vec(),
    )
    .unwrap();
    let report = check_module_with_environment(
        &"app".parse().unwrap(),
        &modules,
        &imported,
        MetadataAvailability::Complete,
    );
    assert!(
        !report.incomplete.is_empty(),
        "another catalog cannot reuse host bindings"
    );
    let mut binding = HostTypeBinding::new(imported.cel());
    binding
        .bind::<Native>(
            imported.cel(),
            imported.cel().resolve_type("Native").unwrap(),
        )
        .unwrap();
    modules.set_native_binding(binding);
    let report = check_module_with_environment(
        &"app".parse().unwrap(),
        &modules,
        &imported,
        MetadataAvailability::Complete,
    );
    assert!(report.diagnostics.is_empty() && report.incomplete.is_empty());
    let empty = adam_lang::AdamCheckingEnvironment::from_parts(
        CheckingEnvironment::from_description(imported.cel().description().clone()).unwrap(),
        vec![],
    )
    .unwrap();
    let mut binding = HostTypeBinding::new(empty.cel());
    binding
        .bind::<Native>(empty.cel(), empty.cel().resolve_type("Native").unwrap())
        .unwrap();
    modules.set_native_binding(binding);
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        let report =
            check_module_with_environment(&"app".parse().unwrap(), &modules, &empty, availability);
        let findings = if availability == MetadataAvailability::Complete {
            &report.diagnostics
        } else {
            &report.incomplete
        };
        assert!(
            findings
                .iter()
                .any(|e| e.message.contains("unregistered Adam cell storage")),
            "{findings:?}"
        );
    }
    modules
        .insert_source(
            "other".parse().unwrap(),
            "other.adm2",
            "sheet bad { cell x: i32 = true; out y := unknown(1 + true); }",
        )
        .unwrap();
    let report = check_module_with_environment(
        &"app".parse().unwrap(),
        &modules,
        &environment,
        MetadataAvailability::Complete,
    );
    assert!(!report.incomplete.is_empty());
    assert!(report.diagnostics.len() >= 2, "{:?}", report.diagnostics);
}
