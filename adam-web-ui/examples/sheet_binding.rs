//! Runs the standalone named-root binding demo described in `docs/dioxus-integration.md`.
//!
//! Run `cargo run -p adam-web-ui --example sheet-binding --features desktop`.
//! Edit Area to 24: Width becomes 8 with Height fixed at 3. Capture, then replay
//! into a fresh owner. See the integration guide for failure and recovery policy.

#![cfg_attr(
    any(
        all(not(target_arch = "wasm32"), not(feature = "desktop")),
        all(target_arch = "wasm32", not(feature = "web"))
    ),
    allow(dead_code)
)]

use adam_lang::{ModuleCompiler, ModulePath, ModuleSet, TypeRegistry};
#[cfg(not(target_arch = "wasm32"))]
use adam_web_ui::binding::SheetOwner;
use adam_web_ui::{
    BuildError, Renderer, ScalarCodec,
    binding::{
        CellEdit, CheckBox, EditNumber, EditSlider, EditText, HostOutcome, ModelChange,
        ModelFactory, PlaybackError, Recording, SheetEvent, SheetHandle, SheetOptions,
        UpdateOrigin, use_sheet,
    },
    components::Theme,
    initialize_sheet,
};
use cel_parser::{OpLookup, OperationSignature, ResolvedLeafType};
use cel_runtime::ValueType;
use dioxus::prelude::*;
use serde::Serialize;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::{io::Write, rc::Rc};

/// Identifies the selected graph, initial state, and exact codec contract.
const SCHEMA: &str = "sheet-binding/demo/v1";
/// Contains both roots, including the deliberately unselected root.
const SOURCE: &str = include_str!("sheet_binding.adm2");
/// Names the recovery document relative to the process launch directory.
#[cfg(not(target_arch = "wasm32"))]
const RECOVERY_FILE: &str = "sheet-binding-recovery.json";
/// Names the browser's persisted recovery document.
#[cfg(target_arch = "wasm32")]
const RECOVERY_KEY: &str = "stlab.sheet-binding.recovery.v1";

/// Stores an application scalar with exact unsigned integer encoding.
#[derive(Clone, Debug, PartialEq)]
struct Badge(u32);

impl Default for Badge {
    /// Returns the fixture's initial application value.
    fn default() -> Self {
        Self(7)
    }
}

/// Encodes the application scalar exactly in decimal notation.
///
/// - Complexity: O(decimal digits) time and space.
fn encode_badge(value: &Badge) -> String {
    value.0.to_string()
}

/// Decodes the complete application scalar, rejecting malformed or overflowing text.
///
/// # Errors
/// Returns a lexical diagnostic when text is not an exact `u32`.
/// - Complexity: O(text bytes).
fn decode_badge(text: &str) -> Result<Badge, adam_web_ui::input::InputError> {
    text.parse()
        .map(Badge)
        .map_err(|error: std::num::ParseIntError| {
            adam_web_ui::input::InputError::Lexical(error.to_string())
        })
}

/// Compiles the application modules and returns the selected-root factory.
///
/// # Errors
/// Returns registration or compilation diagnostics. The returned factory reports
/// root-selection and initialization failures.
/// - Complexity: Module compilation cost plus retained compiled source size.
fn demo_factory() -> anyhow::Result<ModelFactory> {
    let mut types = TypeRegistry::new();
    types.register::<Badge>("Badge");
    let mut lookup = OpLookup::new();
    lookup.register_operation(OperationSignature {
        name: "badge_number",
        operands: vec![ResolvedLeafType::new("Badge", ValueType::leaf::<Badge>()).into()],
        result: ResolvedLeafType::new("u32", ValueType::leaf::<u32>()).into(),
        emit: Box::new(|segment, _| segment.op1(|badge: Badge| badge.0)),
    })?;
    let module: ModulePath = "consumer".parse().map_err(|error| {
        anyhow::anyhow!(
            "{}",
            adam_web_ui::format_module_diagnostic(&error, &Renderer::plain())
        )
    })?;
    let mut modules = ModuleSet::new();
    modules
        .insert_source(module.clone(), "sheet_binding.adm2", SOURCE)
        .map_err(|error| {
            anyhow::anyhow!(
                "{}",
                adam_web_ui::format_module_diagnostic(&error, &Renderer::plain())
            )
        })?;
    let compiled = ModuleCompiler::new(types, lookup)
        .compile(modules)
        .map_err(|errors| {
            let mut message = String::new();
            // Preserve every independently owned compilation diagnostic.
            for error in &errors {
                message.push_str(&adam_web_ui::format_module_diagnostic(
                    error,
                    &Renderer::plain(),
                ));
                message.push('\n');
            }
            anyhow::anyhow!(message)
        })?;
    Ok(Rc::new(move || {
        let parsed = compiled
            .instantiate_root(&module, "demo")
            .map_err(BuildError::Module)?;
        let mut built = initialize_sheet(parsed)?;
        built.labels.add_cell_with_codec(
            built.keys["badge"],
            "badge",
            ScalarCodec {
                encode: encode_badge,
                decode: decode_badge,
            },
        );
        Ok(built)
    }))
}

/// Chooses an application action without performing recovery or terminating.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Policy {
    /// Reports acceptance, configuration/input errors, and accepted recording failures.
    Report,
    /// Persists accepted recovery inputs and terminates without reconstruction.
    Terminate,
}

/// Selects termination for fatal outcomes and reporting for every other outcome.
fn policy(outcome: &HostOutcome) -> Policy {
    match outcome {
        HostOutcome::Fatal(_) => Policy::Terminate,
        HostOutcome::Accepted | HostOutcome::RecordingFailed(_) | HostOutcome::Rejected(_) => {
            Policy::Report
        }
    }
}

/// Owns this example document's schema and committed ordered aspirations.
#[derive(Serialize)]
struct RecoveryState {
    /// Identifies the selected schema and scalar codec contract.
    schema_key: String,
    /// Retains actual committed groups independently of the mutable model.
    transactions: Vec<Vec<CellEdit>>,
}

/// Creates the empty journal used before the first transaction.
fn new_journal() -> Signal<RecoveryState> {
    Signal::new(RecoveryState {
        schema_key: SCHEMA.into(),
        transactions: Vec::new(),
    })
}

/// Borrows accepted source/configuration and ordered aspirations for durable recovery.
///
/// Contains no executable closures, runtime cell IDs, or effective-value recording.
#[derive(Serialize)]
struct RecoveryDocument<'a> {
    source: &'a str,
    file_name: &'a str,
    module: &'a str,
    root: &'a str,
    schema_key: &'a str,
    transactions: &'a [Vec<CellEdit>],
}

/// Serializes accepted aspirations without copying the journal.
///
/// # Errors
/// Returns serialization or destination-write errors.
/// - Complexity: O(source and accepted input bytes).
fn write_recovery(writer: impl Write, accepted: &RecoveryState) -> serde_json::Result<()> {
    serde_json::to_writer_pretty(
        writer,
        &RecoveryDocument {
            source: SOURCE,
            file_name: "sheet_binding.adm2",
            module: "consumer",
            root: "demo",
            schema_key: &accepted.schema_key,
            transactions: &accepted.transactions,
        },
    )
}

/// Writes recovery JSON to the launch directory, reporting creation/write/flush failures.
///
/// # Errors
/// Returns persistence errors without substituting an empty document.
/// - Complexity: O(source and accepted input bytes).
#[cfg(not(target_arch = "wasm32"))]
fn save_recovery(accepted: &RecoveryState) -> anyhow::Result<()> {
    let mut file = std::fs::File::create(Path::new(RECOVERY_FILE))?;
    write_recovery(&mut file, accepted)?;
    file.sync_all()?;
    Ok(())
}

/// Writes accepted recovery inputs to browser local storage.
///
/// # Errors
/// Returns serialization or browser storage errors.
/// - Complexity: O(source and accepted input bytes).
#[cfg(target_arch = "wasm32")]
fn save_recovery(accepted: &RecoveryState) -> anyhow::Result<()> {
    let mut bytes = Vec::new();
    write_recovery(&mut bytes, accepted)?;
    let json = String::from_utf8(bytes)?;
    let window = web_sys::window().ok_or_else(|| anyhow::anyhow!("browser window unavailable"))?;
    let storage = window
        .local_storage()
        .map_err(|error| anyhow::anyhow!("localStorage unavailable: {error:?}"))?
        .ok_or_else(|| anyhow::anyhow!("localStorage unavailable"))?;
    storage
        .set_item(RECOVERY_KEY, &json)
        .map_err(|error| anyhow::anyhow!("localStorage write failed: {error:?}"))?;
    Ok(())
}

/// Reports persistence status and exits nonzero; never reconstructs a retired model.
///
/// - Complexity: O(persistence diagnostic bytes).
#[cfg(not(target_arch = "wasm32"))]
fn terminate(persistence: anyhow::Result<()>) -> ! {
    match persistence {
        Ok(()) => eprintln!("Accepted recovery saved to {RECOVERY_FILE}"),
        Err(error) => eprintln!("Recovery persistence failed for {RECOVERY_FILE}: {error:#}"),
    }
    std::process::exit(1)
}

/// Reports the fatal diagnostic and browser recovery outcome.
///
/// - Complexity: O(diagnostic bytes) time and space.
#[cfg(any(target_arch = "wasm32", test))]
fn browser_fatal_status(diagnostic: &str, persistence: anyhow::Result<()>) -> String {
    match persistence {
        Ok(()) => format!("{diagnostic}\nAccepted recovery saved to localStorage."),
        Err(error) => format!("{diagnostic}\nRecovery persistence failed: {error:#}"),
    }
}

/// Stops the host after reporting the fatal diagnostic and persistence outcome.
///
/// - Complexity: O(diagnostic bytes) time and space.
fn finish_fatal(diagnostic: &str, persistence: anyhow::Result<()>, fatal: Signal<Option<String>>) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (diagnostic, fatal);
        terminate(persistence);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut fatal = fatal;
        fatal.set(Some(browser_fatal_status(diagnostic, persistence)));
    }
}

/// Reports a structured build failure and saves accepted inputs on fatal propagation.
///
/// - Complexity: Diagnostic rendering and recovery persistence cost.
fn report_build(
    error: BuildError,
    _sheet: SheetHandle,
    mut status: Signal<String>,
    fatal: Signal<Option<String>>,
) {
    let is_fatal = matches!(error, BuildError::Runtime(_));
    let message = error.render(&Renderer::plain());
    eprintln!("{message}");
    status.set(message.clone());
    if is_fatal {
        finish_fatal(
            &message,
            save_recovery(&consume_context::<Signal<RecoveryState>>().peek()),
            fatal,
        );
    }
}

/// Handles host outcomes after the owner borrow has been released.
///
/// Committed groups enter the host journal, including recorder failures. Rejections
/// report diagnostics without reconstruction; fatal outcomes persist and terminate.
/// - Complexity: Diagnostic rendering, transferred groups, and optional persistence cost.
fn handle_event(event: SheetEvent, mut status: Signal<String>, fatal: Signal<Option<String>>) {
    if let Some(ModelChange::Committed { transactions, .. }) = event.change {
        consume_context::<Signal<RecoveryState>>()
            .write()
            .transactions
            .extend(transactions);
    }
    let action = policy(&event.outcome);
    let message = match event.outcome {
        HostOutcome::Accepted => "Accepted".into(),
        HostOutcome::RecordingFailed(error) => format!("Accepted; recording stopped: {error:?}"),
        HostOutcome::Rejected(error) => {
            BuildError::Publication(Box::new(error)).render(&Renderer::plain())
        }
        HostOutcome::Fatal(error) => {
            BuildError::Runtime(Box::new(error)).render(&Renderer::plain())
        }
    };
    eprintln!("{message}");
    status.set(message.clone());
    match action {
        Policy::Report => {}
        Policy::Terminate => finish_fatal(
            &message,
            save_recovery(&consume_context::<Signal<RecoveryState>>().peek()),
            fatal,
        ),
    }
}

/// Reports playback errors and treats fresh-candidate propagation failure as fatal.
///
/// - Complexity: Diagnostic rendering and optional recovery persistence cost.
fn report_playback(
    error: PlaybackError,
    sheet: SheetHandle,
    mut status: Signal<String>,
    fatal: Signal<Option<String>>,
) {
    match error {
        PlaybackError::Fatal(error) => {
            report_build(BuildError::Runtime(Box::new(error)), sheet, status, fatal)
        }
        PlaybackError::Build(error) => report_build(error, sheet, status, fatal),
        PlaybackError::Rejected(error) => report_build(
            BuildError::Publication(Box::new(error)),
            sheet,
            status,
            fatal,
        ),
        error => {
            let message = format!("Playback rejected: {error:?}");
            eprintln!("{message}");
            status.set(message);
        }
    }
}

/// Starts accepted-user-action capture and reports capability/availability errors.
///
/// - Complexity: Effective-source capture cost.
fn start_recording(sheet: SheetHandle, mut status: Signal<String>) {
    match sheet.start_recording(SCHEMA.into(), &[]) {
        Ok(()) => status.set("Recording accepted user actions".into()),
        Err(error) => status.set(format!("Cannot record: {error:?}")),
    }
}

/// Retains one shared effective-source recording without copying accepted history.
///
/// - Complexity: Effective-source capture and encoding cost.
fn capture_recording(
    sheet: SheetHandle,
    mut captured: Signal<Option<Rc<Recording>>>,
    mut status: Signal<String>,
) {
    match sheet.capture(SCHEMA, &[]) {
        Ok(recording) => {
            captured.set(Some(Rc::new(recording)));
            status.set("Captured effective sources".into());
        }
        Err(error) => status.set(format!("Capture failed: {error:?}")),
    }
}

/// Replays the captured sources into a fresh owner, or does nothing without a capture.
///
/// - Complexity: Fresh factory, transaction, and publication cost.
fn play_recording(
    sheet: SheetHandle,
    factory: ModelFactory,
    captured: Signal<Option<Rc<Recording>>>,
    mut journal: Signal<RecoveryState>,
    mut status: Signal<String>,
    fatal: Signal<Option<String>>,
) {
    let recording = captured.read().as_ref().cloned();
    if let Some(recording) = recording {
        match sheet.playback(
            factory,
            SCHEMA.into(),
            &recording,
            SheetOptions { history: true },
        ) {
            Ok(()) => {
                let mut journal = journal.write();
                journal.transactions.clear();
                if !recording.values.is_empty() {
                    journal.transactions.push(recording.values.clone());
                }
                status.set("Fresh playback; zero user recordings".into());
            }
            Err(error) => report_playback(error, sheet, status, fatal),
        }
    }
}

/// Navigates to the preceding checkpoint and reports navigation errors.
///
/// - Complexity: Checkpoint restore and publication cost.
fn undo(sheet: SheetHandle, mut status: Signal<String>) {
    if let Err(error) = sheet.undo() {
        status.set(error.to_string());
    }
}

/// Renders explicit controls over the one selected, event-loop-confined owner.
///
/// - Complexity: Named-cell publication plus child rendering cost per revision.
#[component]
fn App() -> Element {
    let journal = use_context_provider(new_journal);
    let factory = use_hook(|| demo_factory().map_err(Rc::new));
    let factory = match factory {
        Ok(factory) => factory,
        Err(error) => {
            eprintln!("{error:#}");
            return rsx! { pre { role: "alert", "{error:#}" } };
        }
    };
    let status = use_signal(|| "Ready".to_owned());
    let fatal = use_signal(|| None::<String>);
    let captured = use_signal::<Option<Rc<Recording>>>(|| None);
    let sheet = match use_sheet(
        factory.clone(),
        SheetOptions { history: true },
        EventHandler::new(move |event| handle_event(event, status, fatal)),
    ) {
        Ok(sheet) => sheet,
        Err(error) => {
            let message = error.render(&Renderer::plain());
            eprintln!("{message}");
            if matches!(error.as_ref(), BuildError::Runtime(_)) && fatal.peek().is_none() {
                finish_fatal(
                    &message,
                    save_recovery(&RecoveryState {
                        schema_key: SCHEMA.into(),
                        transactions: vec![],
                    }),
                    fatal,
                );
            }
            if let Some(message) = fatal.read().as_ref() {
                return rsx! { pre { role: "alert", "{message}" } };
            }
            return rsx! { pre { role: "alert", "{message}" } };
        }
    };
    if let Some(message) = fatal.read().as_ref() {
        return rsx! { pre { role: "alert", "{message}" } };
    }
    let history = journal.read().transactions.len();
    rsx! {
        Theme {
            main { style: "max-width:48rem;padding:2rem;margin:auto;display:grid;gap:1rem",
                h1 { "Sheet binding consumer" }
                p { "Height is a fixed source. Edit Area to 24: Width becomes 8." }
                div { id: "width", EditNumber { bind: sheet.cell("width"), label: "Width" } }
                div { id: "height", EditNumber { bind: sheet.cell("height"), label: "Height" } }
                div { id: "area", EditNumber { bind: sheet.cell("area"), label: "Area", locale: "de-DE".to_owned() } }
                div { id: "rectangle", CheckBox { bind: sheet.cell("rectangle"), label: "Rectangle (off: sum)" } }
                div { id: "limited", EditSlider { bind: sheet.cell("limited"), label: "Limited aspiration (try 20)" } }
                div { id: "ceiling", EditNumber { bind: sheet.cell("ceiling"), label: "Ceiling (try 30)" } }
                div { id: "badge", EditText { bind: sheet.cell("badge"), label: "Application badge (u32)" } }
                div { style: "display:flex;gap:1rem",
                    button { id: "record", onclick: move |_| start_recording(sheet, status), "Start recording" }
                    button { id: "capture", onclick: move |_| capture_recording(sheet, captured, status), "Capture" }
                    button { id: "playback", disabled: captured.read().is_none(),
                        onclick: move |_| play_recording(sheet, factory.clone(), captured, journal, status, fatal), "Fresh playback" }
                    button { id: "undo", onclick: move |_| undo(sheet, status), "Undo" }
                }
                p { id: "history", "Accepted input groups: {history:?}" }
                p { id: "recording-count", "Last user recording: {sheet.last_recording().is_some()}" }
                pre { id: "status", role: "status", style: "white-space:pre-wrap", "{status}" }
                details {
                    summary { "Deliberate fatal runtime test" }
                    p { "Division by zero saves accepted recovery JSON and stops the application." }
                    button { id: "fatal", onclick: move |_| sheet.apply(
                        &[CellEdit { key: "divisor".into(), canonical: "0".into() }], UpdateOrigin::User),
                        "Inject runtime failure"
                    }
                }
            }
        }
    }
}

/// Runs the fatal boundary in a subprocess without launching a desktop renderer.
///
/// # Errors
/// Returns construction errors; the deliberate fatal path exits with status 1.
/// - Complexity: Compilation, three transactions, and persistence cost.
#[cfg(not(target_arch = "wasm32"))]
fn fatal_check(factory: ModelFactory) -> anyhow::Result<()> {
    let mut owner = factory()
        .and_then(|built| SheetOwner::new(built, SheetOptions::default()))
        .map_err(|error| anyhow::anyhow!("{}", error.render(&Renderer::plain())))?;
    let mut journal = RecoveryState {
        schema_key: SCHEMA.into(),
        transactions: Vec::new(),
    };
    for (key, canonical) in [("area", "24"), ("limited", "20"), ("divisor", "0")] {
        let edits = vec![CellEdit {
            key: key.into(),
            canonical: canonical.into(),
        }];
        let outcome = owner.apply(&edits, UpdateOrigin::User);
        if matches!(
            outcome,
            HostOutcome::Accepted | HostOutcome::RecordingFailed(_)
        ) {
            journal.transactions.push(edits);
        }
        if policy(&outcome) == Policy::Terminate {
            if let HostOutcome::Fatal(error) = outcome {
                eprintln!(
                    "{}",
                    BuildError::Runtime(Box::new(error)).render(&Renderer::plain())
                );
            }
            terminate(save_recovery(&journal));
        }
        anyhow::ensure!(
            matches!(outcome, HostOutcome::Accepted),
            "fatal check prerequisite rejected: {outcome:?}"
        );
    }
    anyhow::bail!("fault injection did not produce fatal propagation")
}

/// Launches the standalone desktop consumer or the explicit fatal subprocess check.
///
/// # Errors
/// Returns setup errors in fatal-check mode; the desktop root reports its own setup errors.
/// - Complexity: Compilation plus application lifetime.
#[cfg(all(not(target_arch = "wasm32"), feature = "desktop"))]
fn main() -> anyhow::Result<()> {
    if std::env::args().any(|arg| arg == "--fatal-check") {
        return fatal_check(demo_factory()?);
    }
    dioxus::LaunchBuilder::desktop()
        .with_cfg(
            dioxus::desktop::Config::new().with_window(
                dioxus::desktop::WindowBuilder::new()
                    .with_title("Sheet binding consumer")
                    .with_inner_size(dioxus::desktop::LogicalSize::new(900.0, 1000.0)),
            ),
        )
        .launch(App);
    Ok(())
}

/// Launches the browser consumer.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn main() {
    dioxus::LaunchBuilder::web().launch(App);
}

/// Reports that the example needs a renderer.
///
/// # Errors
/// Returns an error when the target's renderer feature is not enabled.
#[cfg(any(
    all(not(target_arch = "wasm32"), not(feature = "desktop")),
    all(target_arch = "wasm32", not(feature = "web"))
))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("enable the desktop feature for native targets or web and dioxus/web for wasm")
}

#[cfg(test)]
mod tests {
    use super::*;
    use adam_web_ui::binding::HostRejection;
    use adam_web_ui::binding::{CellEdit, HostOutcome, SheetOwner, UpdateOrigin};

    /// Reports whether browser recovery succeeded without hiding the fatal diagnostic.
    #[test]
    fn browser_fatal_status_includes_diagnostic_and_storage_outcome() {
        let saved = browser_fatal_status("division by zero", Ok(()));
        assert!(saved.contains("division by zero"));
        assert!(saved.contains("localStorage"));
        let failed =
            browser_fatal_status("division by zero", Err(anyhow::anyhow!("quota exceeded")));
        assert!(failed.contains("division by zero"));
        assert!(failed.contains("quota exceeded"));
    }

    /// Exposes scope-owned handles while their virtual DOM remains alive.
    #[derive(Clone, Copy)]
    struct Host {
        sheet: SheetHandle,
        status: Signal<String>,
        captured: Signal<Option<Rc<Recording>>>,
        fatal: Signal<Option<String>>,
        journal: Signal<RecoveryState>,
    }

    /// Mounts the example's real host policy without starting a renderer.
    ///
    /// - Complexity: Fixture compilation and initialization cost.
    fn host() -> Element {
        let journal = use_context_provider(new_journal);
        let slot: Rc<std::cell::RefCell<Option<Host>>> = consume_context();
        let status = use_signal(String::new);
        let captured = use_signal(|| None);
        let fatal = use_signal(|| None);
        let sheet = use_sheet(
            demo_factory().unwrap(),
            SheetOptions { history: true },
            EventHandler::new(move |event| handle_event(event, status, fatal)),
        )
        .unwrap();
        *slot.borrow_mut() = Some(Host {
            sheet,
            status,
            captured,
            fatal,
            journal,
        });
        rsx! {}
    }

    /// Exercises the application callback, action controls, and explicit undo boundary.
    #[test]
    fn demo_host_actions_and_error_reporting() {
        let slot = Rc::new(std::cell::RefCell::new(None::<Host>));
        let mut dom = VirtualDom::new(host);
        dom.provide_root_context(slot.clone());
        dom.rebuild_in_place();
        let Host {
            sheet,
            mut status,
            mut captured,
            fatal,
            journal,
        } = slot.borrow().unwrap();
        start_recording(sheet, status);
        assert!(status.peek().contains("Recording"));
        sheet.apply(&[edit("area", "24")], UpdateOrigin::User);
        assert_eq!(sheet.cell("width").view().unwrap().text, "8");
        capture_recording(sheet, captured, status);
        assert!(captured.peek().is_some());
        assert!(sheet.last_recording().is_some());
        play_recording(
            sheet,
            demo_factory().unwrap(),
            captured,
            journal,
            status,
            fatal,
        );
        assert_eq!(sheet.cell("width").view().unwrap().text, "8");
        assert!(sheet.last_recording().is_none());
        assert_eq!(
            journal.peek().transactions,
            vec![captured.peek().as_ref().unwrap().values.clone()]
        );
        assert!(status.peek().contains("zero"));
        sheet.apply(&[edit("area", "200")], UpdateOrigin::User);
        assert_eq!(sheet.cell("area").view().unwrap().text, "200");
        assert!(!sheet.cell("area").view().unwrap().flags.requirements_valid);
        assert!(sheet.inspect(|_, _| ()).is_ok());
        assert_eq!(sheet.cell("area").view().unwrap().text, "200");
        sheet.apply(&[edit("area", "invalid")], UpdateOrigin::User);
        assert!(sheet.inspect(|_, _| ()).is_ok());
        let rejected = status.peek().clone();
        start_recording(sheet, status);
        assert!(status.peek().contains("Recording"));
        capture_recording(sheet, captured, status);
        assert!(status.peek().contains("Captured"));
        undo(sheet, status);
        assert!(sheet.inspect(|_, _| ()).is_ok());
        assert_eq!(journal.peek().transactions.len(), 2);
        assert!(!rejected.is_empty());
        captured.set(None);
        status.set("unchanged".into());
        play_recording(
            sheet,
            demo_factory().unwrap(),
            captured,
            journal,
            status,
            fatal,
        );
        assert_eq!(&*status.peek(), "unchanged");
        captured.set(Some(Rc::new(Recording {
            schema_key: "wrong".into(),
            values: vec![],
        })));
        play_recording(
            sheet,
            demo_factory().unwrap(),
            captured,
            journal,
            status,
            fatal,
        );
        assert!(status.peek().contains("SchemaMismatch"));
        let mut rejected_owner =
            SheetOwner::new(demo_factory().unwrap()().unwrap(), SheetOptions::default()).unwrap();
        let HostOutcome::Rejected(rejection) =
            rejected_owner.apply(&[edit("area", "invalid")], UpdateOrigin::User)
        else {
            panic!("fixture must reject the malformed area input");
        };
        report_playback(PlaybackError::Rejected(rejection), sheet, status, fatal);
        assert!(!status.peek().is_empty());
        report_build(
            BuildError::Publication(Box::new(HostRejection::Binding(
                adam_web_ui::binding::BindingError::UnknownKey("missing".into()),
            ))),
            sheet,
            status,
            fatal,
        );
        assert!(status.peek().contains("missing"));
        handle_event(
            SheetEvent {
                sheet,
                change: None,
                outcome: HostOutcome::RecordingFailed(
                    adam_web_ui::binding::CaptureError::UnnamedSource,
                ),
            },
            status,
            fatal,
        );
        assert!(status.peek().contains("Accepted; recording stopped"));
        assert!(sheet.inspect(|_, _| ()).is_ok());
        let html = dioxus_ssr::render_element(rsx! { App {} });
        assert!(html.contains("Sheet binding consumer"));
        assert!(html.contains("Inject runtime failure"));
    }

    /// Replays effective sources of the selected root without recording feedback.
    #[test]
    fn demo_recording_replays_selected_root() {
        let factory = demo_factory().unwrap();
        let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
        assert_eq!(text(&owner, "width"), "4");
        assert_eq!(text(&owner, "height"), "3");
        assert_eq!(text(&owner, "area"), "12");
        owner.start_recording(SCHEMA.into(), &[]).unwrap();
        assert!(matches!(
            owner.apply(&[edit("area", "24")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "width"), "8");
        assert!(matches!(
            owner.apply(&[edit("limited", "20")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "limited"), "10");
        assert_eq!(
            owner
                .inspect(|parsed, _| *parsed
                    .source::<i32>(parsed.cell_names["limited"].0)
                    .unwrap())
                .unwrap(),
            20
        );
        let recording = owner.capture(SCHEMA, &[]).unwrap();
        assert!(
            recording
                .values
                .iter()
                .any(|e| e.key == "limited" && e.canonical == "10")
        );
        let replayed =
            SheetOwner::playback(factory, SCHEMA.into(), &recording, SheetOptions::default())
                .unwrap();
        assert_eq!(text(&replayed, "width"), "8");
        assert_eq!(text(&replayed, "area"), "24");
        assert_eq!(text(&replayed, "limited"), "10");
        assert!(replayed.recordings().is_empty());
    }

    /// Retains aspirations across filtering and rejects a named requirement before publication.
    #[test]
    fn demo_filter_requirement_and_conditional_contract() {
        let mut owner = SheetOwner::new(
            demo_factory().unwrap()().unwrap(),
            SheetOptions { history: true },
        )
        .unwrap();
        assert!(matches!(
            owner.apply(&[edit("limited", "20")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "limited"), "10");
        assert!(matches!(
            owner.apply(&[edit("ceiling", "30")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "limited"), "20");
        assert!(matches!(
            owner.apply(&[edit("area", "200")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "area"), "200");
        assert!(owner.inspect(|_, _| ()).is_ok());
        assert!(owner.undo().unwrap());
        assert_eq!(text(&owner, "limited"), "20");
        assert!(matches!(
            owner.apply(&[edit("width", "0")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert!(
            !owner
                .views()
                .iter()
                .find(|view| view.key == "width")
                .unwrap()
                .flags
                .requirements_valid
        );
        assert!(owner.undo().unwrap());
        assert!(matches!(
            owner.apply(
                &[edit("rectangle", "false"), edit("area", "24")],
                UpdateOrigin::User
            ),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "width"), "21");
    }

    /// Keeps exact application scalar codecs separate from the language registry.
    #[test]
    fn demo_application_scalar_round_trips() {
        let mut owner =
            SheetOwner::new(demo_factory().unwrap()().unwrap(), SheetOptions::default()).unwrap();
        assert_eq!(text(&owner, "badge"), "7");
        assert!(matches!(
            owner.apply(&[edit("badge", "42")], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "badge_number"), "42");
        assert_eq!(decode_badge(&encode_badge(&Badge(42))).unwrap(), Badge(42));
        assert!(decode_badge("no").is_err());
        assert!(decode_badge("4294967296").is_err());
    }

    /// Terminates only on fatal propagation and serializes host-owned aspirations.
    #[test]
    fn demo_failure_policy_and_recovery_document() {
        use adam_web_ui::binding::{BindingError, HostRejection};
        assert_eq!(policy(&HostOutcome::Accepted), Policy::Report);
        assert_eq!(
            policy(&HostOutcome::Rejected(HostRejection::Binding(
                BindingError::UnknownKey("missing".into())
            ))),
            Policy::Report
        );
        assert_eq!(
            policy(&HostOutcome::Rejected(HostRejection::Input(
                adam_web_ui::input::InputError::Lexical("draft".into())
            ))),
            Policy::Report
        );
        assert_eq!(
            policy(&HostOutcome::RecordingFailed(
                adam_web_ui::binding::CaptureError::UnnamedSource
            )),
            Policy::Report
        );
        let mut owner =
            SheetOwner::new(demo_factory().unwrap()().unwrap(), SheetOptions::default()).unwrap();
        let rejected = owner.apply(&[edit("area", "200")], UpdateOrigin::User);
        assert_eq!(policy(&rejected), Policy::Report);
        owner.apply(&[edit("limited", "20")], UpdateOrigin::User);
        let fatal = owner.apply(&[edit("divisor", "0")], UpdateOrigin::User);
        assert_eq!(policy(&fatal), Policy::Terminate);
        let HostOutcome::Fatal(error) = fatal else {
            panic!("zero divisor must fail propagation");
        };
        assert_eq!(
            policy(&HostOutcome::Rejected(HostRejection::Mutation(error))),
            Policy::Report
        );
        assert_eq!(text(&owner, "limited"), "10");
        let mut bytes = Vec::new();
        let journal = RecoveryState {
            schema_key: SCHEMA.into(),
            transactions: vec![vec![edit("limited", "20")]],
        };
        write_recovery(&mut bytes, &journal).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["transactions"][0][0]["canonical"], "20");
        assert_eq!(json["root"], "demo");
        assert_eq!(json["module"], "consumer");
        assert_eq!(json["schema_key"], "sheet-binding/demo/v1");
        assert_eq!(json["file_name"], "sheet_binding.adm2");
        assert_eq!(json["source"], SOURCE);
        assert_eq!(json["transactions"].as_array().unwrap().len(), 1);
        assert!(json.get("values").is_none());
        assert!(
            write_recovery(&mut &mut [][..], &journal)
                .unwrap_err()
                .is_io()
        );
    }

    /// Creates one canonical user aspiration.
    ///
    /// - Complexity: O(key and value bytes) time and space.
    fn edit(key: &str, value: &str) -> CellEdit {
        CellEdit {
            key: key.into(),
            canonical: value.into(),
        }
    }

    /// Reads an accepted published scalar without accessing the mutable model.
    ///
    /// - Complexity: O(named cells).
    fn text<'a>(owner: &'a SheetOwner, key: &str) -> &'a str {
        &owner
            .views()
            .iter()
            .find(|view| view.key == key)
            .unwrap()
            .text
    }
}
