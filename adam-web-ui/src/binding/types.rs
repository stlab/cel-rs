//! Defines canonical transactions, immutable publication, and typed host outcomes.
//!
//! Match [`HostOutcome`] at the application boundary; document journals belong to hosts.

use crate::input::{InputError, NumberKind, NumericRange};
use crate::{BuildError, BuiltSheet, RuntimeFailure, ValidationIssue};
use std::any::TypeId;
use std::rc::Rc;

/// Constructs an initialized schema for an explicit new installation or playback.
///
/// The factory must reproduce initial values, relationships, keys, and codecs.
///
/// # Examples
/// ```
/// let factory: adam_web_ui::binding::ModelFactory =
///     std::rc::Rc::new(|| adam_web_ui::build_sheet("sheet s {}", "s.adm2"));
/// assert!(factory().is_ok());
/// ```
pub type ModelFactory = Rc<dyn Fn() -> Result<BuiltSheet, BuildError>>;

/// Addresses an input by stable schema key and exact canonical scalar text.
///
/// # Examples
/// ```
/// let edit = adam_web_ui::binding::CellEdit { key: "count".into(), canonical: "20".into() };
/// assert_eq!(edit.canonical, "20");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellEdit {
    /// Stable host-schema name, never a persisted runtime ID.
    pub key: String,
    /// Exact scalar text: an aspiration in a transaction, effective in a recording.
    pub canonical: String,
}

/// Identifies feedback-loop policy without changing transaction acceptance.
///
/// # Examples
/// ```
/// use adam_web_ui::binding::UpdateOrigin;
/// assert_ne!(UpdateOrigin::User, UpdateOrigin::Playback);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOrigin {
    /// An application user's edit.
    User,
    /// A replayed recording, not a new user recording event.
    Playback,
    /// An explicit host recovery operation.
    Recovery,
}

/// Selects optional checkpoint history for one installation.
///
/// # Examples
/// ```
/// assert!(!adam_web_ui::binding::SheetOptions::default().history);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetOptions {
    /// Retains checkpoints for undo and redo when true.
    pub history: bool,
}

/// Identifies checkpoint navigation without recording another write.
///
/// # Examples
/// ```
/// use adam_web_ui::binding::HistoryDirection;
/// assert_ne!(HistoryDirection::Undo, HistoryDirection::Redo);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryDirection {
    /// Restores the preceding checkpoint.
    Undo,
    /// Restores the following checkpoint.
    Redo,
}

/// Describes a published state transition independently of its recorder outcome.
///
/// # Examples
/// ```
/// use adam_web_ui::binding::ModelChange;
/// assert!(matches!(ModelChange::Installed, ModelChange::Installed));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelChange {
    /// Publishes ordered input groups that successfully propagated.
    Committed {
        /// Preserves actual transaction boundaries and edit order.
        transactions: Vec<Vec<CellEdit>>,
        /// Identifies the source of the writes.
        origin: UpdateOrigin,
    },
    /// Restores history without committing writes.
    Navigated(HistoryDirection),
    /// Installs a separate model and invalidates prior bindings.
    Installed,
    /// Publishes an uncommitted gesture preview.
    Preview,
    /// Restores the state preceding a cancelled gesture.
    GestureCancelled,
}

/// Publishes interaction state without treating derived cells as disabled.
///
/// # Examples
/// ```
/// let flags = adam_web_ui::binding::CellFlags::default();
/// assert!(!flags.disabled);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellFlags {
    /// Forced or disconnected from relevant results.
    pub disabled: bool,
    /// Explicit output that cannot accept edits.
    pub readonly: bool,
    /// Contributes to an output, requirement, or selector, or no outputs restrict relevance.
    pub relevant: bool,
    /// Satisfies all requirements relevant to this cell, independently of writability.
    pub requirements_valid: bool,
    /// Has a filter diagnostic, or contributes to a filter failure.
    pub invalid: bool,
    /// Has no alternative relationship direction.
    pub forced: bool,
}

/// Publishes one accepted effective value and its editor capabilities.
///
/// Supported scalars use exact codec text, independently of Inspector rounding.
/// Unsupported named cells remain visible as display text; a missing codec is a
/// capability (`codec_supported`), not a validation issue, and never sets `invalid`.
///
/// # Examples
/// See [`super::SheetOwner::views`] for reading shared immutable views.
#[derive(Debug, PartialEq)]
pub struct CellView {
    /// Stable host-schema key.
    pub key: String,
    /// Exact effective scalar encoding, or compound display text.
    pub text: String,
    /// Source classification of the last accepted propagation.
    pub is_source: bool,
    /// Interaction and diagnostic state.
    pub flags: CellFlags,
    /// Concrete primitive type for numeric editors.
    pub number_kind: Option<NumberKind>,
    /// Selects the Boolean editor without inferring type from displayed text.
    pub is_bool: bool,
    /// Distinguishes editable scalar text from unsupported compound display text.
    pub codec_supported: bool,
    /// Exact current filter endpoints, when a range filter exists.
    pub range: Option<NumericRange>,
    /// Nonfatal requirement and filter diagnostics with authored source labels.
    pub issues: Vec<ValidationIssue>,
}

/// Retains an independently owned failure to encode or describe a publication.
///
/// # Examples
/// ```
/// use adam_web_ui::{binding::PublicationError, input::InputError};
/// let error = PublicationError::Input(InputError::Lexical("invalid value".into()));
/// assert!(matches!(error, PublicationError::Input(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublicationError {
    /// An exact-value or numeric-range capability failed.
    Input(InputError),
    /// A named cell has no publication metadata.
    UnsupportedCodec(String),
}

/// Distinguishes key, editor, capability, publication, and owner-lifetime failures.
///
/// # Examples
/// ```
/// use adam_web_ui::binding::BindingError;
/// assert!(matches!(BindingError::UnknownKey("x".into()), BindingError::UnknownKey(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingError {
    /// No cell has this schema key.
    UnknownKey(String),
    /// The registered cell type differs from the requested action argument.
    TypeMismatch {
        /// Stable schema key.
        key: String,
        /// Requested argument type.
        expected: TypeId,
        /// Registered cell type.
        actual: TypeId,
    },
    /// The editor cannot write this cell, including explicit outputs.
    IncompatibleEditor(String),
    /// The cell has no exact scalar codec.
    UnsupportedCodec(String),
    /// A mutating or publication failure permanently retired the instance.
    RetiredInstance,
    /// No usable model is available.
    Unavailable,
    /// Publication failed after checkpoint restoration, retiring the model without recovery.
    Publication(PublicationError),
    /// Another transaction currently owns the candidate.
    ReentrantMutation,
    /// Another gesture owns previews, or an unrelated edit attempted to join it.
    GestureInProgress,
}

impl std::fmt::Display for BindingError {
    /// Formats the structured failure for a human-readable diagnostic.
    ///
    /// - Complexity: O(message bytes).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownKey(key) => write!(f, "unknown cell key `{key}`"),
            Self::TypeMismatch {
                key,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "type mismatch for `{key}`: expected {expected:?}, found {actual:?}"
                )
            }
            Self::IncompatibleEditor(key) => write!(f, "incompatible editor for `{key}`"),
            Self::UnsupportedCodec(key) => write!(f, "unsupported scalar codec for `{key}`"),
            Self::RetiredInstance => f.write_str("model instance is permanently retired"),
            Self::Unavailable => f.write_str("model is unavailable"),
            Self::Publication(error) => write!(f, "model publication failed: {error:?}"),
            Self::ReentrantMutation => f.write_str("model transaction is already in progress"),
            Self::GestureInProgress => f.write_str("another gesture owns the model interaction"),
        }
    }
}

impl std::error::Error for BindingError {}

/// Reports input, capability, availability, or mutating failures.
///
/// # Examples
/// ```
/// use adam_web_ui::binding::{HostRejection, BindingError};
/// let rejected = HostRejection::Binding(BindingError::Unavailable);
/// assert!(matches!(rejected, HostRejection::Binding(_)));
/// ```
#[derive(Debug)]
pub enum HostRejection {
    /// Conversion or publication could not encode a value.
    Input(InputError),
    /// A key, editor, codec, or owner-state check rejected the group.
    Binding(BindingError),
    /// A mutating write failed; its candidate was discarded without propagation.
    Mutation(RuntimeFailure),
}

impl From<PublicationError> for HostRejection {
    /// Preserves the publication diagnostic in its corresponding host outcome category.
    fn from(error: PublicationError) -> Self {
        match error {
            PublicationError::Input(error) => Self::Input(error),
            PublicationError::UnsupportedCodec(key) => {
                Self::Binding(BindingError::UnsupportedCodec(key))
            }
        }
    }
}

/// Returns every transaction outcome to the host without choosing recovery.
///
/// # Examples
/// ```
/// let outcome = adam_web_ui::binding::HostOutcome::Accepted;
/// assert!(matches!(outcome, adam_web_ui::binding::HostOutcome::Accepted));
/// ```
#[derive(Debug)]
pub enum HostOutcome {
    /// Commits the input group and coherently publishes its effective views.
    Accepted,
    /// Accepts the transaction and publication but stops a failed recorder.
    RecordingFailed(super::CaptureError),
    /// Rejects conversion before mutation, or reports a discarded mutating failure.
    Rejected(HostRejection),
    /// Permanently retires the model; reconstruction and retry are forbidden.
    Fatal(RuntimeFailure),
}
