//! Cell display/write metadata and diagnostic formatting for a live [`adam_rs::Sheet`].
//!
//! [`Labels`] associates display metadata (names, type-erased display and write closures)
//! with stable [`CellId`] keys, driving [`crate::SheetInspector`]'s rendering.
//! [`format_adam_error`] formats an [`adam_rs::Error`] as a rustc-style diagnostic when
//! possible.

use crate::input::{InputError, NumberKind, NumericRange};
use adam_lang::SheetDiagnostics;
use adam_lang::type_registry::TypeShape;
use adam_rs::{CellId, Error, Sheet};
pub use annotate_snippets::Renderer;
use cel_parser::{FormatRustcStyle, SpanContext, SpanLabel};
use indexmap::IndexMap;
use std::any::TypeId;

/// Parses canonical input without mutating a model.
///
/// # Examples
///
/// `(meta.prepare)("42")` produces an owned write before a transaction starts.
pub type PrepareFn = Box<dyn Fn(&str) -> Result<PreparedWrite, InputError>>;

/// Encodes an effective value exactly or reports an unavailable capability.
///
/// # Examples
/// `(meta.capture)(&sheet)` returns canonical text, not rounded display text.
pub type CaptureFn = Box<dyn Fn(&Sheet) -> Result<String, InputError>>;

/// Reads exact live filter endpoints without a binary64 conversion.
///
/// # Examples
/// `meta.exact_range.as_ref().map(|range| range(&sheet))` queries a range filter.
pub type ExactRangeFn = Box<dyn Fn(&Sheet) -> Result<NumericRange, InputError>>;

/// Owns the heterogeneous write operation until its transaction applies it.
type ApplyFn = Box<dyn FnOnce(&mut Sheet, CellId) -> Result<(), Error>>;

/// Owns an already decoded scalar, independent of any mutable sheet.
///
/// # Examples
/// ```
/// let mut sheet = adam_rs::Sheet::new();
/// let id = sheet.add_cell(1_i32);
/// adam_web_ui::PreparedWrite::new(2_i32).apply(&mut sheet, id).unwrap();
/// assert_eq!(*sheet.read::<i32>(id).unwrap(), 2);
/// ```
pub struct PreparedWrite {
    apply: ApplyFn,
}

impl PreparedWrite {
    /// Takes ownership of a decoded scalar for one later write.
    ///
    /// # Examples
    /// See [`PreparedWrite`] for applying a decoded scalar.
    pub fn new<T: std::any::Any>(value: T) -> Self {
        Self {
            apply: Box::new(move |sheet, id| sheet.write(id, value)),
        }
    }

    /// Consumes the value in one mutating write without parsing.
    ///
    /// # Errors
    /// Returns the sheet's invalid-ID or type error. On error the caller must
    /// discard the sheet without reading or reusing it.
    ///
    /// # Examples
    /// See [`PreparedWrite`] for a successful write.
    pub fn apply(self, sheet: &mut Sheet, id: CellId) -> Result<(), Error> {
        (self.apply)(sheet, id)
    }
}

/// Supplies an exact scalar encoding and its inverse.
///
/// - Precondition: decoding an encoded value preserves that value, including
///   signed zero for floating-point scalars. NaN payload identity is not part of
///   Rust primitive textual encoding.
/// - Complexity: Encoding and decoding have the supplied functions' costs.
///
/// # Examples
/// ```
/// let codec = adam_web_ui::ScalarCodec::<u64> {
///     encode: u64::to_string,
///     decode: |s| s.parse().map_err(|_| adam_web_ui::input::InputError::Lexical(s.into())),
/// };
/// assert_eq!((codec.decode)(&(codec.encode)(&u64::MAX)).unwrap(), u64::MAX);
/// ```
pub struct ScalarCodec<T> {
    /// Encodes without rounding or narrowing.
    pub encode: fn(&T) -> String,
    /// Decodes or reports an input diagnostic without mutation.
    pub decode: fn(&str) -> Result<T, InputError>,
}

/// Display and write metadata for a single cell.
///
/// # Examples
///
/// Read `labels.cells[&id].number_input_safe` to select a binary64 numeric control, and
/// invoke its `capture` callback to obtain exact current text.
pub struct CellMeta {
    /// Human-readable cell name shown in the inspector.
    pub label: String,
    /// `true` if the cell holds a `bool`, so [`crate::SheetInspector`] can render it as a
    /// checkbox instead of a text field.
    pub is_bool: bool,
    /// `true` if the cell holds one of the 14 numeric primitive types.
    /// Numeric draft and clamp semantics apply even when its editor is text-valued.
    pub is_numeric: bool,
    /// Selects binary64 number/slider controls for floats and integer domains up to
    /// 32 bits. Wider integer domains use exact text controls, including ranged cells.
    pub number_input_safe: bool,
    /// Identifies integer parsing/clamp semantics. Binary64-safe integer controls
    /// use a unit step; wider domains retain exact text.
    pub is_integer: bool,
    /// Returns the current cell value as a display string.
    pub display: Box<dyn Fn(&Sheet) -> String>,
    /// Decodes canonical input before any mutation in a transaction.
    pub prepare: PrepareFn,
    /// Encodes the effective scalar exactly, separately from display formatting.
    pub capture: CaptureFn,
    /// Reports whether exact scalar encoding and decoding are supported.
    pub codec_supported: bool,
    /// Identifies the concrete numeric primitive without narrowing.
    pub number_kind: Option<NumberKind>,
    /// Reads exact live filter bounds, if this cell has a range filter.
    pub exact_range: Option<ExactRangeFn>,
    /// Live slider bounds, present only for a numeric cell whose filter is a
    /// [`adam_rs::FilterKind::Range`] — recomputed from the filter's current argument values on
    /// every call, so a range driven by other cells or relationships stays live.
    /// These approximate `f64` bounds do not format cell values; wide-integer editors
    /// do not use them to render or transport values.
    #[allow(clippy::type_complexity)]
    pub range: Option<Box<dyn Fn(&Sheet) -> (f64, f64)>>,
}

/// Associates human-readable labels and type-erased closures with stable sheet IDs.
///
/// # Examples
///
/// `labels_from_cell_names(&parsed, &parsed.cell_names)` creates declaration-ordered
/// metadata suitable for a `SheetInspector`.
pub struct Labels {
    /// Cells in insertion order (preserves display ordering).
    pub cells: IndexMap<CellId, CellMeta>,
}

impl Labels {
    /// Creates an empty label set.
    ///
    /// # Examples
    ///
    /// ```
    /// assert!(adam_web_ui::Labels::new().cells.is_empty());
    /// ```
    pub fn new() -> Self {
        Self {
            cells: IndexMap::new(),
        }
    }

    /// Registers display metadata for a cell of type `T`.
    ///
    /// - Precondition: `id` is a live cell in the sheet this `Labels` will be used with.
    /// - Precondition: `T` matches the type registered with `Sheet::add_cell` for `id`.
    /// - Precondition: `T`'s `Display`/`FromStr` pair satisfies [`ScalarCodec`]'s
    ///   preservation contract; otherwise use [`Self::add_cell_with_codec`].
    ///
    /// Infers Boolean and primitive numeric classification. Use
    /// [`labels_from_cell_names`] to attach live filter-range metadata.
    ///
    /// - Complexity: O(label.len()) registration time and space; display and parsing
    ///   callbacks subsequently incur their concrete type's formatting/parsing costs.
    ///
    /// # Examples
    ///
    /// ```
    /// let mut sheet = adam_rs::Sheet::new();
    /// let id = sheet.add_cell(3i64);
    /// let mut labels = adam_web_ui::Labels::new();
    /// labels.add_cell::<i64>(id, "count");
    /// assert_eq!((labels.cells[&id].display)(&sheet), "3");
    /// ```
    pub fn add_cell<T>(&mut self, id: CellId, label: &str)
    where
        T: std::any::Any + std::fmt::Display + std::str::FromStr + 'static,
        T::Err: std::fmt::Display + std::any::Any,
    {
        self.add_cell_with_codec(
            id,
            label,
            ScalarCodec {
                encode: T::to_string,
                decode: decode_scalar::<T>,
            },
        );
    }

    /// Registers a custom scalar with an exact encoder and decoder.
    ///
    /// Preserves the cell's registered live range bounds.
    ///
    /// - Precondition: `id` stores `T` in the associated sheet.
    /// - Precondition: `codec` satisfies [`ScalarCodec`]'s preservation contract.
    /// - Complexity: O(label bytes) registration; callbacks incur codec costs.
    ///
    /// # Examples
    /// ```
    /// let mut sheet = adam_rs::Sheet::new();
    /// let id = sheet.add_cell(true);
    /// let mut labels = adam_web_ui::Labels::new();
    /// labels.add_cell_with_codec(id, "enabled", adam_web_ui::ScalarCodec {
    ///     encode: bool::to_string,
    ///     decode: |s| s.parse::<bool>()
    ///         .map_err(|e| adam_web_ui::input::InputError::Lexical(e.to_string())),
    /// });
    /// assert_eq!((labels.cells[&id].capture)(&sheet).unwrap(), "true");
    /// ```
    pub fn add_cell_with_codec<T: std::any::Any>(
        &mut self,
        id: CellId,
        label: &str,
        codec: ScalarCodec<T>,
    ) {
        let kind = numeric_kind::<T>();
        let encode = codec.encode;
        let (exact_range, range) = self
            .cells
            .get_mut(&id)
            .map(|meta| (meta.exact_range.take(), meta.range.take()))
            .unwrap_or_default();
        self.cells.insert(
            id,
            CellMeta {
                label: label.to_owned(),
                is_bool: TypeId::of::<T>() == TypeId::of::<bool>(),
                is_numeric: kind.is_some(),
                number_input_safe: kind.is_some_and(|kind| {
                    !matches!(
                        kind,
                        NumberKind::Signed(64 | 128) | NumberKind::Unsigned(64 | 128)
                    )
                }),
                is_integer: matches!(kind, Some(NumberKind::Signed(_) | NumberKind::Unsigned(_))),
                display: Box::new(move |sheet| {
                    sheet
                        .read::<T>(id)
                        .map(encode)
                        .unwrap_or_else(|error| format!("<unavailable: {error}>"))
                }),
                prepare: Box::new(move |s| (codec.decode)(s).map(PreparedWrite::new)),
                capture: Box::new(move |sheet| {
                    sheet
                        .read::<T>(id)
                        .map(encode)
                        .map_err(|e| InputError::UnsupportedEditor(e.to_string()))
                }),
                codec_supported: true,
                number_kind: kind,
                exact_range,
                range,
            },
        );
    }

    /// Registers display-only metadata for a canonical compound cell of any shape.
    ///
    /// `prepare` and `capture` return `Err` — no exact compound codec exists yet (tracked as a
    /// follow-up: see the "Support editing tuple-typed cells in `begin`" GitHub issue). The
    /// field still participates fully in [`crate::SheetInspector`]'s existing
    /// invalid/warning/disabled machinery, since that's entirely keyed on `CellId`, not on any
    /// per-type behavior.
    ///
    /// Missing storage or formatting capability displays `?`; unsupported writes
    /// always return an explicit error without mutating the sheet.
    ///
    /// - Complexity: Preparation O(1); display O(n + v + s) for n type nodes,
    ///   v values and s output bytes, excluding leaf formatter costs.
    ///
    /// # Examples
    /// ```
    /// let sheet = adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
    ///     .parse_str("sheet s { cell xs: [i32]; }").unwrap();
    /// let id = sheet.cell_names["xs"].0;
    /// let mut labels = adam_web_ui::Labels::new();
    /// labels.add_compound_cell(&sheet, id, "xs");
    /// assert_eq!((labels.cells[&id].display)(&sheet), "[]");
    /// ```
    pub fn add_compound_cell(&mut self, sheet: &Sheet, id: CellId, label: &str) {
        let formatter = adam_lang::prepare_compound_cell_formatter(sheet, id);
        self.cells.insert(
            id,
            CellMeta {
                label: label.to_owned(),
                is_bool: false,
                is_numeric: false,
                number_input_safe: false,
                is_integer: false,
                display: Box::new(move |sheet| {
                    formatter
                        .as_ref()
                        .ok()
                        .and_then(|format| format(sheet).ok())
                        .unwrap_or_else(|| "?".to_owned())
                }),
                prepare: Box::new(|_| {
                    Err(InputError::UnsupportedEditor(
                        "editing compound cells is not yet supported".into(),
                    ))
                }),
                capture: Box::new(|_| {
                    Err(InputError::UnsupportedEditor(
                        "exact compound capture is not yet supported".into(),
                    ))
                }),
                codec_supported: false,
                number_kind: None,
                exact_range: None,
                range: None,
            },
        );
    }
}

impl Default for Labels {
    /// Returns `Labels::new()`.
    fn default() -> Self {
        Self::new()
    }
}

/// Formats a floating-point value for display, rounded to 2 decimal places with
/// trailing zeros (and a bare trailing decimal point) trimmed.
///
/// Used in place of plain `Display` for `f32`/`f64` cells so inspector fields show `86.67`
/// and `300` rather than `86.666666666667` and `300.0`. Not applied to other cell types:
/// precision has no meaningful effect on integers, and it would truncate `String` values
/// outright.
///
/// # Examples
///
/// ```text
/// format_rounded(86.666666666667) == "86.67"
/// format_rounded(300.0)            == "300"
/// format_rounded(-0.001)           == "0"
/// ```
pub fn format_rounded(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0');
    let s = s.trim_end_matches('.');
    if s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// Converts a filter-recognized primitive to approximate `f64` slider bounds.
///
/// Large integers can lose precision beyond 2^53; this display-only conversion does
/// not define integer storage, integer field formatting, or string-write semantics.
trait ToF64Display {
    /// Returns the primitive's nearest representable display approximation.
    fn to_f64_display(&self) -> f64;
}

/// Implements the documented display-only conversion for numeric primitives.
macro_rules! impl_to_f64_display {
    ($($T:ty),*) => {
        $(impl ToF64Display for $T {
            /// Returns this primitive's display-only `f64` approximation.
            fn to_f64_display(&self) -> f64 {
                *self as f64
            }
        })*
    };
}
impl_to_f64_display!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

/// Builds a [`Labels`] from an adam-lang-style declaration-ordered cell name map.
///
/// Matches each scalar cell's `TypeId` against the built-in primitive types
/// `adam_lang::TypeRegistry::new()` registers. Tuple and array cells
/// appear with a Debug-formatted, display-only entry via
/// [`Labels::add_compound_cell`]. Cells whose `TypeId` is none of the built-in
/// primitives, including callable signatures, remain visible with an explicit
/// unsupported-codec diagnostic.
///
/// - Complexity: O(n + t + s) registration work for cells n, copied label bytes t,
///   and prepared compound type structure s; later value formatting has its own costs.
///
/// # Examples
///
/// ```
/// let parsed = adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
///     .parse_str("sheet example { cell width: i64; }").unwrap();
/// let labels = adam_web_ui::labels_from_cell_names(&parsed, &parsed.cell_names);
/// assert!(labels.cells[&parsed.cell_names["width"].0].is_integer);
/// ```
pub fn labels_from_cell_names(
    sheet: &Sheet,
    cell_names: &IndexMap<String, (CellId, TypeShape)>,
) -> Labels {
    let mut labels = Labels::new();
    for (name, (id, shape)) in cell_names {
        let id = *id;
        let type_id = match shape {
            TypeShape::Named(type_id) => *type_id,
            TypeShape::Tuple(_) | TypeShape::Array(_) => {
                labels.add_compound_cell(sheet, id, name);
                continue;
            }
            TypeShape::Callable(_, _) => {
                labels.add_compound_cell(sheet, id, name);
                continue;
            }
        };
        macro_rules! try_numeric_ty {
            ($T:ty) => {
                if type_id == TypeId::of::<$T>() {
                    labels.add_cell::<$T>(id, name);
                    mark_numeric::<$T>(&mut labels, sheet, id, true);
                    continue;
                }
            };
        }
        try_numeric_ty!(i8);
        try_numeric_ty!(i16);
        try_numeric_ty!(i32);
        try_numeric_ty!(i64);
        try_numeric_ty!(i128);
        try_numeric_ty!(isize);
        try_numeric_ty!(u8);
        try_numeric_ty!(u16);
        try_numeric_ty!(u32);
        try_numeric_ty!(u64);
        try_numeric_ty!(u128);
        try_numeric_ty!(usize);

        macro_rules! try_numeric_float_ty {
            ($T:ty) => {
                if type_id == TypeId::of::<$T>() {
                    labels.add_cell::<$T>(id, name);
                    if let Some(meta) = labels.cells.get_mut(&id) {
                        meta.display = Box::new(move |sheet| {
                            sheet
                                .read::<$T>(id)
                                .map(|v| format_rounded(*v as f64))
                                .unwrap_or_else(|_| "?".to_owned())
                        });
                    }
                    mark_numeric::<$T>(&mut labels, sheet, id, false);
                    continue;
                }
            };
        }
        try_numeric_float_ty!(f32);
        try_numeric_float_ty!(f64);

        macro_rules! try_ty {
            ($T:ty) => {
                if type_id == TypeId::of::<$T>() {
                    labels.add_cell::<$T>(id, name);
                    continue;
                }
            };
        }
        try_ty!(bool);
        try_ty!(String);
        labels.add_compound_cell(sheet, id, name);
    }
    labels
}

/// Marks `id`'s `CellMeta` as numeric (and, per `is_integer`, as an integer type) and, if
/// `sheet.filter_kind(id)` is a range clamp, populates its live-range closure.
fn mark_numeric<T: std::any::Any + Clone + ToF64Display + std::fmt::Display>(
    labels: &mut Labels,
    sheet: &Sheet,
    id: CellId,
    is_integer: bool,
) {
    let Some(meta) = labels.cells.get_mut(&id) else {
        return;
    };
    meta.is_numeric = true;
    meta.is_integer = is_integer;
    meta.number_input_safe = !is_integer || std::mem::size_of::<T>() <= 4;
    if matches!(
        sheet.filter_kind(id),
        Some(adam_rs::FilterKind::Range { .. })
    ) {
        meta.exact_range = Some(Box::new(move |sheet: &Sheet| {
            sheet
                .filter_range::<T>(id)
                .map(|(lo, hi)| NumericRange {
                    min: lo.to_string(),
                    max: hi.to_string(),
                })
                .ok_or_else(|| InputError::UnsupportedEditor("range filter unavailable".into()))
        }));
        meta.range = Some(Box::new(move |sheet: &Sheet| {
            sheet
                .filter_range::<T>(id)
                .map(|(lo, hi)| (lo.to_f64_display(), hi.to_f64_display()))
                .unwrap_or((0.0, 0.0))
        }));
    }
}

/// Identifies all fourteen Rust numeric primitive types without value conversion.
fn numeric_kind<T: std::any::Any>() -> Option<NumberKind> {
    let id = TypeId::of::<T>();
    /// Dispatches concrete primitive identities without converting values.
    macro_rules! kinds {
        ($($ty:ty => $kind:expr),* $(,)?) => {
            $(if id == TypeId::of::<$ty>() { return Some($kind); })*
        };
    }

    kinds!(
        i8 => NumberKind::Signed(8), i16 => NumberKind::Signed(16),
        i32 => NumberKind::Signed(32), i64 => NumberKind::Signed(64),
        i128 => NumberKind::Signed(128), isize => NumberKind::Signed(isize::BITS),
        u8 => NumberKind::Unsigned(8), u16 => NumberKind::Unsigned(16),
        u32 => NumberKind::Unsigned(32), u64 => NumberKind::Unsigned(64),
        u128 => NumberKind::Unsigned(128), usize => NumberKind::Unsigned(usize::BITS),
        f32 => NumberKind::F32, f64 => NumberKind::F64,
    );
    None
}

/// Decodes with Rust primitive parsing and preserves lexical/overflow classification.
///
/// # Errors
/// Returns `TypeRange` for primitive integer overflow and `Lexical` for other
/// parsing failures.
///
/// - Complexity: O(input bytes) plus the concrete parser's costs.
fn decode_scalar<T>(s: &str) -> Result<T, InputError>
where
    T: std::any::Any + std::str::FromStr,
    T::Err: std::fmt::Display + std::any::Any,
{
    s.parse::<T>().map_err(|error| {
        let overflow = (&error as &dyn std::any::Any)
            .downcast_ref::<std::num::ParseIntError>()
            .is_some_and(|error| {
                matches!(
                    error.kind(),
                    std::num::IntErrorKind::PosOverflow | std::num::IntErrorKind::NegOverflow
                )
            });
        match numeric_kind::<T>().filter(|_| overflow) {
            Some(kind) => InputError::TypeRange {
                kind,
                value: s.to_owned(),
            },
            None => InputError::Lexical(error.to_string()),
        }
    })
}

/// Formats an [`Error`] as a rustc-style diagnostic when possible.
///
/// Resolves native sites through `diagnostics`, groups labels by owning source identity
/// and renders definition files followed by invocation context. Inner CEL spans use
/// their definition text, never the caller's text. Source-free labels remain visible.
/// `file_name` overrides only the anonymous `AdamParser` input's display name.
/// For legacy anonymous errors with no native site, `source` supplies the CEL text.
///
/// - Complexity: Provenance resolution plus O(n + l) source bytes and labels rendered.
///
/// # Examples
/// ```
/// let parsed = adam_lang::ParsedSheet::new();
/// let text = adam_web_ui::format_adam_error(&adam_rs::Error::InvalidId,
///     &parsed.diagnostics(), "", "input.adm2", &adam_web_ui::Renderer::plain());
/// assert_eq!(text, "invalid cell or relationship id");
/// ```
pub fn format_adam_error(
    e: &Error,
    diagnostics: &SheetDiagnostics,
    source: &str,
    file_name: &str,
    renderer: &Renderer,
) -> String {
    let located = diagnostics.locate_error(e);
    if located.is_empty()
        && e.sites().is_empty()
        && diagnostics.anonymous_source().is_some()
        && let Error::MethodFailed { error, .. } = e
        && error.downcast_ref::<SpanContext>().is_some()
    {
        return error.format_rustc_style(
            source,
            file_name,
            diagnostics.anonymous_source().unwrap().start_line(),
            renderer,
        );
    }
    format_source_labels(
        &runtime_message(e),
        &located,
        diagnostics
            .anonymous_source()
            .map(|source| (source, file_name)),
        renderer,
    )
}

/// Renders one false requirement with its owning source labels.
///
/// - Complexity: O(n + l) source and label bytes, excluding snippet rendering.
#[cfg(test)]
pub(crate) fn format_validation_issue(
    issue: &crate::build::ValidationIssue,
    diagnostics: &SheetDiagnostics,
    file_name: &str,
    renderer: &Renderer,
) -> String {
    let display_source = diagnostics
        .anonymous_source()
        .map(|source| (source, file_name));
    format_source_labels(
        &format!("{}: {}", issue.key, issue.message),
        &issue.labels,
        display_source,
        renderer,
    )
}

/// Returns the operation's message without replacing or consuming its typed error.
///
/// - Complexity: O(formatted message bytes) output space, plus the error's formatting cost.
fn runtime_message(error: &Error) -> String {
    if let Error::MethodFailed { error, .. } = error
        && error.downcast_ref::<SpanContext>().is_some()
    {
        return error
            .source()
            .map_or_else(|| error.to_string(), ToString::to_string);
    }
    error.to_string()
}

/// Formats a module diagnostic against its retained source owners.
///
/// Native labels remain visible without invented locations.
/// - Complexity: O(n + l) source and label bytes, excluding snippet rendering.
///
/// # Examples
/// ```
/// let error = adam_lang::ModuleDiagnostic {
///     message: "missing root".into(), labels: vec![], cause: None,
/// };
/// assert_eq!(adam_web_ui::format_module_diagnostic(&error,
///     &adam_web_ui::Renderer::plain()), "missing root");
/// ```
pub fn format_module_diagnostic(
    error: &adam_lang::ModuleDiagnostic,
    renderer: &Renderer,
) -> String {
    format_source_labels(&diagnostic_message(error), &error.labels, None, renderer)
}

/// Formats the convenience parser's owning diagnostic, retaining the caller's file name.
///
/// Legacy lexical failures without owning labels use the parser's original formatter.
/// This adapter borrows the error and preserves every concrete source cause.
/// - Complexity: O(h + n + l) cause depth h, source bytes n and label bytes l.
///
/// # Examples
/// ```
/// let error = adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(),
///     cel_parser::OpLookup::new()).parse_str("sheet {}").unwrap_err();
/// let text = adam_web_ui::format_parse_error(&error, "sheet {}", "file.adm2",
///     &adam_web_ui::Renderer::plain());
/// assert!(!text.is_empty());
/// ```
pub fn format_parse_error(
    error: &cel_parser::ParseError,
    source: &str,
    file_name: &str,
    renderer: &Renderer,
) -> String {
    format_parse_error_at(error, source, file_name, 1, renderer)
}

/// Formats owning parser labels or a source-free fallback at its file line origin.
///
/// Each owning label uses its own source origin, independently of `start_line`.
/// The supplied origin applies only when no owning locations exist.
/// - Precondition: `start_line` is one-based.
/// - Complexity: O(h + n + l) cause depth h, source bytes n and label bytes l.
///
/// # Examples
/// ```
/// let error = adam_lang::AdamAstParser::new().parse_str("sheet {}").unwrap_err();
/// let text = adam_web_ui::format_parse_error_at(&error, "sheet {}", "loan.rs", 100,
///     &adam_web_ui::Renderer::plain());
/// assert!(text.contains("loan.rs:100:"));
/// ```
pub fn format_parse_error_at(
    error: &cel_parser::ParseError,
    source: &str,
    file_name: &str,
    start_line: u32,
    renderer: &Renderer,
) -> String {
    debug_assert!(start_line > 0);
    let diagnostic =
        std::iter::successors(std::error::Error::source(error), |error| error.source())
            .find_map(|cause| cause.downcast_ref::<adam_lang::ModuleDiagnostic>());
    if let Some(diagnostic) = diagnostic
        && diagnostic
            .labels
            .iter()
            .any(|label| label.location.is_some())
    {
        let owner = diagnostic
            .labels
            .iter()
            .find_map(|label| label.location.as_ref().map(|location| &location.source));
        return format_source_labels(
            &diagnostic_message(diagnostic),
            &diagnostic.labels,
            owner.map(|owner| (owner, file_name)),
            renderer,
        );
    }
    error.format_rustc_style(source, file_name, start_line, renderer)
}

/// Includes the concrete innermost cause when a span context hides its message.
///
/// - Complexity: O(h + m) cause depth h and formatted message bytes m.
fn diagnostic_message(error: &adam_lang::ModuleDiagnostic) -> String {
    let mut message = error.message.clone();
    if let Some(cause) =
        std::iter::successors(std::error::Error::source(error), |error| error.source()).last()
    {
        let detail = cause.to_string();
        if !message.contains(&detail) {
            message.push_str(": ");
            message.push_str(&detail);
        }
    }
    message
}

/// Renders owning labels in first-source order, retaining span-free context.
///
/// Only `display_source`'s exact owner receives the supplied display name.
/// Each owner supplies its own line origin; spans remain relative to its text.
/// Empty labels return the message unchanged.
/// - Complexity: Expected O(n + l) time and O(n + l) space for source bytes n
///   and label bytes l, excluding the existing snippet renderer.
pub(crate) fn format_source_labels(
    message: &str,
    labels: &[adam_lang::SourceLabel],
    display_source: Option<(&adam_lang::SourceId, &str)>,
    renderer: &Renderer,
) -> String {
    let mut groups: IndexMap<&adam_lang::SourceId, Vec<SpanLabel>> = IndexMap::new();
    for label in labels {
        if let Some(location) = &label.location {
            groups.entry(&location.source).or_default().push(SpanLabel {
                span: location.span,
                label: label.label.clone(),
            });
        }
    }
    let mut result = String::new();
    for (source, spans) in groups {
        let file_name = display_source
            .filter(|(owner, _)| *owner == source)
            .map_or_else(|| source.file_name(), |(_, name)| name);
        if !result.is_empty() {
            result.push('\n');
        }
        result.push_str(&cel_parser::format_multi_span(
            message,
            &spans,
            source.text(),
            file_name,
            source.start_line(),
            renderer,
        ));
    }
    if result.is_empty() {
        result.push_str(message);
    }
    for label in labels.iter().filter(|label| label.location.is_none()) {
        result.push_str("\n= context: ");
        result.push_str(&label.label);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use adam_rs::Sheet as AdamSheet;

    /// Renders each source owner separately and keeps span-free context visible.
    #[test]
    fn labels_render_owned_files_and_native_context() {
        let mut sources = adam_lang::SourceMap::new();
        let definition = sources.insert_at("loan.rs", "a / b", 100);
        let invocation = sources.insert_at("caller.rs", "\nrelationship divide(a: a, b: b);", 200);
        let labels = vec![
            adam_lang::SourceLabel {
                location: Some(adam_lang::SourceLocation {
                    source: definition,
                    span: cel_parser::SourceSpan::new(1, 2, 1, 3),
                }),
                label: "division failed".into(),
            },
            adam_lang::SourceLabel {
                location: Some(adam_lang::SourceLocation {
                    source: invocation,
                    span: cel_parser::SourceSpan::new(2, 0, 2, 31),
                }),
                label: "component use".into(),
            },
            adam_lang::SourceLabel {
                location: None,
                label: "native definition".into(),
            },
        ];
        let rendered = format_source_labels("division by zero", &labels, None, &Renderer::plain());
        for expected in [
            "loan.rs:100:3",
            "caller.rs:201:1",
            "a / b",
            "component use",
            "native definition",
        ] {
            assert!(rendered.contains(expected), "{rendered}");
        }
        assert!(!rendered.contains('\u{1b}'));
    }

    /// Applies a fallback origin once to both primary and secondary relative spans.
    #[test]
    fn labels_render_source_free_parse_error_at() {
        let original = adam_lang::AdamAstParser::new()
            .parse_str("sheet {}")
            .unwrap_err();
        let error =
            cel_parser::ParseError::new("invalid pair", original.span()).with_secondary(vec![
                SpanLabel {
                    span: cel_parser::SourceSpan::new(2, 0, 2, 1),
                    label: "second operand".into(),
                },
            ]);
        let rendered = format_parse_error_at(
            &error,
            "sheet {}\nb",
            "fallback.rs",
            300,
            &Renderer::plain(),
        );
        assert!(rendered.contains("fallback.rs:300:"), "{rendered}");
        assert!(rendered.contains("301 | b"), "{rendered}");
        assert!(rendered.contains("second operand"), "{rendered}");
    }

    /// Uses an owning source's origin instead of adding a caller's fallback offset.
    #[test]
    fn labels_render_parse_owner_origin_without_double_offset() {
        let source = "\nsheet app { cell x: Unknown; }";
        let error =
            adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
                .parse_str_at(source, "loan.rs", 100)
                .unwrap_err();
        for rendered in [
            format_parse_error_at(&error, source, "display.rs", 900, &Renderer::plain()),
            format_parse_error(&error, source, "display.rs", &Renderer::plain()),
        ] {
            assert!(rendered.contains("display.rs:101:"), "{rendered}");
            assert!(!rendered.contains("loan.rs:"), "{rendered}");
        }
    }

    /// Applies the retained origin to a legacy runtime span without located error sites.
    #[test]
    fn labels_render_runtime_span_fallback_origin() {
        let source = "\nsheet app {}";
        let parsed =
            adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
                .parse_str_at(source, "loan.rs", 100)
                .unwrap();
        let error = Error::MethodFailed {
            error: anyhow::anyhow!("native failure")
                .context(SpanContext::new(cel_parser::SourceSpan::new(2, 6, 2, 9))),
            sites: vec![],
        };
        let rendered = format_adam_error(
            &error,
            &parsed.diagnostics(),
            source,
            "loan.rs",
            &Renderer::plain(),
        );
        assert!(rendered.contains("loan.rs:101:"), "{rendered}");
        assert!(rendered.contains("native failure"), "{rendered}");
    }

    /// Overrides only the anonymous root owner in a validation diagnostic.
    #[test]
    fn validation_display_name_preserves_imported_source_names() {
        let parsed = parse("sheet root { cell x: i32 = 0; }");
        let diagnostics = parsed.diagnostics();
        let root = diagnostics
            .anonymous_source()
            .expect("parser retains its anonymous root")
            .clone();
        let mut sources = adam_lang::SourceMap::new();
        let imported = sources.insert("component.adm2", "sheet component {}");
        let issue = crate::build::ValidationIssue {
            key: "x".to_string(),
            requirement: None,
            labels: vec![
                adam_lang::SourceLabel {
                    location: Some(adam_lang::SourceLocation {
                        source: root,
                        span: cel_parser::SourceSpan::new(1, 0, 1, 5),
                    }),
                    label: "root requirement".to_string(),
                },
                adam_lang::SourceLabel {
                    location: Some(adam_lang::SourceLocation {
                        source: imported,
                        span: cel_parser::SourceSpan::new(1, 0, 1, 5),
                    }),
                    label: "component requirement".to_string(),
                },
            ],
            message: "requirement evaluated to false".to_string(),
        };

        let rendered = format_validation_issue(&issue, &diagnostics, "s.adm2", &Renderer::plain());

        assert!(rendered.contains("s.adm2"), "{rendered}");
        assert!(rendered.contains("component.adm2"), "{rendered}");
        assert!(!rendered.contains("<input>"), "{rendered}");
    }

    /// Preserves an anonymous root's display name, exact division subspan and original cause.
    #[test]
    fn labels_render_construction_cel_error_with_original_cause() {
        let source = "sheet app { cell a: i32 = 1 + 4 / 0; }";
        let error =
            adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
                .parse_str(source)
                .unwrap_err();
        let rendered = format_parse_error(&error, source, "root.adm2", &Renderer::plain());
        assert!(rendered.contains("division by zero"), "{rendered}");
        assert!(rendered.contains("root.adm2:1:31"), "{rendered}");
        assert!(!rendered.contains("<input>"), "{rendered}");
        let cause = std::error::Error::source(&error).unwrap();
        assert!(cause.is::<adam_lang::ModuleDiagnostic>());
    }

    /// Keeps independent identical sources separate and overrides only the requested owner.
    #[test]
    fn labels_group_by_identity_and_keep_unlocated_and_empty_messages() {
        let mut sources = adam_lang::SourceMap::new();
        let a = sources.insert("same.adm2", "x");
        let b = sources.insert("same.adm2", "x");
        let labels: Vec<_> = [&a, &b]
            .into_iter()
            .map(|source| adam_lang::SourceLabel {
                location: Some(adam_lang::SourceLocation {
                    source: source.clone(),
                    span: cel_parser::SourceSpan::new(1, 0, 1, 1),
                }),
                label: "definition".into(),
            })
            .collect();
        let rendered = format_source_labels(
            "boom",
            &labels,
            Some((&a, "caller.adm2")),
            &Renderer::plain(),
        );
        assert!(rendered.contains("caller.adm2"), "{rendered}");
        assert!(rendered.contains("same.adm2"), "{rendered}");
        assert_eq!(
            format_source_labels("boom", &[], None, &Renderer::plain()),
            "boom"
        );
        let diagnostic = adam_lang::ModuleDiagnostic {
            message: "boom".into(),
            labels: vec![adam_lang::SourceLabel {
                location: None,
                label: "native".into(),
            }],
            cause: None,
        };
        assert_eq!(
            format_module_diagnostic(&diagnostic, &Renderer::plain()),
            "boom\n= context: native"
        );
    }

    /// Uses imported definition text and the failing second invocation, never caller text.
    #[test]
    fn labels_render_imported_runtime_definition_and_actual_use() {
        let mut modules = adam_lang::ModuleSet::new();
        modules
            .insert_source(
                "library".parse().unwrap(),
                "library.adm2",
                "sheet divide(a: i32, b: i32) {\nrelationship { b := 1 + 4 / a; }\n}",
            )
            .unwrap();
        modules
            .insert_source(
                "app".parse().unwrap(),
                "app.adm2",
                "use library::divide;
sheet app {
source good: i32 = 2; source bad: i32 = 0; cell first: i32; cell second: i32;
relationship divide(a: good, b: first);
relationship divide(a: bad, b: second);
}",
            )
            .unwrap();
        let compiled = adam_lang::ModuleCompiler::new(
            adam_lang::TypeRegistry::new(),
            cel_parser::OpLookup::new(),
        )
        .compile(modules)
        .unwrap();
        let mut parsed = compiled
            .instantiate_root(&"app".parse().unwrap(), "app")
            .unwrap();
        drop(compiled);
        let diagnostics = parsed.diagnostics();
        let error = parsed.propagate().unwrap_err();
        let rendered = format_adam_error(
            &error,
            &diagnostics,
            "WRONG CALLER TEXT",
            "wrong.adm2",
            &Renderer::plain(),
        );
        for expected in [
            "division by zero",
            "library.adm2:2:25",
            "app.adm2:5:1",
            "b := 1 + 4 / a",
            "b: second",
        ] {
            assert!(rendered.contains(expected), "{rendered}");
        }
        assert!(!rendered.contains("wrong.adm2"), "{rendered}");
        assert!(!rendered.contains("WRONG CALLER TEXT"), "{rendered}");
    }

    /// Renders a post-edit conditional failure using its retained imported source and use site.
    #[test]
    fn labels_render_imported_conditional_runtime_after_edit() {
        let mut modules = adam_lang::ModuleSet::new();
        modules
            .insert_source(
                "library".parse().unwrap(),
                "library.adm2",
                "sheet choose(divisor: i32) {\nconditional 1 / divisor { 0 => {} _ => {} }\n}",
            )
            .unwrap();
        modules
            .insert_source(
                "app".parse().unwrap(),
                "app.adm2",
                "use library::choose;
sheet app {
cell first: i32 = 1; cell second: i32 = 1;
relationship choose(divisor: first);
relationship choose(divisor: second);
}",
            )
            .unwrap();
        let compiled = adam_lang::ModuleCompiler::new(
            adam_lang::TypeRegistry::new(),
            cel_parser::OpLookup::new(),
        )
        .compile(modules)
        .unwrap();
        let mut parsed = compiled
            .instantiate_root(&"app".parse().unwrap(), "app")
            .unwrap();
        drop(compiled);
        parsed.propagate().unwrap();
        let second = parsed.cell_names["second"].0;
        let diagnostics = parsed.diagnostics();
        parsed.write(second, 0i32).unwrap();
        let error = parsed.propagate().unwrap_err();
        let rendered = format_adam_error(
            &error,
            &diagnostics,
            "WRONG TEXT",
            "wrong.adm2",
            &Renderer::plain(),
        );
        for expected in [
            "division by zero",
            "library.adm2:2:13",
            "app.adm2:5:1",
            "conditional 1 / divisor",
            "divisor: second",
        ] {
            assert!(rendered.contains(expected), "{rendered}");
        }
        for excluded in ["wrong.adm2", "WRONG TEXT", "divisor: first", "app.adm2:4:1"] {
            assert!(!rendered.contains(excluded), "{rendered}");
        }
    }

    /// Parses `src` into a `ParsedSheet` via the standard adam-lang pipeline, for tests that
    /// need a real (rather than hand-built) span table to resolve `Error` sites against.
    ///
    /// - Complexity: parser/type-checker and sheet-construction work for the supplied source.
    fn parse(src: &str) -> adam_lang::ParsedSheet {
        use adam_lang::{AdamParser, TypeRegistry};
        use cel_parser::OpLookup;
        AdamParser::new(TypeRegistry::new(), OpLookup::new())
            .parse_str(src)
            .unwrap()
    }

    #[test]
    /// Errors without source sites fall back to their display message.
    fn format_adam_error_invalid_id_falls_back_to_display() {
        let parsed = parse("sheet s { cell a: i32 = 0; }");
        let diagnostics = parsed.diagnostics();
        let msg = format_adam_error(
            &Error::InvalidId,
            &diagnostics,
            "sheet s { cell a: i32 = 0; }",
            "test.adm2",
            &Renderer::styled(),
        );
        assert_eq!(msg, "invalid cell or relationship id");
    }

    #[test]
    /// Located method failures render source caret diagnostics.
    fn format_adam_error_method_failed_renders_caret_diagnostic() {
        use cel_parser::{SourceSpan, SpanContext};

        let parsed = parse("sheet s { cell a: i32 = 0; }");
        let source = "1i32 / 0i32";
        let span = SourceSpan::new(1, 0, 1, 11);
        let inner = anyhow::anyhow!("division by zero").context(SpanContext::new(span));
        let err = Error::MethodFailed {
            error: inner,
            sites: vec![],
        };
        let diagnostics = parsed.diagnostics();

        let msg = format_adam_error(&err, &diagnostics, source, "test.adm2", &Renderer::styled());

        assert!(msg.contains("division by zero"), "{msg}");
        assert!(msg.contains(source), "{msg}");
    }

    #[test]
    /// Plain error rendering omits terminal escape sequences.
    fn format_adam_error_plain_renderer_has_no_ansi_escape_codes() {
        use cel_parser::{SourceSpan, SpanContext};

        let parsed = parse("sheet s { cell a: i32 = 0; }");
        let source = "1i32 / 0i32";
        let span = SourceSpan::new(1, 0, 1, 11);
        let inner = anyhow::anyhow!("division by zero").context(SpanContext::new(span));
        let err = Error::MethodFailed {
            error: inner,
            sites: vec![],
        };
        let diagnostics = parsed.diagnostics();

        let msg = format_adam_error(&err, &diagnostics, source, "test.adm2", &Renderer::plain());

        assert!(msg.contains("division by zero"), "{msg}");
        assert!(
            !msg.contains('\u{1b}'),
            "expected no ANSI escapes, got: {msg}"
        );
    }

    #[test]
    /// A method failure without span context still renders its available located span.
    fn format_adam_error_method_failed_falls_back_to_a_single_located_span_without_a_span_context()
    {
        use adam_rs::ErrorSite;

        let source =
            "sheet s {\n    cell a: i32;\n    relationship {\n        a := 1i32;\n    }\n}";
        let parsed = parse(source);
        let &(rel_id, idx) = parsed.method_spans.keys().next().expect("one relationship");

        let err = Error::MethodFailed {
            error: anyhow::anyhow!("boom"),
            sites: vec![ErrorSite::Method(rel_id, idx)],
        };
        let diagnostics = parsed.diagnostics();

        let msg = format_adam_error(&err, &diagnostics, source, "test.adm2", &Renderer::plain());

        assert!(msg.contains("boom"), "{msg}");
        assert!(msg.contains("a := 1i32;"), "{msg}");
    }

    #[test]
    /// Cycle errors render all supplied binding spans.
    fn format_adam_error_cycle_renders_a_multi_span_backtrace() {
        use adam_lang::{AdamParser, TypeRegistry};
        use cel_parser::OpLookup;
        let src = "sheet s { cell x: i32 = 0; cell y: i32 = 0; relationship { x := y + 1i32; } relationship { y := x + 1i32; } }";
        let mut parser = AdamParser::new(TypeRegistry::new(), OpLookup::new());
        let mut parsed = parser.parse_str(src).unwrap();
        let diagnostics = parsed.diagnostics();
        let err = parsed.propagate().unwrap_err();
        let msg = format_adam_error(&err, &diagnostics, src, "t.adm2", &Renderer::plain());
        assert!(msg.contains("cycle"), "{msg}");
        // both relationship bindings referenced
        assert!(msg.contains("x :=") && msg.contains("y :="), "{msg}");
    }

    /// Renders the same diagnostic after dropping its failed model.
    #[test]
    fn format_adam_error_survives_dropping_the_model() {
        let source = "sheet s { cell x: i32 = 0; cell y: i32; relationship { y := 10i32 / x; } }";
        let mut parsed = parse(source);
        let diagnostics = parsed.diagnostics();
        let error = parsed.propagate().unwrap_err();
        let render_before_model_drop =
            format_adam_error(&error, &diagnostics, source, "s.adm2", &Renderer::plain());

        drop(parsed);

        let render_after_model_drop =
            format_adam_error(&error, &diagnostics, source, "s.adm2", &Renderer::plain());
        assert_eq!(render_after_model_drop, render_before_model_drop);
        assert!(render_after_model_drop.contains("division by zero"));
    }

    #[test]
    /// Rounded numeric display removes redundant decimal zeros and points.
    fn format_rounded_trims_trailing_zeros_and_point() {
        assert_eq!(format_rounded(86.666666666667), "86.67");
        assert_eq!(format_rounded(300.0), "300");
        assert_eq!(format_rounded(2.5), "2.5");
        assert_eq!(format_rounded(0.0), "0");
    }

    #[test]
    /// Rounded zero has no misleading negative sign.
    fn format_rounded_negative_zero_has_no_minus_sign() {
        assert_eq!(format_rounded(-0.0), "0");
        assert_eq!(format_rounded(-0.001), "0");
    }

    #[test]
    /// Floating-point metadata selects numeric but not integer controls.
    fn labels_from_cell_names_marks_float_cells_as_numeric_but_not_integer() {
        let mut sheet = AdamSheet::new();
        let a = sheet.add_cell(2.0_f64);

        let mut cell_names = IndexMap::new();
        cell_names.insert("a".to_string(), (a, TypeShape::Named(TypeId::of::<f64>())));

        let labels = labels_from_cell_names(&sheet, &cell_names);

        assert!(labels.cells[&a].is_numeric);
        assert!(!labels.cells[&a].is_integer);
    }

    #[test]
    /// Floating-point metadata displays rounded decimal values.
    fn labels_from_cell_names_rounds_float_display_to_two_decimals() {
        let mut sheet = AdamSheet::new();
        let a = sheet.add_cell(86.666666666667_f64);

        let mut cell_names = IndexMap::new();
        cell_names.insert("a".to_string(), (a, TypeShape::Named(TypeId::of::<f64>())));

        let labels = labels_from_cell_names(&sheet, &cell_names);

        assert_eq!((labels.cells[&a].display)(&sheet), "86.67");
    }

    #[test]
    /// Supported scalar types receive display/write metadata.
    fn labels_from_cell_names_builds_entries_for_supported_types() {
        let mut sheet = AdamSheet::new();
        let a = sheet.add_cell(2.0_f64);
        let b = sheet.add_cell(3_i32);
        let c = sheet.add_cell(true);
        let d = sheet.add_cell("hi".to_string());

        let mut cell_names = IndexMap::new();
        cell_names.insert("a".to_string(), (a, TypeShape::Named(TypeId::of::<f64>())));
        cell_names.insert("b".to_string(), (b, TypeShape::Named(TypeId::of::<i32>())));
        cell_names.insert("c".to_string(), (c, TypeShape::Named(TypeId::of::<bool>())));
        cell_names.insert(
            "d".to_string(),
            (d, TypeShape::Named(TypeId::of::<String>())),
        );

        let labels = labels_from_cell_names(&sheet, &cell_names);

        assert_eq!(labels.cells.len(), 4);
        assert_eq!((labels.cells[&a].display)(&sheet), "2");
        assert_eq!((labels.cells[&b].display)(&sheet), "3");
        assert_eq!((labels.cells[&c].display)(&sheet), "true");
        assert_eq!((labels.cells[&d].display)(&sheet), "hi");
        assert!(!labels.cells[&a].is_bool);
        assert!(!labels.cells[&b].is_bool);
        assert!(labels.cells[&c].is_bool);
        assert!(!labels.cells[&d].is_bool);
    }

    #[test]
    /// Tuple cells receive compound display metadata.
    fn labels_from_cell_names_includes_tuple_typed_cells() {
        let sheet = tuple_sheet();
        let pair = sheet.cell_names["pair"].0;

        let mut cell_names = IndexMap::new();
        cell_names.insert(
            "pair".to_string(),
            (
                pair,
                TypeShape::Tuple(vec![
                    TypeShape::Named(TypeId::of::<i32>()),
                    TypeShape::Named(TypeId::of::<f64>()),
                ]),
            ),
        );

        let labels = labels_from_cell_names(&sheet, &cell_names);

        assert_eq!(labels.cells.len(), 1);
        assert_eq!((labels.cells[&pair].display)(&sheet), "(3, 4.5)");
        assert!(!labels.cells[&pair].is_bool);
    }

    /// Compound labels display nested tuples, arrays, empty arrays, and source unit.
    #[test]
    fn labels_display_compound_values_and_reject_edits() {
        let mut sheet =
            adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
                .parse_str(
                    "sheet s {
                        cell xs: [(i32, bool)] = [(3, true), (4, false)];
                        cell empty: [i32];
                        cell nested: ([(i32, bool)], [i32]) = ([(7, true)], []: [i32]);
                        cell unit: ();
                        cell scalar: i32 = 5;
                    }",
                )
                .unwrap();
        let labels = labels_from_cell_names(&sheet, &sheet.cell_names);
        assert_eq!(labels.cells.len(), 5);
        for (name, expected) in [
            ("xs", "[(3, true), (4, false)]"),
            ("empty", "[]"),
            ("nested", "([(7, true)], [])"),
            ("unit", "()"),
        ] {
            let meta = &labels.cells[&sheet.cell_names[name].0];
            assert_eq!((meta.display)(&sheet), expected);
            assert!(!meta.is_bool && !meta.is_numeric && !meta.is_integer);
            let error = (meta.prepare)("[]").err().unwrap();
            assert!(error.to_string().contains("not yet supported"));
            assert_eq!((meta.display)(&sheet), expected);
        }
        let scalar = &labels.cells[&sheet.cell_names["scalar"].0];
        assert_eq!((scalar.display)(&sheet), "5");
        let scalar_id = sheet.cell_names["scalar"].0;
        (scalar.prepare)("9")
            .unwrap()
            .apply(&mut sheet, scalar_id)
            .unwrap();
        assert_eq!((scalar.display)(&sheet), "9");
        let id = sheet.cell_names["empty"].0;
        sheet
            .write_compound::<cel_runtime::ArrayOf<cel_runtime::Leaf<i32>>>(
                id,
                cel_runtime::Array::from_vec(vec![1, 2]),
            )
            .unwrap();
        assert_eq!((labels.cells[&id].display)(&sheet), "[1, 2]");
    }

    #[test]
    /// Metadata preserves declaration-ordered cell names.
    fn labels_from_cell_names_preserves_declaration_order() {
        let mut sheet = AdamSheet::new();
        let z = sheet.add_cell(1_i32);
        let a = sheet.add_cell(2_i32);

        let mut cell_names = IndexMap::new();
        cell_names.insert("z".to_string(), (z, TypeShape::Named(TypeId::of::<i32>())));
        cell_names.insert("a".to_string(), (a, TypeShape::Named(TypeId::of::<i32>())));

        let labels = labels_from_cell_names(&sheet, &cell_names);
        let ids: Vec<_> = labels.cells.keys().copied().collect();
        assert_eq!(ids, vec![z, a]);
    }

    #[test]
    /// Unfiltered numeric cells have numeric classification without slider bounds.
    fn labels_from_cell_names_marks_numeric_cells_and_leaves_range_none_without_a_filter() {
        let mut sheet = AdamSheet::new();
        let a = sheet.add_cell(3_i32);
        let b = sheet.add_cell(true);

        let mut cell_names = IndexMap::new();
        cell_names.insert("a".to_string(), (a, TypeShape::Named(TypeId::of::<i32>())));
        cell_names.insert("b".to_string(), (b, TypeShape::Named(TypeId::of::<bool>())));

        let labels = labels_from_cell_names(&sheet, &cell_names);

        assert!(labels.cells[&a].is_numeric);
        assert!(labels.cells[&a].is_integer);
        assert!(labels.cells[&a].range.is_none());
        assert!(!labels.cells[&b].is_numeric);
    }

    #[test]
    /// Range-filtered numeric cells expose their current slider bounds.
    fn labels_from_cell_names_populates_range_for_a_range_filtered_cell() {
        use adam_rs::Filter;
        use std::any::Any;

        let mut sheet = AdamSheet::new();
        let a = sheet.add_cell(50_i32);
        let filter = Filter::range(
            TypeId::of::<i32>(),
            vec![],
            vec![],
            |value, _args| Ok(Box::new(*value.downcast_ref::<i32>().unwrap()) as Box<dyn Any>),
            |_args| {
                Some((
                    Box::new(0i32) as Box<dyn Any>,
                    Box::new(100i32) as Box<dyn Any>,
                ))
            },
        );
        sheet.add_filter(a, filter).unwrap();

        let mut cell_names = IndexMap::new();
        cell_names.insert("a".to_string(), (a, TypeShape::Named(TypeId::of::<i32>())));

        let labels = labels_from_cell_names(&sheet, &cell_names);

        let range_fn = labels.cells[&a].range.as_ref().expect("range populated");
        assert_eq!(range_fn(&sheet), (0.0, 100.0));
    }

    /// Builds one floating-point cell with generic display/write metadata.
    fn sheet_with_one_cell() -> (AdamSheet, Labels) {
        let mut sheet = AdamSheet::new();
        let mut labels = Labels::new();
        let a = sheet.add_cell(2.0_f64);
        labels.add_cell::<f64>(a, "a");
        (sheet, labels)
    }

    #[test]
    /// Generic display callbacks format the registered cell's value.
    fn display_closure_returns_value_string() {
        let (sheet, labels) = sheet_with_one_cell();
        let a_id = *labels.cells.keys().next().unwrap();
        let display = &labels.cells[&a_id].display;
        assert_eq!(display(&sheet), "2");
    }

    #[test]
    /// Generic write callbacks parse and update the registered cell.
    fn prepared_write_parses_and_writes() {
        let (mut sheet, labels) = sheet_with_one_cell();
        let a_id = *labels.cells.keys().next().unwrap();
        assert!(
            (labels.cells[&a_id].prepare)("5.0")
                .unwrap()
                .apply(&mut sheet, a_id)
                .is_ok()
        );
        let display = &labels.cells[&a_id].display;
        assert_eq!(display(&sheet), "5");
    }

    #[test]
    /// Compound metadata displays the tuple's canonical debug representation.
    fn add_tuple_cell_display_returns_rust_debug_formatted_string() {
        let sheet = tuple_sheet();
        let cell_id = sheet.cell_names["pair"].0;
        let mut labels = Labels::new();
        labels.add_compound_cell(&sheet, cell_id, "pair");
        let meta = labels.cells.get(&cell_id).unwrap();
        assert_eq!((meta.display)(&sheet), "(3, 4.5)");
    }

    #[test]
    /// Unsupported compound edits return an error without changing the stored value.
    fn add_tuple_cell_prepare_always_errs_without_mutating_the_sheet() {
        let sheet = tuple_sheet();
        let cell_id = sheet.cell_names["pair"].0;
        let mut labels = Labels::new();
        labels.add_compound_cell(&sheet, cell_id, "pair");
        let meta = labels.cells.get(&cell_id).unwrap();
        let before = adam_lang::debug_compound_cell(&sheet, cell_id).unwrap();
        let result = (meta.prepare)("(1, 2.0)");
        assert!(result.is_err());
        let after = adam_lang::debug_compound_cell(&sheet, cell_id).unwrap();
        assert_eq!(before, after);
    }

    /// Builds real canonical tuple storage for host-display boundary contracts.
    fn tuple_sheet() -> adam_lang::ParsedSheet {
        adam_lang::AdamParser::new(adam_lang::TypeRegistry::new(), cel_parser::OpLookup::new())
            .parse_str("sheet s { cell pair: (i32, f64) = (3, 4.5); }")
            .unwrap()
    }

    /// A missing compound formatting capability stays visible without enabling edits.
    #[test]
    fn compound_label_reports_unavailable_storage_without_panicking() {
        let mut sheet = AdamSheet::new();
        let id = sheet.add_cell(7i32);
        let mut labels = Labels::new();
        labels.add_compound_cell(&sheet, id, "unavailable");
        let meta = &labels.cells[&id];
        assert_eq!((meta.display)(&sheet), "?");
        assert!((meta.prepare)("9").is_err());
        assert_eq!(*sheet.read::<i32>(id).unwrap(), 7);
    }
}
