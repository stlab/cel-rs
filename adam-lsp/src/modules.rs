//! Adapts caller-owned module snapshots and open-document overlays to LSP diagnostics.
//!
//! The transport supplies `moduleSources: [{path, uri, text}]` and a checking
//! environment choice in `workspace/didChangeConfiguration.settings`; initialization
//! alone permits absent choices. Paths select registered modules; URIs identify
//! source owners. This module performs no filesystem IO or discovery.

use std::collections::{BTreeMap, HashMap, HashSet};

use adam_lang::{AdamAstParser, ModuleDiagnostic, ModulePath, ModuleSet, SourceLocation, ast};
use lsp_types::{
    Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, Location, Range, Uri,
};
use serde_json::Value;

use crate::diagnostics::{
    module_findings, module_with_environment, recovered_with_environment, source_range,
    source_with_environment,
};
use crate::environment::{CheckingEnvironmentState, validate_choices};

/// Owns one validated wire record; paths and absolute URIs are unique in its snapshot.
struct ModuleSource {
    path: ModulePath,
    uri: Uri,
    text: String,
}

/// Owns the last valid explicit source snapshot and any visible refresh failure.
///
/// Failed refreshes block checking until a valid snapshot arrives; they never
/// switch a registered module to the source-only path.
#[derive(Default)]
pub(crate) struct ModuleSources {
    sources: Vec<ModuleSource>,
    error: Option<String>,
    /// Supplies the same effective catalog to every registered and open source.
    environment: CheckingEnvironmentState,
}

impl ModuleSources {
    /// Creates a source host from optional initialization options.
    ///
    /// Only initialization permits an absent snapshot; subsequent configuration
    /// refreshes must explicitly supply source and environment choices.
    /// Invalid supplied snapshots retain a visible configuration error.
    /// - Complexity: expected O(n + b) time and space for n records and b
    ///   combined path, URI and source bytes, plus module-path validation and
    ///   environment import/projection costs.
    pub(crate) fn from_initialization(options: &Value) -> Self {
        let mut sources = Self::default();
        sources.configure_snapshot(options, true);
        sources
    }

    /// Validates and replaces a complete wire snapshot, or retains a visible error.
    ///
    /// Requires an explicit `moduleSources` array, including for removal. A
    /// `moduleSourcesError` string reports a caller-side configuration/read failure.
    /// Both source and environment choices are required. Missing/incomplete
    /// refresh data retains ownership and reports an error.
    /// - Complexity: expected O(n + b) time and space for n records and b
    ///   combined path, URI and source bytes, plus module-path validation and
    ///   environment import/replacement costs.
    pub(crate) fn configure(&mut self, options: &Value) {
        self.configure_snapshot(options, false);
    }

    /// Validates both choices before replacing sources and their effective environment.
    ///
    /// Rejected snapshots retain URI ownership and visibly block stale certification.
    /// - Complexity: source parsing and environment import costs.
    fn configure_snapshot(&mut self, options: &Value, initialization: bool) {
        if let Err(error) = validate_choices(options, initialization) {
            self.environment = CheckingEnvironmentState::failed(error);
            return;
        }
        if initialization
            && options.get("moduleSources").is_none()
            && options.get("moduleSourcesError").is_none()
        {
            self.environment = CheckingEnvironmentState::from_options(options);
            return;
        }
        let environment = CheckingEnvironmentState::from_options(options);
        match parse_sources(options) {
            Ok(sources) => {
                if initialization || environment.error.is_none() {
                    self.sources = sources;
                } else {
                    refresh_owned_revisions(&mut self.sources, sources);
                }
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        self.environment = environment;
    }

    /// Rechecks the snapshot with URI overlays and every unregistered open source.
    ///
    /// Checks independent dependency groups separately so earlier-phase failures
    /// cannot suppress unrelated errors. Rejected sources retain syntax diagnostics;
    /// successfully inserted sources in failed groups receive an incomplete-check
    /// status rather than a false clean result.
    /// - Complexity: structural parsing, grouped checker work and label projection,
    ///   plus O(f log(f + 1) * u + fm * u) time for f files, m modules and
    ///   maximum URI bytes u; space for output, parsed sources and dependency groups.
    pub(crate) fn diagnostics(
        &self,
        documents: &HashMap<String, String>,
    ) -> BTreeMap<String, Vec<Diagnostic>> {
        let mut output: BTreeMap<String, Vec<Diagnostic>> = self
            .sources
            .iter()
            .map(|s| (s.uri.as_str().to_owned(), Vec::new()))
            .chain(documents.keys().map(|uri| (uri.clone(), Vec::new())))
            .collect();
        if let Some(error) = &self.error {
            for diagnostics in output.values_mut() {
                diagnostics.push(configuration_diagnostic(error));
            }
            return output;
        }
        for group in module_groups(&self.sources, documents) {
            output.extend(self.group_diagnostics(&group, documents));
        }
        for (uri, text) in documents {
            if !self.sources.iter().any(|source| source.uri.as_str() == uri) {
                output.insert(
                    uri.clone(),
                    source_with_environment(text, &self.environment),
                );
            }
        }
        if let Some(error) = &self.environment.error {
            for diagnostics in output.values_mut() {
                diagnostics.push(configuration_diagnostic(error));
                diagnostics.push(Diagnostic {
                    severity: Some(DiagnosticSeverity::WARNING),
                    source: Some("adam-lang".into()),
                    message: "incomplete checking: application metadata is unavailable; correct the configuration or regenerate the artifact.".into(),
                    ..Default::default()
                });
            }
        }
        output
    }

    /// Checks one dependency group using only successfully inserted source owners.
    ///
    /// - Precondition: `group` contains indices from this host's current sources.
    ///
    /// Syntax errors do not gate analysis of the remaining registered modules.
    /// Any failed group retains concrete errors and marks inserted files incomplete.
    /// - Complexity: source insertion, core analysis and owning-label projection,
    ///   plus O(g log(g + 1) * u) map time for g group files of maximum u URI
    ///   bytes; space for inserted sources, diagnostics and the output map.
    fn group_diagnostics(
        &self,
        group: &[usize],
        documents: &HashMap<String, String>,
    ) -> BTreeMap<String, Vec<Diagnostic>> {
        debug_assert!(group.iter().all(|index| *index < self.sources.len()));
        let mut output = BTreeMap::new();
        let mut modules = ModuleSet::new();
        let mut inserted = Vec::new();
        let mut errors = Vec::new();
        // Register actual URI-selected revisions, retaining each rejected source diagnostic.
        for index in group {
            let source = &self.sources[*index];
            output.insert(source.uri.as_str().to_owned(), Vec::new());
            let text = documents.get(source.uri.as_str()).unwrap_or(&source.text);
            match modules.insert_source(source.path.clone(), source.uri.as_str(), text) {
                Ok(()) => inserted.push(source),
                Err(error) => {
                    let report =
                        recovered_with_environment(source.uri.as_str(), text, &self.environment);
                    if !report.diagnostics.iter().any(|finding| {
                        finding.message == error.message
                            && finding.labels.len() == error.labels.len()
                            && finding.labels.iter().zip(&error.labels).all(|(a, b)| {
                                a.location.as_ref().map(|l| l.span)
                                    == b.location.as_ref().map(|l| l.span)
                            })
                    }) {
                        errors.push(error);
                    }
                    errors.extend(module_findings(report));
                }
            }
        }
        if let Some(first) = inserted.first() {
            errors.extend(module_with_environment(
                &first.path,
                &modules,
                &self.environment,
            ));
        }
        for error in &errors {
            append_module_diagnostic(&mut output, error);
        }
        if errors
            .iter()
            .any(|error| !error.message.starts_with("incomplete checking:"))
        {
            for source in inserted {
                output.entry(source.uri.as_str().to_owned()).or_default().push(Diagnostic {
                    range: Range::default(),
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some("adam-lang".into()),
                    message: "Module checking is incomplete: errors in this dependency group prevent a complete check.".into(),
                    ..Default::default()
                });
            }
        }
        output
    }
}

/// Updates saved text only for unchanged module-path/URI owners during metadata failure.
///
/// New or removed ownership waits for a valid complete environment choice.
/// - Complexity: expected O(n + b) time and O(n) auxiliary space for n source
///   records and b module-path/URI bytes, plus destruction of replaced text.
fn refresh_owned_revisions(current: &mut [ModuleSource], mut incoming: Vec<ModuleSource>) {
    let mut revisions: HashMap<_, _> = incoming
        .iter_mut()
        .map(|source| ((&source.path, source.uri.as_str()), &mut source.text))
        .collect();
    // Transfer current revisions without cloning paths, URIs or source text.
    for source in current {
        if let Some(text) = revisions.remove(&(&source.path, source.uri.as_str())) {
            source.text = std::mem::take(text);
        }
    }
}

/// Partitions explicit sources by undirected import/qualified-use connectivity.
///
/// Reads current URI overlays with the structural parser; it neither resolves
/// names nor substitutes parsed declarations for rejected source registration.
/// - Complexity: structural parsing plus expected O(m + e) time/space for m
///   sources and e discovered references. Every source occurs in exactly one group.
fn module_groups(sources: &[ModuleSource], documents: &HashMap<String, String>) -> Vec<Vec<usize>> {
    let indices: HashMap<_, _> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| (source.path.to_string(), index))
        .collect();
    let mut edges = vec![Vec::new(); sources.len()];
    // Both endpoints share a checker boundary, including callers of rejected definitions.
    for (index, source) in sources.iter().enumerate() {
        let text = documents.get(source.uri.as_str()).unwrap_or(&source.text);
        for dependency in module_dependencies(text) {
            if let Some(target) = indices.get(&dependency) {
                edges[index].push(*target);
                edges[*target].push(index);
            }
        }
    }
    let mut visited = vec![false; sources.len()];
    let mut groups = Vec::new();
    // Iterative DFS finds connected components without recursion on authored dependency depth.
    for root in 0..sources.len() {
        if visited[root] {
            continue;
        }
        visited[root] = true;
        let mut pending = vec![root];
        let mut group = Vec::new();
        while let Some(index) = pending.pop() {
            group.push(index);
            for target in &edges[index] {
                if !visited[*target] {
                    visited[*target] = true;
                    pending.push(*target);
                }
            }
        }
        groups.push(group);
    }
    groups
}

/// Collects module prefixes from structural imports and qualified component uses.
///
/// Recovered structure supplies available edges only. Fatal parse failures have
/// no outgoing declarations; `insert_source` still reports their real syntax
/// error, and valid importers still supply incoming edges.
/// - Complexity: structural parsing plus O(n + p) time/space for declarations n
///   and referenced module-name bytes p.
fn module_dependencies(text: &str) -> HashSet<String> {
    let mut dependencies = HashSet::new();
    if let Ok(module) = AdamAstParser::new().parse_module_str(text) {
        // Inspect every import and authored use, including inactive/default branches.
        for item in &module.items {
            match item {
                ast::ModuleItem::Use(import) => add_dependency(&mut dependencies, &import.path),
                ast::ModuleItem::Sheet(sheet) => {
                    for item in &sheet.items {
                        match item {
                            ast::SheetItem::RelationshipUse(invocation) => {
                                add_dependency(&mut dependencies, &invocation.path)
                            }
                            ast::SheetItem::Conditional(conditional) => {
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
                                        if let ast::BranchItem::RelationshipUse(invocation) = item {
                                            add_dependency(&mut dependencies, &invocation.path);
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ast::ModuleItem::Error(_) => {}
            }
        }
    }
    dependencies
}

/// Retains the module prefix of a qualified structural path, ignoring local names.
///
/// - Complexity: O(p) path bytes.
fn add_dependency(dependencies: &mut HashSet<String>, path: &[(String, ast::ExprSpan)]) {
    if let Some((_, module)) = path.split_last()
        && !module.is_empty()
    {
        let mut name = String::new();
        // Join only module segments; the last path segment names a definition.
        for (index, (segment, _)) in module.iter().enumerate() {
            if index != 0 {
                name.push_str("::");
            }
            name.push_str(segment);
        }
        dependencies.insert(name);
    }
}

/// Parses the explicit wire schema and rejects malformed/ambiguous ownership.
///
/// - Complexity: expected O(n + b) time and space for n records and b
///   combined path, URI and source bytes, plus module-path validation.
/// # Errors
/// Returns a visible configuration/read error rather than an empty success.
fn parse_sources(options: &Value) -> Result<Vec<ModuleSource>, String> {
    if !options.is_object() {
        return Err("module source options must be an object".into());
    }
    if let Some(error) = options.get("moduleSourcesError") {
        return Err(format!("module source refresh failed: {error}"));
    }
    let records = options
        .get("moduleSources")
        .ok_or("module source refresh requires an explicit moduleSources array")?;
    let records = records
        .as_array()
        .ok_or("moduleSources must be an array of {path, uri, text}")?;
    let mut paths = HashSet::new();
    let mut uris = HashSet::new();
    records
        .iter()
        .map(|record| {
            let field = |name| {
                record
                    .get(name)
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("moduleSources record requires string `{name}`"))
            };
            let path: ModulePath = field("path")?
                .parse()
                .map_err(|error| format!("invalid module path: {error}"))?;
            let uri: Uri = field("uri")?
                .parse()
                .map_err(|error| format!("invalid module URI: {error}"))?;
            if uri.scheme().is_none() {
                return Err("module URI must be absolute".into());
            }
            if !paths.insert(path.clone()) || !uris.insert(uri.as_str().to_owned()) {
                return Err("moduleSources paths and URIs must each be unique".into());
            }
            Ok(ModuleSource {
                path,
                uri,
                text: field("text")?.to_owned(),
            })
        })
        .collect()
}

/// Creates an error-severity configuration diagnostic without an invented source span.
///
/// - Complexity: O(n) time and space for n message bytes.
fn configuration_diagnostic(message: &str) -> Diagnostic {
    Diagnostic {
        range: Range::default(),
        severity: Some(DiagnosticSeverity::ERROR),
        source: Some("adam-lang configuration".into()),
        message: message.into(),
        ..Default::default()
    }
}

/// Publishes one error at each owning file with all real labels as related information.
///
/// Source-free labels remain in the message; unlocated errors reach every supplied file.
/// - Complexity: O(fl + t + p) time and O(l + p) space for f files, l labels,
///   scanned owning text t and published output p.
fn append_module_diagnostic(
    output: &mut BTreeMap<String, Vec<Diagnostic>>,
    error: &ModuleDiagnostic,
) {
    let locations: Vec<_> = error
        .labels
        .iter()
        .filter_map(|label| {
            let location = label.location.as_ref()?;
            let uri = location.source.file_name().parse::<Uri>().ok()?;
            Some((
                label,
                Location {
                    uri,
                    range: location_range(location),
                },
            ))
        })
        .collect();
    let mut message = error.message.clone();
    for label in &error.labels {
        if label.location.is_none() {
            message.push_str(&format!("\n{}", label.label));
        }
    }
    for (uri, diagnostics) in output.iter_mut() {
        let primary = locations
            .iter()
            .find(|(_, location)| location.uri.as_str() == uri);
        if primary.is_none() && !locations.is_empty() {
            continue;
        }
        diagnostics.push(Diagnostic {
            range: primary.map(|(_, l)| l.range).unwrap_or_default(),
            severity: Some(if error.message.starts_with("incomplete checking:") {
                DiagnosticSeverity::WARNING
            } else {
                DiagnosticSeverity::ERROR
            }),
            source: Some("adam-lang".into()),
            message: message.clone(),
            related_information: Some(
                locations
                    .iter()
                    .map(|(label, location)| DiagnosticRelatedInformation {
                        location: location.clone(),
                        message: label.label.clone(),
                    })
                    .collect(),
            ),
            ..Default::default()
        });
    }
}

/// Converts character columns against the actual retained text into UTF-16 LSP positions.
///
/// - Complexity: O(n) time for the source prefix ending at the span.
fn location_range(location: &SourceLocation) -> Range {
    source_range(location.source.text(), location.span)
}

/// Verifies snapshot ownership, grouped checking and diagnostic source projection.
#[cfg(test)]
mod tests {
    use super::*;
    use adam_lang::{SourceLabel, SourceMap};
    use cel_parser::SourceSpan;
    use lsp_types::Position;
    use serde_json::json;

    /// Preserves metadata classification and definite errors for registered source overlays.
    #[test]
    fn recovery_metadata_classification_matches_clean_registered_sources() {
        use cel_parser::checking::MetadataAvailability;

        for availability in [
            MetadataAvailability::Unavailable,
            MetadataAvailability::Complete,
        ] {
            let mut registry = ModuleSources::from_initialization(&json!({"moduleSources":[
                {"path":"app","uri":"file:///app.adm2","text":"sheet app {}"}
            ]}));
            registry.environment.availability = availability;
            for (text, recovered) in [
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
                let documents = HashMap::from([("file:///app.adm2".into(), text.into())]);
                let output = registry.diagnostics(&documents);
                let findings = &output["file:///app.adm2"];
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
                    "{text}: {findings:?}"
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

    /// Only initialization permits absent module options, preserving the source-only host.
    #[test]
    fn optional_initialization_and_explicit_initialization_errors_remain_distinct() {
        let documents = HashMap::from([("file:///open.adm2".into(), "sheet good {}".into())]);
        for options in [
            Value::Null,
            json!({}),
            json!({"editor":{}}),
            json!({"moduleSources":[]}),
        ] {
            assert!(ModuleSources::from_initialization(&options).diagnostics(&documents)["file:///open.adm2"].is_empty(), "{options}");
        }
        for options in [
            json!(42),
            json!({"moduleSources":null}),
            json!({"moduleSourcesError":"read denied"}),
        ] {
            assert!(!ModuleSources::from_initialization(&options).diagnostics(&documents)["file:///open.adm2"].is_empty(), "{options}");
        }
    }

    /// Structural references isolate independent modules while retaining aliases and every branch.
    #[test]
    fn groups_include_qualified_branch_dependencies_aliases_cycles_and_uri_overlays() {
        let sources = parse_sources(&json!({"moduleSources":[
            {"path":"pkg::lib","uri":"file:///leaf","text":"sheet pair(a: i32) {}"},
            {"path":"bridge","uri":"file:///bridge","text":"use pkg::lib::pair as leaf; sheet bridge(a: i32) { relationship leaf(a: a); }"},
            {"path":"app","uri":"file:///app","text":"sheet app { cell x: i32; conditional false { true => { relationship bridge::bridge(a: x); } _ => { relationship defaults::zero(a: x); } } }"},
            {"path":"defaults","uri":"file:///defaults","text":"sheet zero(a: i32) {}"},
            {"path":"independent","uri":"file:///independent","text":"sheet bad { cell x: i32 = true; }"},
            {"path":"alpha","uri":"file:///alpha","text":"use beta::b; sheet a() {}"},
            {"path":"beta","uri":"file:///beta","text":"use alpha::a; sheet b() {}"},
            {"path":"malformed","uri":"file:///malformed","text":"use"}
        ]})).unwrap();
        let mut groups = module_groups(&sources, &HashMap::new());
        groups.iter_mut().for_each(|group| group.sort_unstable());
        groups.sort();
        assert_eq!(groups, vec![vec![0, 1, 2, 3], vec![4], vec![5, 6], vec![7]]);
        let documents = HashMap::from([("file:///app".into(), "sheet app {}".into())]);
        let mut groups = module_groups(&sources, &documents);
        groups.iter_mut().for_each(|group| group.sort_unstable());
        groups.sort();
        assert_eq!(
            groups,
            vec![vec![0, 1], vec![2], vec![3], vec![4], vec![5, 6], vec![7]]
        );
        assert!(module_groups(&[], &documents).is_empty());
    }

    /// Independent body errors remain concrete even when other groups fail earlier checker phases.
    #[test]
    fn independent_resolution_and_signature_errors_do_not_clear_body_errors() {
        let mut registry = ModuleSources::default();
        registry.configure(&json!({"checkingEnvironment":null,"moduleSources":[
            {"path":"unresolved","uri":"file:///unresolved","text":"use missing::thing; sheet app {}"},
            {"path":"signature","uri":"file:///signature","text":"sheet bad(a: UnknownType) {}"},
            {"path":"body","uri":"file:///body","text":"sheet bad { cell x: i32 = true; }"},
            {"path":"good","uri":"file:///good","text":"sheet good {}"}
        ]}));
        let output = registry.diagnostics(&HashMap::new());
        for uri in ["file:///unresolved", "file:///body"] {
            assert!(
                output[uri]
                    .iter()
                    .any(|d| !d.message.contains("incomplete")),
                "{output:?}"
            );
        }
        assert!(
            output["file:///signature"]
                .iter()
                .any(|d| d.message.contains("incomplete") && d.message.contains("UnknownType"))
        );
        assert!(output["file:///good"].is_empty(), "{output:?}");
    }

    /// Supplies a real registered definition and importer for snapshot contracts.
    fn snapshot() -> Value {
        json!({"checkingEnvironment":null,"moduleSources":[
            {"path":"lib","uri":"file:///lib.adm2","text":"sheet pair(a: f64) {}"},
            {"path":"app","uri":"file:///app.adm2","text":"use lib::pair; sheet app { cell x: f64; relationship pair(a: x); }"}
        ]})
    }

    /// Malformed wire data stays an observable runtime error, including duplicate owners.
    #[test]
    fn invalid_wire_never_becomes_source_only_success() {
        for mut options in [
            json!(42),
            json!({"moduleSources":null}),
            json!({"moduleSources":[{}]}),
            json!({"moduleSources":[{"path":"bad-path","uri":"file:///x","text":""}]}),
            json!({"moduleSources":[{"path":"ok","uri":"relative.adm2","text":""}]}),
            json!({"moduleSources":[{"path":"ok","uri":"file:///x","text":1}]}),
            json!({"moduleSources":[{"path":"ok","uri":"file:///x","text":""},{"path":"ok","uri":"file:///y","text":""}]}),
            json!({"moduleSources":[{"path":"ok","uri":"file:///x","text":""},{"path":"other","uri":"file:///x","text":""}]}),
            json!({"moduleSourcesError":"read denied"}),
        ] {
            if let Some(fields) = options.as_object_mut() {
                fields.insert("checkingEnvironment".into(), Value::Null);
            }
            let mut registry = ModuleSources::default();
            registry.configure(&options);
            let documents = HashMap::from([("file:///open.adm2".into(), "sheet good {}".into())]);
            let output = registry.diagnostics(&documents);
            assert!(!output["file:///open.adm2"].is_empty(), "{options}");
            assert!(
                output["file:///open.adm2"][0]
                    .source
                    .as_ref()
                    .unwrap()
                    .contains("configuration")
            );
        }
    }

    /// Closing a definition restores its supplied revision; refresh errors block and recover.
    #[test]
    fn source_refresh_and_close_preserve_explicit_ownership() {
        let mut registry = ModuleSources::default();
        registry.configure(&snapshot());
        let definition = "file:///lib.adm2".to_owned();
        let mut documents = HashMap::from([(definition.clone(), "sheet pair(a: i32) {}".into())]);
        let errors = registry.diagnostics(&documents);
        assert!(!errors["file:///app.adm2"].is_empty());
        registry.configure(&snapshot());
        assert!(!registry.diagnostics(&documents)["file:///app.adm2"].is_empty());
        documents.remove(&definition);
        let closed = registry.diagnostics(&documents);
        assert_eq!(
            closed.keys().map(String::as_str).collect::<Vec<_>>(),
            ["file:///app.adm2", "file:///lib.adm2"]
        );
        assert!(closed.values().all(Vec::is_empty));
        registry.configure(&json!({"checkingEnvironment":null,"moduleSourcesError":"deleted"}));
        assert!(
            registry
                .diagnostics(&documents)
                .values()
                .all(|d| d[0].message.contains("deleted"))
        );
        registry.configure(&snapshot());
        let recovered = registry.diagnostics(&documents);
        assert_eq!(
            recovered.keys().map(String::as_str).collect::<Vec<_>>(),
            ["file:///app.adm2", "file:///lib.adm2"]
        );
        assert!(recovered.values().all(Vec::is_empty));
        registry.configure(&json!({"checkingEnvironment":null,"moduleSources":[]}));
        assert!(registry.diagnostics(&documents).is_empty());
    }

    /// Parse failures retain the actual overlay owner rather than substituting empty text.
    #[test]
    fn syntax_errors_and_unregistered_sources_keep_separate_checking_paths() {
        let mut registry = ModuleSources::default();
        registry.configure(&snapshot());
        let documents = HashMap::from([
            ("file:///lib.adm2".into(), "use".into()),
            (
                "file:///standalone.adm2".into(),
                "sheet s { cell x: i32 = true; }".into(),
            ),
        ]);
        let errors = registry.diagnostics(&documents);
        assert!(!errors["file:///lib.adm2"].is_empty());
        assert!(!errors["file:///standalone.adm2"].is_empty());
        assert!(
            errors["file:///lib.adm2"]
                .iter()
                .flat_map(|d| d.related_information.iter().flatten())
                .all(|r| r.location.uri.as_str() == "file:///lib.adm2")
        );
    }

    /// Checks rejected source overlays under their real owner without hiding other documents.
    #[test]
    fn rejected_source_bodies_retain_independent_errors() {
        for availability in [
            cel_parser::checking::MetadataAvailability::Complete,
            cel_parser::checking::MetadataAvailability::Unavailable,
        ] {
            let mut registry = ModuleSources::default();
            registry.configure(&snapshot());
            registry.environment.availability = availability;
            let text = "use absent::thing; sheet app { cell x: i32 = true; cell y malformed; cell z malformed; }";
            let documents = HashMap::from([
                ("file:///app.adm2".into(), text.into()),
                (
                    "file:///independent.adm2".into(),
                    "sheet independent { cell x: i32 = false; }".into(),
                ),
            ]);
            let output = registry.diagnostics(&documents);
            let findings = &output["file:///app.adm2"];
            assert_eq!(
                findings
                    .iter()
                    .filter(|d| d.message.contains("expected `:`"))
                    .count(),
                2,
                "{findings:?}"
            );
            let mismatch = findings
                .iter()
                .find(|d| d.message.contains("type mismatch"))
                .expect("rejected source body mismatch");
            let start = text.find("true").unwrap() as u32;
            assert_eq!(
                mismatch.range,
                Range::new(Position::new(0, start), Position::new(0, start + 4))
            );
            assert!(
                findings.iter().any(|d| d.message.contains("incomplete")
                    && d.severity == Some(DiagnosticSeverity::WARNING)),
                "{findings:?}"
            );
            assert!(
                findings
                    .iter()
                    .flat_map(|d| d.related_information.iter().flatten())
                    .all(|r| r.location.uri.as_str() == "file:///app.adm2")
            );
            assert!(
                output["file:///independent.adm2"]
                    .iter()
                    .any(|d| d.message.contains("type mismatch"))
            );
        }
    }

    /// Source-free native context is not discarded or assigned a fabricated location.
    #[test]
    fn native_labels_remain_visible_without_locations() {
        let mut output = BTreeMap::from([("file:///app.adm2".into(), Vec::new())]);
        append_module_diagnostic(
            &mut output,
            &ModuleDiagnostic {
                message: "invalid native use".into(),
                labels: vec![SourceLabel {
                    location: None,
                    label: "host definition".into(),
                }],
                cause: None,
            },
        );
        assert!(
            output["file:///app.adm2"][0]
                .message
                .contains("host definition")
        );
        assert!(
            output["file:///app.adm2"][0]
                .related_information
                .as_ref()
                .unwrap()
                .is_empty()
        );
    }

    /// Cross-file range conversion uses the owning text, including non-BMP characters.
    #[test]
    fn ranges_count_utf16_in_the_owning_source() {
        let mut sources = SourceMap::new();
        let location = SourceLocation {
            source: sources.insert("file:///unicode.adm2", "old\n😀 é value"),
            span: SourceSpan::new(2, 4, 2, 9),
        };
        assert_eq!(
            location_range(&location),
            Range::new(Position::new(1, 5), Position::new(1, 10))
        );
    }
}
