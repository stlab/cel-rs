//! Verifies the LSP's imported checking substrate without server configuration or host execution.

#[path = "../../adam-lang/examples/support/application_environment.rs"]
mod application_environment;

use adam_lang::{
    ModuleSet, check_module, check_module_with_environment,
    checking::metadata::{EnvironmentIdentity, export_checking_metadata, import_checking_metadata},
};
use application_environment::{CONTRACT_CASES, application_environment};
use cel_parser::checking::MetadataAvailability;

/// Preserves runtime-host diagnostic messages and authored ranges through pinned import.
#[test]
fn application_metadata_matches_host_module_diagnostics_without_execution() {
    let host = application_environment();
    let before = host.callback_count();
    let identity = EnvironmentIdentity {
        application: "example.application".into(),
        revision: "1".into(),
    };
    let text = export_checking_metadata(&host.types, &host.lookup, &identity).unwrap();
    let environment = import_checking_metadata(&text, &identity).unwrap();
    for &(source, accepted) in CONTRACT_CASES {
        let mut modules = ModuleSet::new();
        let path = "application".parse().unwrap();
        modules
            .insert_source(path, "application.adm2", source)
            .unwrap();
        let report = check_module_with_environment(
            &"application".parse().unwrap(),
            &modules,
            &environment,
            MetadataAvailability::Complete,
        );
        assert!(report.incomplete.is_empty(), "{:?}", report.incomplete);
        assert_eq!(
            report.diagnostics.is_empty(),
            accepted,
            "{source}: {:?}",
            report.diagnostics
        );
        let runtime = check_module(
            &"application".parse().unwrap(),
            &modules,
            &host.types,
            &host.lookup,
        );
        assert_eq!(runtime.len(), report.diagnostics.len(), "{source}");
        for (host, imported) in runtime.iter().zip(&report.diagnostics) {
            assert_eq!(host.message, imported.message, "{source}");
            assert_eq!(host.labels, imported.labels, "{source}");
        }
    }
    assert_eq!(host.callback_count(), before);
}

/// Checks the source example's model without installing or launching the application.
#[test]
fn exported_application_model_checks_with_its_pinned_contract() {
    let host = application_environment();
    let before = host.callback_count();
    let identity = EnvironmentIdentity {
        application: "example.application".into(),
        revision: "1".into(),
    };
    let artifact = export_checking_metadata(&host.types, &host.lookup, &identity).unwrap();
    let environment = import_checking_metadata(&artifact, &identity).unwrap();
    let mut modules = ModuleSet::new();
    let path = "application_metadata".parse().unwrap();
    modules
        .insert_source(
            path,
            "application_metadata.adm2",
            include_str!("../../adam-lang/examples/application_metadata.adm2"),
        )
        .unwrap();
    let report = check_module_with_environment(
        &"application_metadata".parse().unwrap(),
        &modules,
        &environment,
        MetadataAvailability::Complete,
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert!(report.incomplete.is_empty(), "{:?}", report.incomplete);
    assert_eq!(host.callback_count(), before);
}
