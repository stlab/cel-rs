# Adam UI simplification and loan-affordability example

Status: Approved on 2026-12-04.

## Intent and scope

This design gives implementers the boundaries and observable behavior for
simplifying `adam-web-ui`. Extract graph visualization, replace UI recovery
machinery with in-memory undo/redo, and demonstrate cell-bound actions through
a useful loan-affordability calculator.

The confirmed decisions are:

- Put graph visualization in a separate crate.
- Leave panic recovery to the higher-level document model.
- Provide multi-step undo/redo through in-memory sheet checkpoints.
- Require Rust's `Clone` for all sheet values, without another copying trait.
- Inline example sheets as Rust raw strings with source-line provenance.
- Enable a bound button when all contributing requirements hold, and pass the
  bound cell's value to its action.
- Include requirements on cells read by contributing requirements transitively.
- Use a loan-affordability estimator, with currency rounded only for display.

The remaining choices in this document are part of the approved design.
Existing APIs cited here describe the starting point. Proposed interfaces and
paths describe the intended implementation, not APIs already available.

This work excludes durable checkpoint serialization, cross-process history,
document recovery design, amortization schedules, fees, extra repayments,
variable interest rates, and changes to either language's grammar.

## Starting point

The relevant implementation boundaries are:

| Area | Evidence | Consequence |
| --- | --- | --- |
| Graph exports | `adam-web-ui/src/lib.rs:15-29` | Controls and visualization share one public crate. |
| Graph presentation metadata | `adam-web-ui/src/graph/data.rs:1-5` | Graph conversion depends on `Labels`. |
| Graph assets | `begin/src/app.rs:524-530`, `xtask/src/live_book_assets.rs:161-179` | Begin owns assets also staged for book and slide consumers. |
| Recovery-oriented owner | `adam-web-ui/src/binding/owner.rs:25-47` | The owner retains a factory, accepted journal, and recordings. |
| Requirement rejection | `adam-web-ui/src/binding/owner.rs:468-474` | The binding layer rejects successfully propagated states with false requirements. |
| Input publication | `adam-web-ui/src/binding/owner.rs:500-540` | Editor invalidity includes filter diagnostics, not action requirement validity. |
| Effective-value capture | `adam-rs/src/sheet.rs:2266-2294` | Existing capture deliberately omits aspirations, priorities, and subsequent-edit behavior. |
| Cell storage | `adam-rs/src/cell.rs:40-77` | State includes source and derived values, strengths, and remembered strengths. |
| Source ownership | `adam-lang/src/source_map.rs:24-39` | Source owners retain names and text but no starting line. |
| Standalone example | `adam-web-ui/examples/sheet_binding.rs:458-487` | Recording, recovery, and failure injection dominate the example. |

`begin/src/recovery.rs:10-20` and
`adam-lang-book-live/src/lib.rs:491-525` also consume the binding owner's
recovery journal. Removing that ownership requires migrating these consumers,
not leaving dangling APIs or silently dropping their document-level behavior.

## Approaches

### Sheet history

Replaying accepted edits can reconstruct a model, but makes history depend on
reconstruction and replay. Effective-value recordings reproduce settled values
under their existing contract, but do not reproduce future editing behavior.
Neither is an undo checkpoint.

Use independent in-memory checkpoints of mutable sheet state. Keep graph
structure and immutable executable metadata outside the copied state. This
preserves editing behavior without rerunning relationships during restore.

The user selected uniform `Clone` support rather than optional checkpoint
capability for otherwise non-`Clone` cells. The user also selected session-only
history rather than durable serialization.

### Example

The alternatives discussed were loan affordability, a savings goal, and bill
splitting. Loan affordability makes amount and payment usefully editable in
either direction while keeping the main interface small. The user selected it.

The user selected a full-precision estimate with display rounding rather than
a cent-rounded repayment schedule with a special final payment.

### Graph dependencies

Keep the graph-to-`Labels` adapter in the graph crate and permit a one-way
dependency on `adam-web-ui`. This reuses the established presentation metadata.
Extracting a separate metadata abstraction would broaden this change without
improving the requested separation.

## Crate boundaries

Create `adam-graph-ui` at the proposed workspace path `adam-graph-ui/`.
Move the graph data model, conversion, Dioxus view, Rust/JavaScript channel,
geometry constraints, interaction bridge, graph-specific assets, and their
tests there.

`adam-web-ui` must not depend on or re-export `adam-graph-ui`. A calculator that
uses only controls and bindings must not require graph assets or graph
initialization. Move dependencies used only by the graph to its crate.

`adam-graph-ui` can depend on `adam-rs`, `adam-lang`, `adam-web-ui`, and the
geometry and rendering libraries its implementation needs. It selects no
application renderer by default.

Migrate Begin and the live book renderer to direct graph-crate imports.
Update book and slide asset staging, JavaScript test imports, workspace
membership, and feature forwarding together. Keep graph lifecycle behavior:
ordinary updates preserve layout; source replacement retires the preceding
channel; unmount cancels owned work.

Move the canonical graph JavaScript, CSS, and D3 asset inputs out of Begin.
Application build or staging steps can copy assets from the graph crate, but
must not maintain independently edited copies. Graph legends specific to Begin
remain in Begin. The loan calculator has no graph dependency; Begin and the
book retain visualization as separate consumers.

## Sheet value semantics

Require `Clone` alongside the existing requirements on every type stored in a
sheet. Carry that bound through cell creation, native templates, language
adapters, and other entry points that create cells. A write to an existing cell
continues to require the cell's registered concrete type.

Store the type-erased adapter for `T::clone` with the cell's existing type
operations. Do not introduce a public copyability trait, a second registration
protocol, or serialization as a substitute for `Clone`.

Cloned values must represent independent mutable values. Immutable subobjects
can share ownership. Cloning a handle to mutable represented state does not
satisfy checkpoint independence; document this semantic requirement on sheet
values. Do not require `Eq`, `Default`, or `Debug` merely to make checkpoints.
Keep existing adapter-specific requirements where those operations are needed.

Existing requirements that methods, filters, requirements, and conditional
expressions are pure remain in force. A checkpoint does not copy external
resources, callback environments, or application state outside the sheet.

## Checkpoint contract

The proposed public interface consists of `SheetCheckpoint`,
`Sheet::checkpoint()`, and `Sheet::restore(&SheetCheckpoint)`.
`SheetCheckpoint` implements `Clone`; cloning and repeated restores leave the
checkpoint independently reusable.

A checkpoint captures a usable sheet's mutable state, including pending edits
if capture occurs before propagation. The UI captures only after successful
propagation. Capture must not evaluate callbacks.

Restore requires a usable sheet with the same identity and unchanged graph
structure as at capture. Adding cells, relationships, filters, requirements,
or conditionals invalidates preceding checkpoints. These are programmatic
preconditions, checked with `debug_assert!` where practical. The safe API
remains memory-safe even after a precondition violation. Checkpoints do not
rebuild graphs or restore into another sheet.

Restore reinstates:

- Source aspirations and derived overrides, including compound values.
- Current and remembered strengths, plus the next-strength counter.
- Pending changes and the public changed-cell observations.
- The last selected plan and its active conditional relationships.
- Requirement and filter diagnostics.
- State needed for subsequent writes and propagation to behave as at capture.

Restore does not execute methods, filters, requirements, or conditional
expressions. It does not emit user edits. Share immutable plans where safe;
invalidate or restore performance-only caches without changing observable
results. A checkpoint must not retain an alias to mutable live values.

Neither checkpoint creation nor restore catches panics from `Clone` or other
user code. They provide no panic recovery or expensive rollback guarantee.
Never use restore to make a sheet usable after a mutating operation returns
an error or panics.

Document costs in terms of cell count, captured metadata, and the sum of held
values' clone costs. Restore also pays destruction costs for replaced state.
Sharing immutable plans does not make the entire operation constant-time.
Each history insertion copies one state, not the preceding history.

## UI ownership and failure boundary

The binding owner retains the live model, immutable published cell views,
and optional history. It does not retain a reconstruction factory for later
recovery. A construction helper can invoke a factory once during initialization.

Remove automatic recovery journaling and explicit reconstruction from the
binding owner. Expose committed-edit notifications, after releasing the model
borrow, so a higher-level document owner can maintain its own persistence or
recovery representation. Do not require serialization or a recovery schema
merely to bind controls.

Preserve effective-source recording as a distinct, opt-in facility for clients
that need it. It is not the implementation of undo/redo. Remove its controls
and custom codec demonstration from the standalone calculator, not unrelated
source-capture functionality from `adam-rs`.

Keep these outcomes distinct:

1. A lexical or conversion rejection occurs before mutation. Keep the live
   sheet and history unchanged; show the input diagnostic.
2. Successful propagation with false requirements or filter diagnostics
   publishes the state and its diagnostics. It remains editable and undoable.
   The same rule applies to initial construction.
3. A mutating runtime error makes the sheet unavailable and safely
   discardable. Report an independently owned diagnostic to the host without
   consulting the failed model again.
4. A panic propagates to the application's boundary. The UI does not catch it,
   reconstruct the model, retry, save recovery files, or resume interaction.

Undo is available only on a usable model. It is not recovery from outcome 3
or 4. Render an unavailable/error state if control returns after a runtime
error; do not keep displaying an actionable last-good model as if it were live.

Migrate Begin and book document-level journal ownership to their host layers
as needed to preserve their existing explicit policies. This is ownership
migration, not a new panic-catching or document-recovery feature.

## Undo and redo

History is an ordered sequence of checkpoints with a cursor. The initial
successfully propagated model is entry zero. All history lives in memory and
ends when the owner is dropped.

Keep history optional for reusable consumers. Enable it for the calculator
without a fixed entry-count cap. Expose `can_undo`, `can_redo`, `undo`, and
`redo` through the binding handle; disable the corresponding UI controls at
the ends. Calling undo or redo at an end reports that no transition occurred.

A committed transaction performs its ordered writes, propagates once,
publishes coherent values and diagnostics, and appends one checkpoint.
Discard the redo suffix only when a new transaction commits after undo.
An empty transaction, rejected draft, failed action, or history navigation
does not append a checkpoint or discard redo.

Do not deduplicate entries solely by displayed values. A write can change
priority and subsequent behavior without changing displayed text.
Programmatic committed edits follow the same history rules as user edits;
initial setup precedes history creation.

Undo and redo restore one checkpoint and republish the model without
resubmitting writes, invoking button actions, recording playback, or creating
new history entries. Notify observers of history navigation distinctly from
a committed edit. Reset unfinished editor drafts to the restored model.

For the calculator, Enter or a successful blur commits a text edit. Enter
followed by blur must not commit twice. Typing and invalid drafts stay local
until commitment. Treat a complete slider or repeated stepper gesture as
one history step if such a control participates in a history-enabled form;
live preview updates must not create one step per pointer or key event.
Cancellation restores the gesture's starting checkpoint.

## Requirement validity and bound actions

Add a general requirement-validity query to `adam-rs`, proposed as
`Sheet::cell_valid(CellId)`. Before successful propagation it returns false.
The cell must belong to the sheet.

Validity includes requirements on the cell and on every cell in its current
value-dependency cone. Include intermediate derived cells, selected-method
inputs, conditional selectors governing those values, and conforming filter
arguments.

For each included requirement, also include its declared input cells, their
value dependencies, and their requirements, recursively. A passing requirement
does not stop this traversal: if it reads a cell whose own requirement fails,
the bound action is invalid. Track visited cells and requirements so cycles
terminate and shared dependencies do not duplicate diagnostics.

Do not traverse unselected relationship directions or inactive branch values
unless an included requirement explicitly reads them. Requirements on
unrelated components must not disable the action. Keep direct-cell
requirement status available separately.

Use one shared solver-level definition for action validity and associated
requirement diagnostics. Cache or batch traversal where useful; do not hide
repeated whole-graph searches in each widget. Document actual graph and
requirement-input traversal costs.

Expose a typed bound-action control, proposed as `binding::Button<T>`.
Keep the unbound, model-independent styled `components::button::Button`.
A typed binding reports a missing cell or incompatible type explicitly; it
does not substitute an empty value or silently disable an unexplained action.

The bound button's model-dependent enabled state comes from requirement
validity, not editor writability. Derived and `out` cells can be action
arguments even when they are read-only or forced. Filter diagnostic styling
alone is not a substitute for the requirement-validity query.

At activation, recheck validity and clone the cell's current typed value
under one model borrow. Release that borrow before invoking the action with
the owned value. A stale DOM event must not act on an invalid cell, and a
callback can reenter the binding API without a retained model borrow.

An action need not mutate the sheet. Clipboard failures remain visible
application errors; they do not discard the model or append history.
Avoid a separate application-maintained `ready` flag that duplicates sheet
requirements.

## Embedded source provenance

Put each sheet owned by the standalone example directly in its Rust source.
Do not require an adjacent `.adm2` file. Standalone language fixtures and book
examples authored as language documents remain separate files.

Capture the Rust file name and the physical line containing the raw string's
first content position. A leading newline is part of the source and affects
this mapping. For example, inside a factory:

```rust
let start_line = line!() + 1;
let source = r#"
sheet loan {}
"#;
```

The blank first source line maps to the `let source` line. The sheet
declaration maps to the following Rust line. Keep the capture adjacent to the
literal and verify it after formatting.

Carry the one-based starting line with the immutable source owner.
The proposed additions are `SourceMap::insert_at`,
`SourceId::start_line`, and a matching `ModuleSet::insert_source_at`.
Preserve ordinary file inputs with a starting line of one. Use the same
source-origin information for anonymous parse/build entry points.

Keep parser spans relative to the sheet text. Diagnostic rendering uses
`rust_line = start_line + sheet_line - 1`, without padding the source,
modifying spans, or rewriting rendered error strings.

Preserve origins through rejected module insertion, parsing, type checking,
instantiation labels, runtime labels, and secondary source labels. Labels
from separately owned definitions use their own origins. Do not apply the
root example's offset to every file.

## Loan-affordability calculator

Use the existing standalone `sheet-binding` target so its launch and serve
integration remain discoverable. Replace its fixture and mixed feature demo
with a single inline loan sheet and a focused interface:

```text
Loan affordability

Loan amount        [20,000.00]
Annual interest    [     6.0] %
Term               [      60] months
Monthly payment    [  386.66]

Total repaid        23,199.36
Total interest       3,199.36

[Undo] [Redo]             [Copy summary]

Estimate only. Fixed rate, monthly payments, no fees.
Displayed amounts are rounded; this is not a repayment schedule.
```

Loan amount and monthly payment are ordinary editable cells in a two-way
relationship. The most recent edit chooses the driving quantity according
to normal Adam priorities. Annual nominal interest rate and positive,
whole-month term are independent source inputs. Changing them preserves
the normal priority-driven direction; application callbacks must not
manually decide which field to overwrite.

Start with a loan amount of 20,000, annual nominal interest of 6 percent,
and 60 payments. Initialize priorities so amount drives the first payment
calculation. Use locale-aware editors and show monetary values to two
fractional digits without committing their formatted text back to the model.

For principal `P`, monthly payment `M`, monthly rate `r = annual_percent / 1200`,
and payment count `n`, the relationship is:

```text
r = 0:  M = P / n                 P = M * n
r > 0:  M = P * r / d             P = M * d / r
        d = 1 - (1 + r)^(-n)
```

Use a numerically stable equivalent such as
`d = -expm1(-n * ln1p(r))`; do not lose the near-zero-rate case to
subtraction cancellation. Retain `f64` calculation precision. Compute total
repaid as `n * M` and total interest as total repaid minus principal.
Round only in presentation and the copied human-readable summary.
Consequently, multiplying the displayed rounded payment by `n` need not
equal the displayed total.

The input and result requirements cover finite positive principal and
payment, finite nonnegative interest, positive whole-month term, and finite
representable estimates. Zero interest is valid. Negative interest,
non-finite input text, and overflow must produce explicit diagnostics,
not panics or success-shaped numeric defaults.

Guard domain-dependent calculations so ordinary invalid financial input
does not become a method error that retires the UI. Invalid requirement
states remain editable. If calculation is suspended, mark dependent
estimates unavailable rather than displaying retained numbers as valid.
The implementer can choose guarded relationships or an explicit calculation
result representation; adding an option type or financial number system to
the languages is outside scope.

Bind **Copy summary** to a computed summary cell with its contributing
requirements. Include principal, rate, term, payment, totals, and the
estimate qualification. Pass that cell's string value to the clipboard
action. Report success or clipboard permission failure visibly. Copying is
an external action, not an undo step.

Keep financial relationships and requirements in the sheet. Rust supplies
registered, pure numeric or formatting operations where the language lacks
them, rather than implementing a second model in event handlers. Do not
add custom badge types, recovery persistence, recording controls, or
failure-injection controls to this example.

## Contract-derived verification

The implementation must cover these independent contracts:

| Component | Required cases |
| --- | --- |
| Clone and checkpoints | Independent nested mutable values; immutable sharing; repeated restore; cloned checkpoints; capture before and after propagation. |
| Restored behavior | Source versus effective values; priority-only edits; remembered strengths and spring-back; conditional selection; pending/changed observations; diagnostics; subsequent edits compared with an uninterrupted equivalent sheet. |
| Restore execution | Restore invokes no relationship, filter, conditional, or requirement callbacks. |
| History | Multiple undo/redo steps; boundaries; grouped edits; redo truncation only on commit; invalid-requirement states; draft reset; no callback feedback. |
| Failure boundary | Rejected conversion preserves the usable model; runtime failure makes it unavailable; no reconstruction, retry, or persistence from the UI owner. |
| Action validity | Direct and intermediate requirements; requirements on requirement inputs, even when the reading predicate passes; cycles and shared dependencies; selectors; conforming filter arguments; inactive branches; unrelated failures; derived and output argument cells. |
| Action dispatch | Latest value, owned argument, stale disabled activation, type/key diagnostics, and callback reentrancy without a model borrow. |
| Source origins | First and later lines; leading newline; primary and secondary labels; rejected syntax; type and runtime errors; separate module origins; file-based inputs remain line-one based. |
| Loan calculations | Both directions; zero and near-zero interest; initial values; priorities after rate/term edits and undo; display rounding without model drift; invalid domains and non-finite results. |
| Example UI | Bound controls, invalid-state diagnostics, action availability, copy status, and history controls through rendered interaction. |
| Graph extraction | Begin and book consumers; asset staging; channel replacement/unmount; graph JavaScript tests; control-only consumers without graph initialization. |

Use the repository's existing test harnesses. Do not add a package-consumption
test framework or treat screenshots as a substitute for unit tests of logic.
Do not test unspecified behavior after checkpoint precondition violations.

Before an implementation PR, run the applicable workspace build, tests,
doctests, warning-denied library documentation, formatting, and all five
Clippy configurations from the contributor instructions. Render and exercise
both the calculator and the affected Begin graph integration. Run the existing
Begin JavaScript tests and the extracted graph tests in their owning package.

## Implementation boundaries

Implement the core value operations, checkpoints, and validity semantics
before wiring UI history and actions. Graph extraction can proceed as an
independent change, but its consumers and asset staging must move together.
Update `docs/dioxus-integration.md` and affected library examples with the
calculator and the document/UI ownership boundary.

Keep history representation, internal cache handling, numeric helper
factoring, and the precise generic binding syntax as implementer choices,
subject to the contracts here. Do not add compatibility shims for provisional
APIs. If implementation spans phases, record completed, deferred, and required
work in the repository's dated handoff before opening a phase PR.
