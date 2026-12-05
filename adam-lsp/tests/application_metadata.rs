//! Verifies the LSP's imported checking substrate without server configuration or host execution.

#[path = "../../adam-lang/examples/support/application_environment.rs"]
mod application_environment;

use adam_lang::{
    ModuleSet, check_module, check_module_with_environment,
    checking::metadata::{EnvironmentIdentity, export_checking_metadata, import_checking_metadata},
};
use application_environment::{CONTRACT_CASES, application_environment};
use cel_parser::checking::MetadataAvailability;
use lsp_server::{Connection, Message, Notification, Request};
use lsp_types::PublishDiagnosticsParams;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

/// Exports the callback-counted host's actual registrations for the wire boundary.
fn artifact() -> Value {
    let host = application_environment();
    let text = export_checking_metadata(
        &host.types,
        &host.lookup,
        &EnvironmentIdentity {
            application: "example.application".into(),
            revision: "1".into(),
        },
    )
    .unwrap();
    assert_eq!(host.callback_count(), 0);
    json!({"uri":"file:///workspace/.adam/environment.json","text":text,
        "expected":{"application":"example.application","revision":"1"}})
}

/// Owns an attached in-memory server and its publication barrier.
struct Session {
    client: Connection,
    thread: std::thread::JoinHandle<anyhow::Result<()>>,
}

impl Session {
    /// Initializes a server from caller-owned text snapshots.
    fn new(options: Value) -> Self {
        let (server, client) = Connection::memory();
        let thread = std::thread::spawn(move || adam_lsp::serve(&server));
        client
            .sender
            .send(Message::Request(Request::new(
                1.into(),
                "initialize".into(),
                json!({"initializationOptions":options}),
            )))
            .unwrap();
        assert!(
            matches!(client.receiver.recv_timeout(Duration::from_secs(10)).unwrap(), Message::Response(r) if r.response_result.is_ok())
        );
        let session = Self { client, thread };
        session.notify("initialized", json!({}));
        session
    }

    /// Sends one complete client notification without filesystem access.
    fn notify(&self, method: &str, params: Value) {
        self.client
            .sender
            .send(Message::Notification(Notification::new(
                method.into(),
                params,
            )))
            .unwrap();
    }

    /// Opens an unregistered source using the session environment.
    fn open(&self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{
                "uri":uri,"languageId":"adam-lang","version":1,"text":text
            }}),
        );
    }

    /// Collects publications preceding a request barrier, keyed by their actual owner.
    fn publications(&self) -> BTreeMap<String, PublishDiagnosticsParams> {
        self.client
            .sender
            .send(Message::Request(Request::new(
                3.into(),
                "barrier".into(),
                Value::Null,
            )))
            .unwrap();
        let mut output = BTreeMap::new();
        loop {
            match self
                .client
                .receiver
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
            {
                Message::Response(_) => return output,
                Message::Notification(notification) => {
                    let publication: PublishDiagnosticsParams =
                        serde_json::from_value(notification.params).unwrap();
                    output.insert(publication.uri.as_str().into(), publication);
                }
                other => panic!("unexpected message: {other:?}"),
            }
        }
    }

    /// Completes the protocol and joins its attached helper thread.
    fn finish(self) {
        self.client
            .sender
            .send(Message::Request(Request::new(
                4.into(),
                "shutdown".into(),
                Value::Null,
            )))
            .unwrap();
        assert!(
            matches!(self.client.receiver.recv_timeout(Duration::from_secs(10)).unwrap(), Message::Response(r) if r.response_result.is_ok())
        );
        self.notify("exit", Value::Null);
        self.thread.join().unwrap().unwrap();
    }
}

/// Matches library storage membership for whole snapshots, loose sources, and missing metadata.
#[test]
fn adam_storage_membership_reaches_lsp_sources_and_modules() {
    use adam_lang::{AdamAstParser, TypeRegistry, check_sheet_with_environment};
    use cel_parser::OpLookup;
    for (registered, authoritative) in [(false, true), (true, true), (false, false)] {
        let mut types = TypeRegistry::new();
        types.register::<i32>("Integer").unwrap();
        if registered {
            types
                .register_no_default::<std::ops::Range<i32>>("Range(i32)")
                .unwrap();
        }
        let identity = EnvironmentIdentity {
            application: "lsp-storage".into(),
            revision: "1".into(),
        };
        let text = export_checking_metadata(&types, &OpLookup::new(), &identity).unwrap();
        let environment = import_checking_metadata(&text, &identity).unwrap();
        let cases = [
            "sheet app { cell r = 0..10; }",
            "sheet app { cell r: [Range(i32)] = []: [Range(i32)]; }",
            "sheet app { cell n = 1 filter 0..=10; }",
            "sheet app { cell n = (|r: RangeInclusive(Integer)| 1)(0..=10); }",
            "sheet app { cell r: (Missing, Range(i32), bool) = (0, 0..10, 1); }",
        ];
        let records: Vec<_> = cases.iter().enumerate().map(|(i, source)| {
            json!({"path":format!("module{i}"),"uri":format!("file:///module{i}.adm2"),"text":source})
        }).collect();
        let snapshot = if authoritative {
            json!({"uri":"file:///environment.json", "text":text,
                "expected":{"application":identity.application,"revision":identity.revision}})
        } else {
            Value::Null
        };
        let session =
            Session::new(json!({"checkingEnvironment":snapshot, "moduleSources":records}));
        for (i, source) in cases.iter().enumerate() {
            session.open(&format!("file:///loose{i}.adm2"), source);
        }
        let publications = session.publications();
        for (i, source) in cases.iter().enumerate() {
            let ast = AdamAstParser::new().parse_str(source).unwrap();
            let library =
                check_sheet_with_environment(&ast, &environment, MetadataAvailability::Complete);
            for kind in ["module", "loose"] {
                let uri = format!("file:///{kind}{i}.adm2");
                let diagnostics = &publications[&uri].diagnostics;
                let storage = diagnostics
                    .iter()
                    .find(|d| d.message.contains("unregistered Adam cell storage"));
                if i < 2 || i == 4 {
                    if authoritative && registered {
                        assert!(storage.is_none(), "{uri}: {diagnostics:?}");
                    } else {
                        assert_eq!(
                            storage.unwrap().severity,
                            Some(if authoritative {
                                lsp_types::DiagnosticSeverity::ERROR
                            } else {
                                lsp_types::DiagnosticSeverity::WARNING
                            })
                        );
                    }
                }
                if authoritative {
                    let errors = diagnostics
                        .iter()
                        .filter(|d| {
                            d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
                                && !d.message.contains("incomplete")
                        })
                        .count();
                    assert_eq!(errors, library.diagnostics.len(), "{uri}: {diagnostics:?}");
                } else {
                    if i != 2 {
                        assert!(
                            diagnostics.iter().any(|d| d.message.contains("incomplete")),
                            "{uri}: {diagnostics:?}"
                        );
                    }
                    if i == 4 {
                        assert!(
                            diagnostics
                                .iter()
                                .any(|d| d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
                                    && d.message.contains("type mismatch")),
                            "{uri}: {diagnostics:?}"
                        );
                    }
                }
            }
        }
        session.finish();
    }
}

/// Publishes known annotation sibling errors independently of missing metadata.
#[test]
fn task7_partial_annotations_reach_lsp_diagnostics() {
    for environment in [Value::Null, artifact()] {
        let authoritative = !environment.is_null();
        let session = Session::new(json!({"checkingEnvironment":environment}));
        for (uri, source) in [
            (
                "file:///partial.adm2",
                "sheet app { cell x: (Missing, bool) = (0, 1); out y := x.1 + 1; }",
            ),
            (
                "file:///array.adm2",
                "sheet app { cell x: [[(Missing, bool)]] = [[(0, 1)]]; }",
            ),
            (
                "file:///callable.adm2",
                "sheet app { cell f: Fn((Missing, bool), i32) = |a: i32, b: bool| 1; out x := f(0, 1); }",
            ),
        ] {
            session.open(uri, source);
        }
        let output = session.publications();
        for uri in [
            "file:///partial.adm2",
            "file:///array.adm2",
            "file:///callable.adm2",
        ] {
            let diagnostics = &output[uri].diagnostics;
            assert!(
                diagnostics.iter().any(|d| d.message.contains("mismatch")
                    && d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)),
                "{diagnostics:?}"
            );
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.message.contains("unknown type")
                        && d.severity
                            == Some(if authoritative {
                                lsp_types::DiagnosticSeverity::ERROR
                            } else {
                                lsp_types::DiagnosticSeverity::WARNING
                            })),
                "{diagnostics:?}"
            );
        }
        session.finish();
    }
}

/// Publishes independent result and recovered-body errors under both metadata policies.
#[test]
fn partial_typing_and_recovered_bodies_reach_transport_diagnostics() {
    for environment in [Value::Null, artifact()] {
        let authoritative = !environment.is_null();
        let rejected = "use absent::thing; sheet app { cell x: i32 = true; cell y malformed; }";
        let session = Session::new(json!({"checkingEnvironment":environment,"moduleSources":[
            {"path":"app","uri":"file:///registered.adm2","text":rejected},
            {"path":"consumer","uri":"file:///consumer.adm2","text":"use app::app; sheet consumer { cell x: i32 = false; }"}
        ]}));
        for (uri, text) in [
            (
                "file:///logical.adm2",
                "sheet app { cell x: i32 = missing && true; }",
            ),
            (
                "file:///cast.adm2",
                "sheet app { cell x: i32 = missing as bool; }",
            ),
            (
                "file:///multiple.adm2",
                "sheet app { cell x: i32 = true; cell y malformed; } sheet other {}",
            ),
            ("file:///import.adm2", rejected),
        ] {
            session.open(uri, text);
        }
        let output = session.publications();
        for uri in [
            "file:///registered.adm2",
            "file:///consumer.adm2",
            "file:///logical.adm2",
            "file:///cast.adm2",
            "file:///multiple.adm2",
            "file:///import.adm2",
        ] {
            let diagnostics = &output[uri].diagnostics;
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.message.contains("type mismatch")
                        && d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)),
                "{uri}: {diagnostics:?}"
            );
            if !authoritative || !(uri.contains("logical") || uri.contains("cast")) {
                assert!(
                    diagnostics.iter().any(|d| d.message.contains("incomplete")
                        && d.severity == Some(lsp_types::DiagnosticSeverity::WARNING)),
                    "{uri}: {diagnostics:?}"
                );
            }
            if uri.contains("logical") || uri.contains("cast") {
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.message.contains("unknown name `missing`")),
                    "{uri}: {diagnostics:?}"
                );
            } else if !uri.contains("consumer") {
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.message.contains("expected `:`")),
                    "{uri}: {diagnostics:?}"
                );
            }
        }
        session.finish();
    }
}

/// Shares authoritative imports across registered and unregistered sources without library merging.
#[test]
fn session_environment_is_authoritative_for_all_sources() {
    let session = Session::new(json!({"moduleSources":[{
        "path":"app","uri":"file:///app.adm2","text":"sheet app { cell x: Widget; }"
    }],"checkingEnvironment":artifact()}));
    session.open(
        "file:///loose.adm2",
        include_str!("../../adam-lang/examples/application_metadata.adm2"),
    );
    let publications = session.publications();
    assert_eq!(publications.len(), 2);
    assert!(
        publications.values().all(|p| p.diagnostics.is_empty()),
        "{publications:?}"
    );
    session.open(
        "file:///geometry.adm2",
        "sheet app { out p := Point2D { x: 1.0, y: 2.0 }; }",
    );
    let publications = session.publications();
    assert!(
        publications["file:///geometry.adm2"]
            .diagnostics
            .iter()
            .any(|d| d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
                && !d.message.contains("incomplete")),
        "{publications:?}"
    );
    session.finish();
}

/// Retains source ownership and independent diagnostics across stale, partial and removal snapshots.
#[test]
fn failed_import_recovery_removal_and_partial_refresh_preserve_owners() {
    let records = json!([
        {"path":"lib","uri":"file:///lib.adm2","text":"sheet pair(a: Widget) {}"},
        {"path":"app","uri":"file:///app.adm2",
         "text":"use lib::pair; sheet app { cell x: Widget; relationship pair(a: x); }"}
    ]);
    let session = Session::new(json!({"moduleSources":records,"checkingEnvironment":artifact()}));
    session.open(
        "file:///invalid.adm2",
        "sheet bad { cell x: i32 = true; cell y broken; }",
    );
    session.publications();
    let mut stale = artifact();
    stale["expected"]["revision"] = json!("2");
    session.notify(
        "workspace/didChangeConfiguration",
        json!({"settings":{"moduleSources":records,"checkingEnvironment":stale}}),
    );
    let publications = session.publications();
    assert!(
        publications["file:///app.adm2"]
            .diagnostics
            .iter()
            .any(|d| d.message.contains("revision")),
        "{publications:?}"
    );
    assert!(
        publications["file:///lib.adm2"]
            .diagnostics
            .iter()
            .any(|d| d.message.contains("revision")),
        "{publications:?}"
    );
    assert!(
        publications["file:///invalid.adm2"]
            .diagnostics
            .iter()
            .any(|d| d.source.as_deref() == Some("adam-lang")),
        "{publications:?}"
    );
    assert!(
        publications["file:///invalid.adm2"]
            .diagnostics
            .iter()
            .any(|d| d.message.contains("type mismatch")),
        "{publications:?}"
    );
    assert!(
        publications["file:///invalid.adm2"]
            .diagnostics
            .iter()
            .any(|d| d.message.contains("declaration")),
        "{publications:?}"
    );
    session.notify(
        "workspace/didChangeConfiguration",
        json!({"settings":{"moduleSources":records,"checkingEnvironment":artifact()}}),
    );
    assert!(
        session.publications()["file:///app.adm2"]
            .diagnostics
            .is_empty()
    );
    for settings in [
        json!({"moduleSources":[]}),
        json!({"checkingEnvironment":null}),
        json!({"unrelated":true}),
        json!({"moduleSources":[],"moduleSourcesError":"bad","checkingEnvironment":null}),
        json!({"moduleSources":[],"checkingEnvironment":null,"checkingEnvironmentError":"bad"}),
        json!({"moduleSources":[],"checkingEnvironmentError":42}),
    ] {
        session.notify(
            "workspace/didChangeConfiguration",
            json!({"settings":settings}),
        );
        let publications = session.publications();
        assert!(
            !publications["file:///app.adm2"].diagnostics.is_empty(),
            "{publications:?}"
        );
    }
    session.notify(
        "workspace/didChangeConfiguration",
        json!({"settings":{"moduleSources":[],"checkingEnvironment":null}}),
    );
    let publications = session.publications();
    assert!(publications["file:///app.adm2"].diagnostics.is_empty());
    assert!(publications["file:///lib.adm2"].diagnostics.is_empty());
    session.open("file:///unknown.adm2", "sheet app { cell x: Widget; }");
    let publications = session.publications();
    assert!(
        publications["file:///unknown.adm2"]
            .diagnostics
            .iter()
            .any(
                |d| d.severity == Some(lsp_types::DiagnosticSeverity::WARNING)
                    && d.message.contains("incomplete")
            ),
        "{publications:?}"
    );
    session.finish();
}

/// Keeps last valid ownership for rejected metadata instead of accepting a coupled removal.
#[test]
fn rejected_environment_snapshots_cannot_remove_source_owners() {
    let records =
        json!([{"path":"app","uri":"file:///app.adm2","text":"sheet app { cell x: Widget; }"}]);
    let session = Session::new(json!({"moduleSources":records,"checkingEnvironment":artifact()}));
    for mut snapshot in [
        json!({"checkingEnvironment":42}),
        json!({"checkingEnvironment":{"uri":"file:///broken-environment.json","text":42,"expected":{"application":"host","revision":"1"}}}),
        json!({"checkingEnvironment":{"uri":"relative","text":"{}","expected":{"application":"host","revision":"1"}}}),
        json!({"checkingEnvironment":{"uri":"file:///env","text":"not JSON","expected":{"application":"host","revision":"1"}}}),
        json!({"checkingEnvironmentError":"artifact deleted; regenerate it"}),
    ] {
        snapshot["moduleSources"] = json!([]);
        session.notify(
            "workspace/didChangeConfiguration",
            json!({"settings":snapshot}),
        );
        let publications = session.publications();
        assert!(
            publications["file:///app.adm2"]
                .diagnostics
                .iter()
                .any(|d| d.source.as_deref() == Some("adam-lang configuration")),
            "{publications:?}"
        );
        if snapshot
            .get("checkingEnvironment")
            .and_then(|value| value.get("uri"))
            .and_then(Value::as_str)
            == Some("file:///broken-environment.json")
        {
            assert!(
                publications["file:///app.adm2"]
                    .diagnostics
                    .iter()
                    .any(|d| d.message.contains("file:///broken-environment.json")
                        && d.message.contains("text")),
                "{publications:?}"
            );
        }
    }
    session.notify(
        "workspace/didChangeConfiguration",
        json!({"settings":{"moduleSources":[],"checkingEnvironment":null}}),
    );
    assert!(
        session.publications()["file:///app.adm2"]
            .diagnostics
            .is_empty()
    );
    session.finish();
}

/// Projects the fixture's accepted and rejected contracts through the configured editor session.
#[test]
fn configured_editor_matches_application_contract_cases() {
    let session = Session::new(json!({"checkingEnvironment":artifact()}));
    for &(source, accepted) in CONTRACT_CASES {
        session.open("file:///application.adm2", source);
        let publications = session.publications();
        let diagnostics = &publications["file:///application.adm2"].diagnostics;
        assert_eq!(
            diagnostics.is_empty(),
            accepted,
            "{source}: {diagnostics:?}"
        );
        assert!(
            !diagnostics
                .iter()
                .any(|d| d.message.contains("unavailable metadata")),
            "{diagnostics:?}"
        );
    }
    session.finish();
}

/// Avoids guessing optional-library contracts after an application import fails.
#[test]
fn failed_import_checks_only_independently_known_builtin_facts() {
    let session =
        Session::new(json!({"checkingEnvironmentError":"artifact missing; regenerate metadata"}));
    session.open(
        "file:///application.adm2",
        "sheet app { out p := Point2D { value: 1 }; cell x: i32 = true; }",
    );
    let publications = session.publications();
    let diagnostics = &publications["file:///application.adm2"].diagnostics;
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("type mismatch")),
        "{diagnostics:?}"
    );
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
                && (d.message.contains("field") || d.message.contains("record"))),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics.iter().any(
            |d| d.severity == Some(lsp_types::DiagnosticSeverity::WARNING)
                && d.message.contains("Point2D")
        ),
        "{diagnostics:?}"
    );
    session.finish();
}

/// Treats unavailable custom facts as warnings on both session checking paths.
#[test]
fn absent_metadata_is_incomplete_for_registered_and_open_documents() {
    let session = Session::new(json!({"moduleSources":[{
        "path":"app","uri":"file:///app.adm2","text":"sheet app { cell x: Widget; }"
    }]}));
    session.open("file:///loose.adm2", "sheet loose { cell x: Widget; }");
    let publications = session.publications();
    assert_eq!(publications.len(), 2);
    for publication in publications.values() {
        assert!(!publication.diagnostics.is_empty());
        assert!(
            publication
                .diagnostics
                .iter()
                .all(|d| d.severity == Some(lsp_types::DiagnosticSeverity::WARNING)),
            "{publication:?}"
        );
    }
    session.finish();
}

/// Refreshes saved source revisions independently of metadata without changing rejected ownership.
#[test]
fn failed_metadata_does_not_freeze_registered_source_text() {
    let session = Session::new(json!({"checkingEnvironment":artifact(),"moduleSources":[{
        "path":"app","uri":"file:///app.adm2","text":"sheet app { cell x: i32 = true; }"
    }]}));
    session.notify(
        "workspace/didChangeConfiguration",
        json!({"settings":{
            "checkingEnvironmentError":"artifact deleted; regenerate it",
            "moduleSources":[{"path":"app","uri":"file:///app.adm2",
                "text":"sheet app { cell x: i32 = 1; cell y malformed; }"}]
        }}),
    );
    let publications = session.publications();
    let diagnostics = &publications["file:///app.adm2"].diagnostics;
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.message.contains("type mismatch")),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("declaration")),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|d| d.source.as_deref() == Some("adam-lang configuration"))
    );
    session.finish();
}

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
