//! Verifies identity-pinned, callback-free application checking artifacts.

#[path = "../examples/support/application_environment.rs"]
mod application_environment;

use adam_lang::{
    AdamAstParser, AdamParser, TypeRegistry, check_sheet_with_environment,
    checking::metadata::{EnvironmentIdentity, export_checking_metadata, import_checking_metadata},
};
use application_environment::{CONTRACT_CASES, application_environment};
use cel_parser::{OpLookup, checking::MetadataAvailability};

/// Corrupts one wire fact for boundary-validation testing.
type ArtifactMutation = fn(&mut serde_json::Value);

/// Validates explicit membership without inferring it from CEL capabilities.
#[test]
fn adam_environment_membership_parts_and_foreign_catalogs() {
    use adam_lang::{AdamCheckingEnvironment, checking_environment};
    use cel_parser::{
        Ty,
        checking::{CheckingBuilder, CheckingEnvironment, CheckingType},
    };
    let projected = checking_environment(&TypeRegistry::new(), &OpLookup::new()).unwrap();
    let mut ids = projected.cell_types().to_vec();
    ids.reverse();
    let imported = AdamCheckingEnvironment::from_parts(
        CheckingEnvironment::from_description(projected.cel().description().clone()).unwrap(),
        ids,
    )
    .unwrap();
    assert_eq!(projected.cell_types(), imported.cell_types());
    let duplicate = vec![imported.cell_types()[0]; 2];
    assert!(
        AdamCheckingEnvironment::from_parts(CheckingBuilder::new().finish().unwrap(), duplicate,)
            .err()
            .unwrap()
            .0
            .contains("duplicate")
    );
    assert!(
        AdamCheckingEnvironment::from_parts(
            CheckingBuilder::new().finish().unwrap(),
            vec![u32::MAX],
        )
        .err()
        .unwrap()
        .0
        .contains("unknown")
    );
    let empty =
        AdamCheckingEnvironment::from_parts(CheckingBuilder::new().finish().unwrap(), vec![])
            .unwrap();
    let ast = AdamAstParser::new()
        .parse_str("sheet s { cell n = 1; }")
        .unwrap();
    assert!(
        !check_sheet_with_environment(&ast, &empty, MetadataAvailability::Complete)
            .diagnostics
            .is_empty()
    );
    assert!(matches!(
        empty.cel().type_reference(&Ty::I32),
        Some(CheckingType::Leaf(_))
    ));

    let host = application_environment();
    let left = checking_environment(&host.types, &host.lookup).unwrap();
    let right = import_checking_metadata(
        &export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap(),
        &identity(),
    )
    .unwrap();
    let foreign = left.cel().resolve_type("Widget").unwrap();
    for shape in [
        foreign.clone(),
        Ty::Array(Box::new(foreign.clone())),
        Ty::Tuple(vec![Ty::I32, foreign.clone()]),
        Ty::Callable(vec![foreign.clone()], Box::new(Ty::I32)),
        Ty::Callable(vec![Ty::I32], Box::new(foreign)),
        Ty::Any,
    ] {
        assert!(right.cel().type_reference(&shape).is_none());
    }
}

/// Rejects absent, duplicate, foreign-reference and legacy Adam wire facts strictly.
#[test]
fn adam_storage_wire_validation_is_strict() {
    use serde_json::{Value, json};
    let text =
        export_checking_metadata(&TypeRegistry::new(), &OpLookup::new(), &identity()).unwrap();
    let baseline: Value = serde_json::from_str(&text).unwrap();
    for mutate in [
        (|v: &mut Value| {
            v["environment"]["cellTypes"] = json!([u32::MAX]);
        }) as ArtifactMutation,
        |v| {
            let id = v["environment"]["cellTypes"][0].clone();
            v["environment"]["cellTypes"] = json!([id, id]);
        },
        |v| {
            v["environment"]
                .as_object_mut()
                .unwrap()
                .remove("cellTypes");
        },
        |v| {
            v["environment"].as_object_mut().unwrap().remove("cel");
        },
        |v| {
            v["environment"]["membership"] = json!([]);
        },
        |v| {
            v["environment"] = v["environment"]["cel"].clone();
        },
        |v| {
            v["schemaVersion"] = json!(1);
        },
        |v| {
            v["checkerContract"] = json!("cel-adam-checking/1");
        },
    ] {
        let mut value = baseline.clone();
        mutate(&mut value);
        assert!(import_checking_metadata(&value.to_string(), &identity()).is_err());
    }
    for (needle, replacement) in [
        ("\"cellTypes\":", "\"cellTypes\": [], \"cellTypes\":"),
        ("\"cel\":", "\"cel\": {}, \"cel\":"),
    ] {
        let invalid = text.replacen(needle, replacement, 1);
        assert!(import_checking_metadata(&invalid, &identity()).is_err());
    }
    let mut reordered = baseline;
    reordered["environment"]["cellTypes"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let imported = import_checking_metadata(&reordered.to_string(), &identity()).unwrap();
    assert!(
        imported
            .cell_types()
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    );
}

/// Preserves all repeated-key descriptor facts through canonical export and strict import.
#[test]
fn repeated_type_function_descriptor_metadata_is_canonical() {
    use cel_parser::{ResolvedLeafType, ResolvedType};
    use cel_runtime::{Leaf, ValueType};
    /// Supplies a nominal operand with independently registered capability facts.
    #[derive(Clone, PartialEq, Debug)]
    struct Operand;
    /// Supplies a nominal result independent of builtin and Adam storage registration.
    #[derive(Clone, PartialEq, Debug)]
    struct Product;

    let mut exports = Vec::new();
    for reverse in [false, true] {
        let mut host = application_environment();
        for rich in if reverse {
            [true, false]
        } else {
            [false, true]
        } {
            let operand = ResolvedType::from(ResolvedLeafType::new(
                if rich { "AlphaOperand" } else { "ZetaOperand" },
                if rich {
                    ValueType::cloneable_leaf::<Operand>()
                        .with_debug::<Leaf<Operand>>()
                        .unwrap()
                } else {
                    ValueType::leaf::<Operand>()
                },
            ));
            let argument = ResolvedType::Tuple {
                elements: vec![
                    ResolvedType::Array {
                        element: Box::new(operand.clone()),
                    },
                    ResolvedType::Callable {
                        parameters: vec![operand.clone()],
                        result: Box::new(operand),
                    },
                ],
            };
            let result = ResolvedLeafType::new(
                if rich { "AlphaProduct" } else { "ZetaProduct" },
                if rich {
                    ValueType::cloneable_leaf::<Product>()
                        .with_equality::<Leaf<Product>>()
                        .unwrap()
                } else {
                    ValueType::leaf::<Product>()
                },
            );
            host.types
                .register_type_function("Reconcile", &[argument], result)
                .unwrap();
        }
        let projected = adam_lang::checking_environment(&host.types, &host.lookup).unwrap();
        let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
        let imported = import_checking_metadata(&text, &identity()).unwrap();
        assert_eq!(projected.cel().description(), imported.cel().description());
        assert_eq!(projected.cell_types(), imported.cell_types());
        for name in ["AlphaOperand", "AlphaProduct"] {
            let ty = imported
                .cel()
                .description()
                .types
                .iter()
                .find(|ty| ty.name == name)
                .unwrap();
            assert!(ty.capabilities.cloneable);
        }
        exports.push(text);
    }
    assert_eq!(exports[0], exports[1]);
}

/// Rejects conflicting source-resolvable zero-operand keys without rejecting matching identities.
#[test]
fn imported_zero_operand_type_function_alias_conflicts() {
    use serde_json::{Value, json};
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    let result = value["environment"]["cel"]["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ty| ty["primitive"] == "bool")
        .unwrap()["id"]
        .clone();
    value["environment"]["cel"]["typeFunctions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"Widget", "arguments":[], "result":{"kind":"leaf", "id":result}}));
    assert!(import_checking_metadata(&value.to_string(), &identity()).is_err());
    let result = value["environment"]["cel"]["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ty| {
            ty["aliases"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name == "Widget")
        })
        .unwrap()["id"]
        .clone();
    value["environment"]["cel"]["typeFunctions"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["result"] = json!({"kind":"leaf", "id":result});
    assert!(import_checking_metadata(&value.to_string(), &identity()).is_ok());
}

/// Canonicalizes explicit signatures and preserves nested identity across strict import.
#[test]
fn type_function_alias_metadata_identity_and_order() {
    use cel_parser::{ResolvedLeafType, ResolvedType};
    let mut exports = Vec::new();
    for reverse in [false, true] {
        let mut host = application_environment();
        host.types.register::<i32>("Integer").unwrap();
        let integer = ResolvedType::from(ResolvedLeafType::leaf::<i32>("Integer").unwrap());
        let argument = ResolvedType::Tuple {
            elements: vec![
                ResolvedType::Array {
                    element: Box::new(integer.clone()),
                },
                ResolvedType::Callable {
                    parameters: vec![integer.clone()],
                    result: Box::new(integer.clone()),
                },
            ],
        };
        let result = ResolvedLeafType::leaf::<application_environment::Widget>("Widget").unwrap();
        let signatures = [vec![], vec![argument], vec![integer.clone(), integer]];
        for index in if reverse { [2, 1, 0] } else { [0, 1, 2] } {
            host.types
                .register_type_function("Select", &signatures[index], result.clone())
                .unwrap();
        }
        let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["schemaVersion"], 2);
        assert_eq!(value["checkerContract"], "cel-adam-checking/2");
        assert!(value["environment"]["cel"]["typeFunctions"].is_array());
        let imported = import_checking_metadata(&text, &identity()).unwrap();
        let projected = adam_lang::checking_environment(&host.types, &host.lookup).unwrap();
        for environment in [&projected, &imported] {
            for source in [
                "sheet s { cell n = (|r: RangeInclusive(Integer)| 1)(0..=1); }",
                "sheet s { cell xs: [Select]; }",
                "sheet s { cell xs: [Select(([Integer], Fn((i32,), Integer)))]; }",
                "sheet s { cell xs: [Select(i32, Integer)]; }",
                "sheet s { cell xs: [Handle(Integer)]; }",
            ] {
                let sheet = AdamAstParser::new().parse_str(source).unwrap();
                let report = check_sheet_with_environment(
                    &sheet,
                    environment,
                    MetadataAvailability::Complete,
                );
                assert!(
                    report.diagnostics.is_empty(),
                    "{source}: {:?}",
                    report.diagnostics
                );
                assert!(report.incomplete.is_empty());
            }
        }
        assert_eq!(host.callback_count(), 0);
        exports.push(text);
    }
    assert_eq!(exports[0], exports[1]);
}

/// Rejects missing or malformed explicit signatures instead of inferring applications.
#[test]
fn type_function_metadata_validation_and_no_inference() {
    use serde_json::{Value, json};
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    let baseline: Value = serde_json::from_str(&text).unwrap();
    let mutations: &[ArtifactMutation] = &[
        |value| {
            let signatures = value["environment"]["cel"]["typeFunctions"]
                .as_array_mut()
                .unwrap();
            signatures.retain(|signature| signature["name"] != "RangeInclusive");
        },
        |value| {
            let result = value["environment"]["cel"]["types"]
                .as_array()
                .unwrap()
                .iter()
                .find(|ty| ty["primitive"] == "bool")
                .unwrap()["id"]
                .clone();
            let signature = value["environment"]["cel"]["typeFunctions"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|signature| signature["name"] == "RangeInclusive")
                .unwrap();
            signature["result"] = json!({"kind":"leaf", "id":result});
        },
        |value| {
            value["environment"]["cel"]
                .as_object_mut()
                .unwrap()
                .remove("typeFunctions");
        },
        |value| {
            value["environment"]["cel"]["typeFunctions"][0]["name"] = json!("Fn");
        },
        |value| {
            value["environment"]["cel"]["typeFunctions"][0]["name"] = json!("A".repeat(4097));
        },
        |value| {
            value["environment"]["cel"]["typeFunctions"][0]["name"] = json!("Apply(i32)");
        },
        |value| {
            value["environment"]["cel"]["typeFunctions"][0]["arguments"] =
                json!([{"kind":"leaf", "id":4294967295u32}]);
        },
        |value| {
            value["environment"]["cel"]["typeFunctions"][0]["result"] =
                json!({"kind":"leaf", "id":4294967295u32});
        },
        |value| {
            value["environment"]["cel"]["typeFunctions"][0]["result"] =
                json!({"kind":"tuple", "elements":[]});
        },
        |value| {
            let signature = value["environment"]["cel"]["typeFunctions"][0].clone();
            value["environment"]["cel"]["typeFunctions"]
                .as_array_mut()
                .unwrap()
                .push(signature);
        },
        |value| {
            let mut signature = value["environment"]["cel"]["typeFunctions"][0].clone();
            let result = value["environment"]["cel"]["types"]
                .as_array()
                .unwrap()
                .iter()
                .find(|ty| ty["primitive"] == "bool")
                .unwrap()["id"]
                .clone();
            signature["result"] = json!({"kind":"leaf", "id":result});
            value["environment"]["cel"]["typeFunctions"]
                .as_array_mut()
                .unwrap()
                .push(signature);
        },
        |value| {
            let mut shape = json!({"kind":"tuple", "elements":[]});
            for _ in 0..64 {
                shape = json!({"kind":"array", "element":shape});
            }
            value["environment"]["cel"]["typeFunctions"][0]["arguments"] = json!([shape]);
        },
    ];
    for (index, mutate) in mutations.iter().enumerate() {
        let mut value = baseline.clone();
        mutate(&mut value);
        assert!(
            import_checking_metadata(&value.to_string(), &identity()).is_err(),
            "mutation {index}"
        );
    }
    let mut value = baseline;
    value["environment"]["cel"]["typeFunctions"]
        .as_array_mut()
        .unwrap()
        .retain(|signature| signature["name"] != "Handle");
    let imported = import_checking_metadata(&value.to_string(), &identity()).unwrap();
    let sheet = AdamAstParser::new()
        .parse_str("sheet s { cell xs: [Handle(i32)]; }")
        .unwrap();
    let report = check_sheet_with_environment(&sheet, &imported, MetadataAvailability::Complete);
    assert!(!report.diagnostics.is_empty());
    assert!(report.incomplete.is_empty());
    assert_eq!(host.callback_count(), 0);
}

/// Keeps known declaration and consumer errors after importing partial annotations.
#[test]
fn task7_partial_annotations_survive_metadata_import() {
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    let imported = import_checking_metadata(&text, &identity()).unwrap();
    for availability in [
        MetadataAvailability::Complete,
        MetadataAvailability::Unavailable,
    ] {
        for (source, findings) in [
            (
                "sheet app { cell x: (Missing, bool) = (0, 1); out y := x.1 + 1; }",
                &["initializer: type mismatch", "`+` is not defined"][..],
            ),
            (
                "sheet app { cell x: [[(Missing, bool)]] = [[(0, 1)]]; }",
                &["initializer: type mismatch"][..],
            ),
            (
                "sheet app { cell f: Fn((Missing, bool), i32) = |a: i32, b: bool| 1; out x := f(0, 1); }",
                &["callable argument type mismatch"][..],
            ),
        ] {
            let sheet = AdamAstParser::new().parse_str(source).unwrap();
            let report = check_sheet_with_environment(&sheet, &imported, availability);
            for finding in findings {
                assert!(
                    report
                        .diagnostics
                        .iter()
                        .any(|e| e.message().contains(finding)),
                    "{source}: {:?}",
                    report.diagnostics
                );
            }
            assert_eq!(
                report
                    .diagnostics
                    .iter()
                    .chain(&report.incomplete)
                    .filter(|e| e.message().contains("unknown type"))
                    .count(),
                1
            );
            assert_eq!(
                report
                    .incomplete
                    .iter()
                    .filter(|e| e.message().contains("unknown type"))
                    .count(),
                usize::from(availability == MetadataAvailability::Unavailable)
            );
            let mut modules = adam_lang::ModuleSet::new();
            modules
                .insert_source("app".parse().unwrap(), "partial.adm2", source)
                .unwrap();
            let module = adam_lang::check_module_with_environment(
                &"app".parse().unwrap(),
                &modules,
                &imported,
                availability,
            );
            assert_eq!(
                module.diagnostics.len(),
                report.diagnostics.len(),
                "{source}: {:?}",
                module.diagnostics
            );
            assert_eq!(
                module
                    .incomplete
                    .iter()
                    .filter(|e| e.message.contains("unknown type"))
                    .count(),
                usize::from(availability == MetadataAvailability::Unavailable)
            );
        }
    }
    assert_eq!(host.callback_count(), 0);
}

/// Returns the fixture's application-owned contract identity.
fn identity() -> EnvironmentIdentity {
    EnvironmentIdentity {
        application: "example.application".into(),
        revision: "1".into(),
    }
}

/// Round-trips complete contracts without executing any registered callback.
#[test]
fn runtime_export_and_import_preserve_host_contracts() {
    let host = application_environment();
    let before = host.callback_count();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    assert_eq!(
        text,
        export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap()
    );
    assert!(text.contains("\"kind\""));
    let another = application_environment();
    assert_eq!(
        text,
        export_checking_metadata(&another.types, &another.lookup, &identity()).unwrap()
    );
    let environment = import_checking_metadata(&text, &identity()).unwrap();
    assert_eq!(
        environment.cel().resolve_type("Widget"),
        environment.cel().resolve_type("WidgetAlias")
    );
    assert_ne!(
        environment.cel().resolve_type("Widget"),
        environment.cel().resolve_type("Other")
    );
    let Some(cel_parser::Ty::Registered(widget)) = environment.cel().resolve_type("Widget") else {
        panic!("import must preserve a genuinely nominal widget");
    };
    assert_eq!(widget.type_id(), None);
    assert!(!environment.cel().description().functions.is_empty());
    for &(source, accepted) in CONTRACT_CASES {
        let sheet = AdamAstParser::new().parse_str(source).unwrap();
        let report =
            check_sheet_with_environment(&sheet, &environment, MetadataAvailability::Complete);
        assert!(
            report.incomplete.is_empty(),
            "{source}: {:?}",
            report.incomplete
        );
        assert_eq!(
            report.diagnostics.is_empty(),
            accepted,
            "{source}: {:?}",
            report.diagnostics
        );
    }
    assert_eq!(host.callback_count(), before);
    // Executing compilation is a separate host action, after the nonexecution assertion.
    for &(source, accepted) in CONTRACT_CASES {
        let host = application_environment();
        let result = AdamParser::new(host.types, host.lookup).parse_str(source);
        assert_eq!(result.is_ok(), accepted, "{source}: {:?}", result.err());
    }
    let mut executed_host = application_environment();
    let before = executed_host.callback_count();
    let source = include_str!("../examples/application_metadata.adm2");
    let result = AdamParser::new(
        std::mem::take(&mut executed_host.types),
        std::mem::take(&mut executed_host.lookup),
    )
    .parse_str(source);
    assert!(result.is_ok(), "{:?}", result.err());
    assert!(
        executed_host.callback_count() > before,
        "the same callbacks are live during runtime construction"
    );
}

/// Rejects invalid bytes, incompatible headers, incomplete facts, and opaque scopes.
#[test]
fn metadata_validation_rejects_unusable_artifacts() {
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    for (old, new, category) in [
        (
            "\"schemaVersion\": 2",
            "\"schemaVersion\": 1",
            "schemaVersion",
        ),
        (
            "cel-adam-checking/2",
            "cel-adam-checking/1",
            "checkerContract",
        ),
        ("example.application", "", "application"),
        ("example.application", "another.application", "application"),
        ("\"revision\": \"1\"", "\"revision\": \"0\"", "revision"),
        ("\"revision\": \"1\"", "\"revision\": \"\"", "revision"),
    ] {
        assert!(text.contains(old), "{old}: {text}");
        let error = import_checking_metadata(&text.replacen(old, new, 1), &identity())
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(category), "{error}");
        assert!(
            error.contains("regenerate")
                || error.contains("compatible")
                || error.contains("correct"),
            "{error}"
        );
    }
    for malformed in ["{", &format!("{}0{}", "[".repeat(200), "]".repeat(200))] {
        let error = import_checking_metadata(malformed, &identity())
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("JSON") && error.contains("regenerate"),
            "{error}"
        );
    }
    let mut opaque = OpLookup::new();
    opaque.push_scope(|_, _, _, _| panic!("metadata must never probe callbacks"));
    let error = export_checking_metadata(&TypeRegistry::new(), &opaque, &identity())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("registration") && error.contains("complete"),
        "{error}"
    );
    let mut opaque = OpLookup::new();
    opaque.push_library_scope(|_, _, _, _| panic!("metadata must never probe library callbacks"));
    let error = export_checking_metadata(&TypeRegistry::new(), &opaque, &identity())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("registration") && error.contains("complete"),
        "{error}"
    );
    let mut legacy = OpLookup::new();
    legacy.register_tuple_op(cel_parser::op_table::TupleOpSignature {
        name: "legacy".into(),
        shape: vec![std::any::TypeId::of::<i32>()],
        tuple_operand_index: 0,
        operand_type_ids: vec![],
        op_fn: |_, _| panic!("metadata must never probe tuple callbacks"),
    });
    let error = export_checking_metadata(&TypeRegistry::new(), &legacy, &identity())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("tuple") && error.contains("complete"),
        "{error}"
    );
}

/// Does not merge the application's catalog with optional bundled libraries.
#[test]
fn application_environment_does_not_gain_bundled_libraries() {
    let environment = import_checking_metadata(
        &export_checking_metadata(&TypeRegistry::new(), &OpLookup::new(), &identity()).unwrap(),
        &identity(),
    )
    .unwrap();
    let mut types = TypeRegistry::new();
    let mut lookup = OpLookup::new();
    cel_std::install(&mut lookup);
    cel_euclid::install(&mut lookup);
    cel_euclid::register_adam_types(&mut types).unwrap();
    let installed = import_checking_metadata(
        &export_checking_metadata(&types, &lookup, &identity()).unwrap(),
        &identity(),
    )
    .unwrap();
    for source in [
        "sheet app { out x := sin(1.0); }",
        "sheet app { out x := Point2D { x: 1.0, y: 2.0 }; }",
    ] {
        let sheet = AdamAstParser::new().parse_str(source).unwrap();
        let report =
            check_sheet_with_environment(&sheet, &environment, MetadataAvailability::Complete);
        assert!(!report.diagnostics.is_empty());
        assert!(report.incomplete.is_empty());
        let report =
            check_sheet_with_environment(&sheet, &installed, MetadataAvailability::Complete);
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        assert!(report.incomplete.is_empty());
    }
}

/// Rejects malformed shared facts instead of publishing a partially usable catalog.
#[test]
fn metadata_description_validation_is_strict_and_actionable() {
    use serde_json::{Value, json};
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    let baseline: Value = serde_json::from_str(&text).unwrap();
    let cases: &[(&str, ArtifactMutation)] = &[
        ("nominal identity", |v| {
            let duplicate = v["environment"]["cel"]["types"][0].clone();
            v["environment"]["cel"]["types"]
                .as_array_mut()
                .unwrap()
                .push(duplicate);
        }),
        ("alias", |v| {
            let leaf = v["environment"]["cel"]["types"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|ty| {
                    ty["aliases"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|a| a == "Handle(i32)")
                })
                .unwrap();
            leaf["aliases"] = json!(["Handle(i32,)"]);
        }),
        ("shape leaf", |v| {
            v["environment"]["cel"]["operations"][0]["result"] =
                json!({"kind":"leaf","id":4294967295u32})
        }),
        ("signature", |v| {
            let mut duplicate = v["environment"]["cel"]["operations"][0].clone();
            duplicate["result"] = json!({"kind":"tuple", "elements":[]});
            v["environment"]["cel"]["operations"]
                .as_array_mut()
                .unwrap()
                .push(duplicate);
        }),
        ("primitive capabilities", |v| {
            let i32 = v["environment"]["cel"]["types"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|ty| ty["primitive"] == "i32")
                .unwrap();
            i32["capabilities"]["comparable"] = json!(false);
        }),
        ("range capability", |v| {
            let range = v["environment"]["cel"]["types"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|ty| {
                    ty["aliases"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|a| a == "RangeInclusive(i32)")
                })
                .unwrap();
            range["range_element"] = Value::Null;
        }),
        ("function identity", |v| {
            v["environment"]["cel"]["functions"][0]["marker"] = json!(4294967295u32)
        }),
        ("record identity", |v| {
            v["environment"]["cel"]["records"][0]["ty"] = json!(4294967295u32)
        }),
        ("range element", |v| {
            v["environment"]["cel"]["types"][0]["range_element"] = json!(4294967295u32)
        }),
        ("builtin", |v| {
            v["environment"]["cel"]["builtin_contract"] = json!(2)
        }),
        ("unknown field", |v| {
            v["environment"]["cel"]["executable"] = json!(true)
        }),
        ("unknown field", |v| {
            v["environment"]["cel"]["types"][0]["TypeId"] = json!("not allowed")
        }),
        ("unknown field", |v| {
            v["environment"]["cel"]["types"][0]["capabilities"]["emit"] = json!(true)
        }),
        ("unknown variant", |v| {
            v["environment"]["cel"]["operations"][0]["result"] = json!({"kind":"any"})
        }),
        ("unknown field", |v| {
            v["environment"]["cel"]["operations"][0]["result"]["pointer"] = json!(0)
        }),
        ("missing field", |v| {
            v["environment"]["cel"]["types"][0]
                .as_object_mut()
                .unwrap()
                .remove("primitive");
        }),
        ("missing field", |v| {
            v["environment"]["cel"]["types"][0]
                .as_object_mut()
                .unwrap()
                .remove("range_element");
        }),
        ("missing field", |v| {
            v["environment"]["cel"]["types"][0]["capabilities"]
                .as_object_mut()
                .unwrap()
                .remove("default_available");
        }),
    ];
    for &(category, mutate) in cases {
        let mut value = baseline.clone();
        mutate(&mut value);
        let result = import_checking_metadata(&value.to_string(), &identity());
        assert!(result.is_err(), "accepted invalid {category}");
        let error = result.err().unwrap().to_string();
        assert!(error.contains(category), "{category}: {error}");
        assert!(error.contains("regenerate"), "{error}");
    }
}

/// Accepts nominal recursion but rejects overdeep trees before recursive decoding.
#[test]
fn nominal_recursion_is_valid_and_structural_nesting_is_bounded() {
    use serde_json::{Value, json};
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    let id = value["environment"]["cel"]["records"][0]["ty"].clone();
    value["environment"]["cel"]["records"][0]["fields"] =
        json!([["next", {"kind":"leaf", "id":id}]]);
    assert!(import_checking_metadata(&value.to_string(), &identity()).is_ok());
    let mut shape = json!({"kind":"leaf", "id":id});
    for _ in 0..56 {
        shape = json!({"kind":"array", "element":shape});
    }
    value["environment"]["cel"]["records"][0]["fields"][0][1] = shape.clone();
    assert!(import_checking_metadata(&value.to_string(), &identity()).is_ok());
    shape = json!({"kind":"array", "element":shape});
    value["environment"]["cel"]["records"][0]["fields"][0][1] = shape;
    let error = import_checking_metadata(&value.to_string(), &identity())
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("JSON depth") && error.contains("regenerate"),
        "{error}"
    );
}

/// Rejects missing or blank identity pins, duplicate fields, trailing input, and huge artifacts.
#[test]
fn metadata_envelope_and_resource_limits_are_enforced() {
    let host = application_environment();
    let text = export_checking_metadata(&host.types, &host.lookup, &identity()).unwrap();
    for expected in [
        EnvironmentIdentity {
            application: " ".into(),
            revision: "1".into(),
        },
        EnvironmentIdentity {
            application: "example.application".into(),
            revision: "".into(),
        },
    ] {
        assert!(import_checking_metadata(&text, &expected).is_err());
        assert!(export_checking_metadata(&host.types, &host.lookup, &expected).is_err());
    }
    for invalid in [
        text.replacen(
            "\"schemaVersion\": 2",
            "\"schemaVersion\": 2, \"schemaVersion\": 2",
            1,
        ),
        format!("{text} null"),
        text.replacen("\"application\":", "\"unexpected\":", 1),
        " ".repeat(8 * 1024 * 1024 + 1),
    ] {
        let error = import_checking_metadata(&invalid, &identity())
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("JSON") && error.contains("regenerate"),
            "{error}"
        );
    }
    let escaped = EnvironmentIdentity {
        application: format!("quoted\\\"{}{}", "[".repeat(100), "}".repeat(100)),
        revision: "revision\\\"}".into(),
    };
    let text = export_checking_metadata(&host.types, &host.lookup, &escaped).unwrap();
    assert!(import_checking_metadata(&text, &escaped).is_ok());
    let oversized_identity = EnvironmentIdentity {
        application: "a".repeat(8 * 1024 * 1024),
        revision: "1".into(),
    };
    let error = export_checking_metadata(&host.types, &host.lookup, &oversized_identity)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("JSON size") && error.contains("regenerate"),
        "{error}"
    );
}

/// Preserves selected primitive default policy rather than restoring builtin defaults.
#[test]
fn primitive_alias_default_policy_survives_import() {
    let mut types = TypeRegistry::new();
    types.register_no_default::<i32>("Integer").unwrap();
    let lookup = OpLookup::new();
    let environment = import_checking_metadata(
        &export_checking_metadata(&types, &lookup, &identity()).unwrap(),
        &identity(),
    )
    .unwrap();
    for name in ["i32", "Integer"] {
        let source = format!("sheet app {{ cell x: {name}; }}");
        let sheet = AdamAstParser::new().parse_str(&source).unwrap();
        let report =
            check_sheet_with_environment(&sheet, &environment, MetadataAvailability::Complete);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|e| e.message().contains("has no default")),
            "{:?}",
            report.diagnostics
        );
        assert!(report.incomplete.is_empty());
    }
}
