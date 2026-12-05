//! Runs an inline, two-way loan calculator with session history.
//!
//! Run `cargo run -p adam-web-ui --example sheet-binding --features desktop`.
//! Edit principal or monthly payment, then commit with Enter or blur.

#![cfg_attr(
    any(
        all(not(target_arch = "wasm32"), not(feature = "desktop")),
        all(target_arch = "wasm32", not(feature = "web"))
    ),
    allow(dead_code)
)]

use adam_lang::{ModuleCompiler, ModulePath, ModuleSet, TypeRegistry};
use adam_web_ui::{
    BuildError, Renderer, ScalarCodec,
    binding::{
        Button, EditNumber, HostOutcome, ModelFactory, SheetEvent, SheetHandle, SheetOptions,
        use_sheet,
    },
    components::{Theme, number::CommitPolicy},
    initialize_sheet,
    input::InputError,
};
use cel_parser::{OpLookup, OperationSignature, ResolvedLeafType};
use cel_runtime::ValueType;
use dioxus::prelude::*;
use loan::LoanEstimate;
use std::rc::Rc;

#[path = "sheet_binding/loan.rs"]
mod loan;

/// Retains the exact first line of the adjacent inline source.
const SOURCE_ORIGIN: (&str, u32) = (file!(), line!() + 2);
/// Contains the calculator's sole root and its contributing requirements.
const SOURCE: &str = r#"sheet loan {
    cell principal: f64 = 20000.0 require { principal.positive(), positive_principal; };
    cell annual_rate: f64 = 6.0 require { annual_rate.terms_valid(1u32), nonnegative_rate; };
    cell months: u32 = 60u32 require { months > 0u32, positive_term; };
    cell payment: f64 = 0.0 require { payment.positive(), positive_payment; };
    out terms_valid := annual_rate.terms_valid(months);
    out factor := if terms_valid { annual_rate.payment_factor(months) } else { 0.0 };
    conditional terms_valid {
        true => {
            relationship {
                payment := principal * factor;
                principal := payment / factor;
            }
        }
    }
    out estimate := principal.loan_estimate(annual_rate, months, payment)
        require { estimate.estimate_valid(), representable_estimate; };
    out summary := estimate.loan_summary();
}"#;

/// Encodes full-precision values without applying display rounding.
///
/// - Complexity: O(encoded bytes) time and space.
fn encode_finite(value: &f64) -> String {
    value.to_string()
}

/// Decodes finite floating input, rejecting malformed text, NaN, and infinity.
///
/// # Errors
/// Returns a lexical diagnostic for malformed or non-finite text.
/// - Complexity: O(text bytes).
fn decode_finite(text: &str) -> Result<f64, InputError> {
    let value = text
        .parse::<f64>()
        .map_err(|error| InputError::Lexical(error.to_string()))?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(InputError::Lexical("Enter a finite number.".into()))
    }
}

/// Compiles one inline root and returns its single-construction installation factory.
///
/// # Errors
/// Returns type, operation, or source diagnostics; the factory reports construction errors.
/// - Complexity: Source compilation plus retained compiled metadata.
fn demo_factory() -> anyhow::Result<ModelFactory> {
    let mut types = TypeRegistry::new();
    types.register::<LoanEstimate>("LoanEstimate")?;
    let mut lookup = OpLookup::new();
    let float = ResolvedLeafType::new("f64", ValueType::leaf::<f64>());
    let uint = ResolvedLeafType::new("u32", ValueType::leaf::<u32>());
    let boolean = ResolvedLeafType::new("bool", ValueType::leaf::<bool>());
    let estimate = ResolvedLeafType::new("LoanEstimate", ValueType::leaf::<LoanEstimate>());
    for operation in [
        OperationSignature {
            name: "payment_factor",
            operands: vec![float.clone().into(), uint.clone().into()],
            result: float.clone().into(),
            emit: Box::new(|segment, _| segment.op2(loan::payment_factor)),
        },
        OperationSignature {
            name: "terms_valid",
            operands: vec![float.clone().into(), uint.clone().into()],
            result: boolean.clone().into(),
            emit: Box::new(|segment, _| segment.op2(loan::terms_valid)),
        },
        OperationSignature {
            name: "positive",
            operands: vec![float.clone().into()],
            result: boolean.clone().into(),
            emit: Box::new(|segment, _| segment.op1(loan::positive)),
        },
        OperationSignature {
            name: "loan_estimate",
            operands: vec![
                float.clone().into(),
                float.clone().into(),
                uint.into(),
                float.into(),
            ],
            result: estimate.clone().into(),
            emit: Box::new(|segment, _| {
                segment.op2(|months: u32, payment: f64| (months, payment))?;
                segment.op3(|principal: f64, rate: f64, (months, payment): (u32, f64)| {
                    loan::estimate(principal, rate, months, payment)
                })
            }),
        },
        OperationSignature {
            name: "estimate_valid",
            operands: vec![estimate.clone().into()],
            result: boolean.into(),
            emit: Box::new(|segment, _| segment.op1(|value: LoanEstimate| loan::is_valid(&value))),
        },
        OperationSignature {
            name: "loan_summary",
            operands: vec![estimate.into()],
            result: ResolvedLeafType::new("String", ValueType::leaf::<String>()).into(),
            emit: Box::new(|segment, _| segment.op1(|value: LoanEstimate| loan::summary(&value))),
        },
    ] {
        lookup.register_operation(operation)?;
    }
    let module: ModulePath = "calculator".parse().expect("fixed valid module name");
    let mut modules = ModuleSet::new();
    modules
        .insert_source_at(module.clone(), SOURCE_ORIGIN.0, SOURCE, SOURCE_ORIGIN.1)
        .map_err(|error| {
            anyhow::anyhow!(adam_web_ui::format_module_diagnostic(
                &error,
                &Renderer::plain()
            ))
        })?;
    let compiled = ModuleCompiler::new(types, lookup)
        .compile(modules)
        .map_err(|errors| {
            let mut message = String::new();
            // Preserve each independently owned compilation diagnostic.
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
        let mut parsed = compiled
            .instantiate_root(&module, "loan")
            .map_err(BuildError::Module)?;
        let diagnostics = parsed.diagnostics();
        let months = parsed.cell_names["months"].0;
        // Principal receives the newest initial priority, so payment derives first.
        parsed
            .write(months, 60u32)
            .and_then(|()| {
                for (key, value) in [("annual_rate", 6.0), ("principal", 20_000.0)] {
                    let id = parsed.cell_names[key].0;
                    parsed.write(id, value)?;
                }
                Ok(())
            })
            .map_err(|error| {
                BuildError::Runtime(Box::new(adam_web_ui::RuntimeFailure {
                    error,
                    file_name: SOURCE_ORIGIN.0.into(),
                    diagnostics: Box::new(diagnostics),
                }))
            })?;
        let mut built = initialize_sheet(parsed)?;
        for key in ["principal", "annual_rate", "payment"] {
            built.labels.add_cell_with_codec(
                built.keys[key],
                key,
                ScalarCodec {
                    encode: encode_finite,
                    decode: decode_finite,
                },
            );
        }
        Ok(built)
    }))
}

/// Copies text through the renderer's document channel without touching model history.
///
/// # Errors
/// Returns transport, missing-support, and clipboard permission diagnostics.
/// - Complexity: O(summary bytes) serialization and transport.
async fn copy_summary(summary: String) -> Result<(), String> {
    let encoded = serde_json::to_string(&summary).map_err(|error| error.to_string())?;
    let mut eval = document::eval(&format!(
        r#"
        try {{
            if (!navigator.clipboard?.writeText) {{
                dioxus.send({{Err: "Clipboard is unavailable in this document."}});
            }} else {{
                await navigator.clipboard.writeText({encoded});
                dioxus.send({{Ok: null}});
            }}
        }} catch (error) {{
            dioxus.send({{Err: String(error.message || error)}});
        }}
    "#
    ));
    eval.recv::<Result<(), String>>()
        .await
        .map_err(|error| format!("Clipboard transport failed: {error}"))?
}

/// Returns visible success or failure text for a clipboard attempt.
///
/// - Complexity: O(diagnostic bytes) time and space.
fn copy_status(result: Result<(), String>) -> String {
    match result {
        Ok(()) => "Summary copied.".into(),
        Err(error) => format!("Could not copy summary: {error}"),
    }
}

/// Reports rejected or fatal host operations without writing a readiness cell.
///
/// - Complexity: O(diagnostic bytes) time and space.
fn handle_event(event: SheetEvent, mut status: Signal<String>) {
    match event.outcome {
        HostOutcome::Accepted => {}
        outcome => status.set(format!("{outcome:?}")),
    }
}

/// Renders the calculator's mounted numeric controls and requirement-bound action.
///
/// - Complexity: Named-cell publication plus child rendering cost per revision.
#[component]
fn Calculator(sheet: SheetHandle, mut status: Signal<String>) -> Element {
    let summary = sheet
        .cell("summary")
        .view()
        .map_err(|error| error.to_string());
    let argument = sheet
        .typed_cell::<String>("summary")
        .map_err(|error| error.to_string());
    let (summary, argument) = match (summary, argument) {
        (Ok(summary), Ok(argument)) => (summary, argument),
        (Err(error), _) | (_, Err(error)) => return rsx! { pre { role: "alert", "{error}" } },
    };
    rsx! {
        Theme {
            main { style: "max-width:44rem;padding:2rem;margin:auto;display:grid;gap:1rem",
                h1 { "Loan affordability calculator" }
                p { "Edit principal or monthly payment. Press Enter or leave the field to commit. The most recently edited amount determines the direction." }
                div { id: "principal", EditNumber { bind: sheet.cell("principal"), label: "Principal ($)", commit_policy: CommitPolicy::OnCommit, fraction_digits: 2 } }
                div { id: "annual-rate", EditNumber { bind: sheet.cell("annual_rate"), label: "Annual nominal rate (%)", commit_policy: CommitPolicy::OnCommit } }
                div { id: "months", EditNumber { bind: sheet.cell("months"), label: "Term (months)", commit_policy: CommitPolicy::OnCommit } }
                div { id: "payment", EditNumber { bind: sheet.cell("payment"), label: "Monthly payment ($)", commit_policy: CommitPolicy::OnCommit, fraction_digits: 2 } }
                pre { id: "estimate", style: "white-space:pre-wrap", "{summary.text}" }
                div { style: "display:flex;gap:1rem;flex-wrap:wrap",
                    button { id: "undo", disabled: !sheet.can_undo().unwrap_or(false),
                        onclick: move |_| { if let Err(error) = sheet.undo() { status.set(error.to_string()); } }, "Undo" }
                    button { id: "redo", disabled: !sheet.can_redo().unwrap_or(false),
                        onclick: move |_| { if let Err(error) = sheet.redo() { status.set(error.to_string()); } }, "Redo" }
                    Button { bind: argument, onaction: move |summary| async move { status.set(copy_status(copy_summary(summary).await)); }, "Copy summary" }
                }
                p { id: "status", role: "status", "{status}" }
            }
        }
    }
}

/// Mounts one history-enabled owner and reports construction failures.
///
/// - Complexity: Compilation once, then calculator rendering per revision.
#[component]
fn App() -> Element {
    let factory = use_hook(|| demo_factory().map_err(Rc::new));
    let status = use_signal(String::new);
    let factory = match factory {
        Ok(factory) => factory,
        Err(error) => return rsx! { pre { role: "alert", "{error:#}" } },
    };
    match use_sheet(
        factory,
        SheetOptions { history: true },
        EventHandler::new(move |event| handle_event(event, status)),
    ) {
        Ok(sheet) => rsx! { Calculator { sheet, status } },
        Err(error) => {
            let message = error.render(&Renderer::plain());
            rsx! { pre { role: "alert", "{message}" } }
        }
    }
}

/// Launches the native calculator.
#[cfg(all(not(target_arch = "wasm32"), feature = "desktop"))]
fn main() {
    dioxus::LaunchBuilder::desktop()
        .with_cfg(
            dioxus::desktop::Config::new().with_window(
                dioxus::desktop::WindowBuilder::new()
                    .with_title("Loan affordability calculator")
                    .with_inner_size(dioxus::desktop::LogicalSize::new(900.0, 1000.0)),
            ),
        )
        .launch(App);
}

/// Launches the browser calculator.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn main() {
    dioxus::LaunchBuilder::web().launch(App);
}

/// Reports the missing renderer selection.
///
/// # Errors
/// Returns an error when the target's renderer feature is not enabled.
#[cfg(any(
    all(not(target_arch = "wasm32"), not(feature = "desktop")),
    all(target_arch = "wasm32", not(feature = "web"))
))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("enable desktop for native targets or web and dioxus/web for wasm")
}

#[cfg(test)]
#[path = "sheet_binding/tests.rs"]
mod tests;
