# Bind an Adam sheet to a Dioxus application

This guide helps Rust application developers build a two-way loan calculator
with named controls, requirement-bound actions, and session undo/redo. It covers
the boundary between an Adam model and its UI host, not Adam syntax or loan
underwriting.

## Run the calculator

You need Rust and your platform's Dioxus desktop prerequisites. On macOS, install
Apple's command-line developer tools. On Windows, install the Visual C++ build
tools and WebView2 runtime. On Linux, install Dioxus's WebKitGTK dependencies.

1. From the repository root, launch the example:

   ```bash
   cargo run -p adam-web-ui --example sheet-binding --features desktop
   ```

2. Confirm **Principal ($)** is `20,000.00`, **Annual nominal rate (%)** is `6`,
   **Term (months)** is `60`, and **Monthly payment ($)** is `386.66`.
   The initial total repayment is `$23199.36`, including `$3199.36` interest.
   Separators follow your document's locale.
3. Enter `30000` in **Principal ($)**. Payment updates as you type. Press Enter
   to finish the undo group; moving focus out of the field also finishes it.
4. Enter `400` in **Monthly payment ($)** and press Enter. Principal changes
   while payment stays `400`.
5. Change the rate or term. The most recently edited amount stays fixed.
   The rate slider spans `0` to `25` percent in `0.25`-point steps; typed rates
   outside that range clamp to the nearest endpoint.
6. Enter `0` in **Term (months)** and press Enter. The estimate becomes
   unavailable and **Copy summary** disables. The term stays editable.
7. Select **Undo** to restore a valid estimate.
8. Select **Redo** to restore the accepted invalid state.
9. Select **Undo** again to enable the summary action.
10. Select **Copy summary**. The status reports either **Summary copied.** or an
    explicit clipboard error. Clipboard support and permission depend on the
    document environment; failure leaves the model and history usable.

For a web build, install the `wasm32-unknown-unknown` Rust target and Dioxus CLI
0.7.10, then run:

```bash
dx serve --package adam-web-ui --example sheet-binding \
  --platform web --features web,dioxus/web
```

The [complete example](../adam-web-ui/examples/sheet_binding.rs) contains the
inline sheet, registrations, owner, controls, and clipboard action. Its
[loan calculations](../adam-web-ui/examples/sheet_binding/loan.rs) remain pure
Rust functions. Neither build needs an application JavaScript bundle or graph
crate. The library installs its compiled official control styles through
Dioxus's document API.

## Configure a consumer

For an application next to a `cel-rs` checkout, add these dependencies:

```toml
[features]
default = ["desktop"]
desktop = ["adam-web-ui/desktop", "dioxus/desktop"]
web = ["adam-web-ui/web", "dioxus/web"]

[dependencies]
adam-web-ui = { path = "../cel-rs/adam-web-ui" }
adam-lang = { path = "../cel-rs/adam-lang" }
cel-parser = { path = "../cel-rs/cel-parser" }
cel-runtime = { path = "../cel-rs/cel-runtime" }
dioxus = { version = "=0.7.10", features = [] }
serde_json = "1"
anyhow = "1"
```

Adjust the paths to your checkout. The library selects no renderer unless you
enable one. To copy the example into your own binary, copy `sheet_binding.rs`
and its `sheet_binding/loan.rs` helper together. Remove the example-only
`#[cfg(test)]` module declaration, or copy and adapt `sheet_binding/tests.rs`,
`sheet_binding/mounted.rs`, and their development dependencies before testing
your binary. For a web consumer with desktop enabled by default, pass
`--no-default-features --features web`.

## Compile inline source with provenance

`demo_factory() -> anyhow::Result<ModelFactory>` registers the example's
`LoanEstimate` type and pure operations. Each `OperationSignature` supplies
operand types, a result type, and an emitter over `DynSegment`. The four-operand
estimate adapter groups its last two stack values before `op3`; no numeric value
loses precision. Operations that can fail must use an `opNr` emitter.

Register the application type with
`types.register::<LoanEstimate>("LoanEstimate")?` and propagate registration
conflicts. Type registration supplies semantic-checking metadata and cell
storage support; it doesn't provide a UI codec.

The example keeps the raw sheet text next to its source origin:

```rust
const SOURCE_ORIGIN: (&str, u32) = (file!(), line!() + 1);
const SOURCE: &str = r#"sheet loan {
    cell principal: f64 = 20000.0;
}"#;
```

Keep the first raw-string line adjacent to the capture, including after
formatting. `ModuleSet::insert_source_at` retains the file name and one-based
first line without changing the source text or parser spans. The factory compiles
the module once, explicitly selects the `loan` root, and constructs and
initializes it once per installation. Compilation failures retain their owning
source diagnostics. For a sheet using only standard registrations,
`build_sheet_at(source, file_name, start_line)` provides the convenience path.
`AdamParser::parse_str_at` supports custom registrations and returns its typed
parser result.

The host sets initial edit priorities before initialization. Principal starts
at `20000`, rate at `6` percent, and term at `60` months; payment derives from
principal. Subsequent user edits use Adam's priorities, not callbacks that
rewrite the opposite control.

## Keep calculations and requirements in the model

The payment factor uses monthly rate `r = annual_percent / 1200`. At zero
interest it returns `1 / months`; otherwise it uses
`r / -(-months * ln1p(r)).expm1()` to avoid cancellation near zero.
The relationship multiplies principal by this factor or divides payment by it.

The relationship's guard depends only on rate and term. It cannot depend on
principal, payment, or estimate validity: those values belong downstream of the
guarded relationship and would create a cycle. Invalid terms deactivate the
relationship. The guarded factor's inactive `0.0` is never used for division
or presented as a valid estimate.

`LoanEstimate::Invalid` carries a diagnostic instead of guessed totals. Its
constructor rejects invalid terms, nonpositive or non-finite amounts, and
unrepresentable totals before multiplying or subtracting. Requirements protect
the inputs and estimate. The computed `summary: String` depends on the estimate,
so its contributing requirement closure includes both input and estimate
validity.

False requirements are accepted, editable states. They do not reject the
transaction or disable the input that you need to repair. Published
`CellView::issues` carries authored requirement labels.

The calculator attaches a finite-only `ScalarCodec<f64>` to its amount and rate
cells. Malformed input, NaN, and infinity fail conversion before mutation.
This local policy doesn't restrict the generic numeric editor's supported
floating values.

## Bind controls and typed actions

`use_sheet` constructs one event-loop-confined owner per mount and retains either
its success or its construction diagnostic. The example enables session history:

```rust
use_sheet(
    factory,
    SheetOptions { history: true },
    EventHandler::new(move |event| handle_event(event, status)),
)
```

Inside `Theme`, bind symbolic keys instead of runtime cell IDs:

```rust
rsx! {
    EditNumber {
        bind: sheet.cell("payment"),
        label: "Monthly payment ($)",
        commit_policy: CommitPolicy::OnCommit,
        fraction_digits: 2,
    }
}
```

`OnCommit` defers complete text drafts until Enter or blur. Incomplete text stays
local; invalid input reports a diagnostic and restores the accepted display.
`fraction_digits: Some(2)` changes presentation only. The model retains the
full-precision payment, and focusing and leaving a rounded control doesn't
write it back. Human-readable monetary output removes a minus sign only when
the formatted value rounds to zero.

*Source classification* describes the accepted solver direction, not
writability. Both amount controls remain editable when either one derives from
the other. Explicit `out` cells remain read-only.

Use the summary's typed binding for its action:

```rust
let argument = sheet.typed_cell::<String>("summary")?;
rsx! {
    Button {
        bind: argument,
        onaction: move |summary| async move {
            status.set(copy_status(copy_summary(summary).await));
        },
        "Copy summary"
    }
}
```

The button uses contributing requirements, not editor writability. It can act
on a valid output cell. Activation rechecks validity and clones the latest
argument under one owner borrow, then releases it before invoking the action.

`copy_summary` JSON-encodes that argument, sends JavaScript through
`document::eval`, and receives an explicit success/error message around
`navigator.clipboard.writeText`. Missing API support, permission denial, and
transport failures produce visible failures. Copying neither writes a cell
nor adds an undo step. There is no separate clipboard dependency.

## Separate session history from recordings

`SheetOptions { history: true }` enables checkpoints containing effective values,
aspirations, and solver state. `undo` and `redo` navigate them without
reconstructing the model. Navigation resets mounted drafts and emits
`ModelChange::Navigated`; it isn't a new user commit. At an endpoint, navigation
returns `Ok(false)`. A new accepted edit after undo clears redo.

Recordings serve a different purpose. A host can call
`sheet.capture(SCHEMA, &["summary"])` to capture contributing effective sources,
or `sheet.start_recording(SCHEMA.into(), &["summary"])` to record subsequent
user effective-source states. Recordings use stable keys and a caller-supplied
schema identity; choose a different identity when graph, initialization, or
codec contracts change.

Serialize `Recording` with `serde_json` when you need portable effective-source
data. `sheet.playback(factory, SCHEMA.into(), &recording, options)` validates and
applies that data to a fresh installation without recording feedback. A recording
doesn't retain filtered aspirations or all solver state, so playback isn't undo
and cannot recover a failed owner. The calculator intentionally has no recording
or recovery UI.

## Keep document policy outside the owner

The owner, factory, and callbacks stay on the UI/event-loop thread; they don't
promise `Send` or `Sync`. Marshal worker results back before accessing them.
`inspect` offers a read-only projection of a live accepted model. Don't mutate
inside an inspection callback. Reentrant accesses report `ReentrantMutation`;
outcomes wait until enclosing owner borrows end before reaching the host.

Conversion rejection preserves the live model, publication, and redo. An actual
mutation or propagation failure retires the failed model; don't inspect,
restore, or automatically reconstruct it. An application that needs recovery
owns its source/configuration and an accepted-input journal outside the owner.
`ModelChange::Committed` supplies ordered accepted groups. A recording failure
can accompany an accepted commit: preserve that commit even when recording stops.

Replacement, installation, and playback retire old bindings. Reacquire
`sheet.cell(...)` during rendering. When you already own an initialized
`SheetOwner`, use `SheetHandle::from_owner` or `install` rather than constructing
another model. Each installation starts its own optional history.

## Verify the integration

Run the calculator and library tests:

```bash
cargo test -p adam-web-ui --example sheet-binding --features example
cargo test -p adam-web-ui
```

Then exercise both native and web controls using the procedure in
[Run the calculator](#run-the-calculator). Confirm that invalid terms remain
editable, undo restores the previous direction, and a clipboard failure doesn't
prevent another edit.
