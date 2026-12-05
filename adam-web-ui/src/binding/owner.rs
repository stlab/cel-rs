//! Owns one model and publishes immutable cell views.
//!
//! Build a model once, pass it to [`SheetOwner`], and optionally retain checkpoints.
//! Hosts own persistence; mutating errors discard the model without reconstruction.

use super::history::SheetHistory;
use super::types::*;
use super::{CaptureError, PlaybackError, Recording, recording};
use crate::{BuildError, BuiltSheet, Labels, PreparedWrite, RuntimeFailure, ValidationIssue};
use adam_lang::ParsedSheet;
use adam_rs::{CellId, Error, SheetCheckpoint};
use std::{collections::HashSet, rc::Rc};

/// Owns a live model or permanently retires it after a mutating failure.
enum ModelState {
    /// Contains the model available for inspection and editing.
    Live(Box<BuiltSheet>),
    /// Forbids further model access.
    Retired,
}

/// Owns the starting state and actual ordered preview groups for one key.
struct Gesture {
    key: String,
    start: SheetCheckpoint,
    transactions: Vec<Vec<CellEdit>>,
}

/// Transfers one committed interaction and its recorder outcome to reactive hosts.
pub(super) struct GestureCommit {
    pub transactions: Vec<Vec<CellEdit>>,
    pub outcome: HostOutcome,
}

/// Owns one event-loop-confined model, optional history, and immutable publication.
///
/// Conversion errors preserve the model and redo. Mutating errors discard the
/// model; retained views are the last successful publication, not live inspection.
/// A pending gesture admits only its key's bound user submissions; previews
/// publish immediately but enter history and recording only at commit.
///
/// # Examples
/// ```
/// use adam_web_ui::{binding::*, build_sheet};
/// let mut owner = SheetOwner::new(
///     build_sheet("sheet s { cell count: i32 = 1; }", "s.adm2").unwrap(),
///     SheetOptions { history: true }).unwrap();
/// let edit = CellEdit { key: "count".into(), canonical: "2".into() };
/// assert!(matches!(owner.apply(&[edit], UpdateOrigin::User), HostOutcome::Accepted));
/// assert!(owner.undo().unwrap());
/// assert_eq!(owner.views()[0].text, "1");
/// ```
pub struct SheetOwner {
    model: ModelState,
    history: Option<SheetHistory>,
    views: Vec<Rc<CellView>>,
    recording_results: Option<(String, Vec<String>)>,
    recordings: Vec<Rc<Recording>>,
    gesture: Option<Gesture>,
}

impl SheetOwner {
    /// Starts installation history at the current state and discards prior gesture ownership.
    ///
    /// - Complexity: Checkpoint cost plus destruction of prior checkpoints.
    pub(super) fn begin_installation(&mut self) {
        let pending_gesture = self.gesture.take().is_some();
        if self
            .history
            .as_ref()
            .is_some_and(|history| pending_gesture || history.can_undo() || history.can_redo())
            && let ModelState::Live(built) = &self.model
        {
            self.history = Some(SheetHistory::new(&built.parsed));
        }
    }

    /// Publishes an initialized model, including false requirements and filter diagnostics.
    ///
    /// # Errors
    /// Returns a publication error when a capability cannot read the model.
    ///
    /// - Complexity: Publication cost plus checkpoint cost when history is enabled.
    ///
    /// # Examples
    /// See [`SheetOwner`].
    pub fn new(built: BuiltSheet, options: SheetOptions) -> Result<Self, BuildError> {
        let views = publish(&built, &[])
            .map_err(|error| BuildError::Publication(Box::new(error.into())))?;
        let history = options.history.then(|| SheetHistory::new(&built.parsed));
        Ok(Self {
            model: ModelState::Live(Box::new(built)),
            history,
            views,
            recording_results: None,
            recordings: Vec::new(),
            gesture: None,
        })
    }

    /// Parses all edits before mutation, writes in order, and propagates once.
    ///
    /// Empty groups are accepted no-ops. False requirements and filter diagnostics
    /// publish successfully. Only user commits enter an enabled recorder.
    /// Conversion rejection preserves views, inspection, and redo; any mutating
    /// or subsequent publication error retires and discards the model.
    /// Recorder failure retains the commit and stops recording.
    ///
    /// - Complexity: Edit conversion, propagation, publication, optional checkpoint
    ///   and capture costs.
    ///
    /// # Examples
    /// See [`SheetOwner`].
    pub fn apply(&mut self, edits: &[CellEdit], origin: UpdateOrigin) -> HostOutcome {
        self.apply_from(edits, origin, None)
    }

    /// Submits one key's user aspiration, previewing when that key owns a gesture.
    ///
    /// Rejections and retirement follow [`Self::apply`]. An unrelated active
    /// gesture rejects the submission before mutation.
    ///
    /// - Complexity: Transaction costs plus key bytes and retained preview text.
    ///
    /// # Examples
    /// See [`SheetOwner`]; after `owner.begin_gesture("count")?`,
    /// `owner.submit("count", "2".into())` previews without recording history.
    pub fn submit(&mut self, key: &str, canonical: String) -> HostOutcome {
        self.apply_from(
            &[CellEdit {
                key: key.into(),
                canonical,
            }],
            UpdateOrigin::User,
            Some(key),
        )
    }

    /// Applies a bound preview only when its key owns the active gesture.
    ///
    /// - Complexity: Transaction costs plus owned edit bytes for accepted previews.
    pub(super) fn apply_from(
        &mut self,
        edits: &[CellEdit],
        origin: UpdateOrigin,
        key: Option<&str>,
    ) -> HostOutcome {
        let ModelState::Live(built) = &self.model else {
            return HostOutcome::Rejected(HostRejection::Binding(BindingError::RetiredInstance));
        };
        if edits.is_empty() {
            return HostOutcome::Accepted;
        }
        if self.gesture.as_ref().is_some_and(|gesture| {
            key != Some(gesture.key.as_str())
                || origin != UpdateOrigin::User
                || edits.iter().any(|edit| edit.key != gesture.key)
        }) {
            return HostOutcome::Rejected(HostRejection::Binding(BindingError::GestureInProgress));
        }
        let prepared = match prepare(built, edits) {
            Ok(prepared) => prepared,
            Err(error) => return HostOutcome::Rejected(error),
        };
        let ModelState::Live(mut built) = std::mem::replace(&mut self.model, ModelState::Retired)
        else {
            unreachable!("preparation requires a live model");
        };
        // Every conversion succeeded before the first ordered write.
        for (id, write) in prepared {
            if let Err(error) = write.apply(&mut built.parsed, id) {
                return HostOutcome::Rejected(HostRejection::Mutation(runtime_failure(
                    *built, error,
                )));
            }
        }
        if let Err(error) = built.parsed.propagate() {
            return HostOutcome::Fatal(runtime_failure(*built, error));
        }
        built.parsed.clear_changed();
        let views = match publish(&built, &self.views) {
            Ok(views) => views,
            Err(error) => return HostOutcome::Rejected(error.into()),
        };
        if self.gesture.is_none()
            && let Some(history) = &mut self.history
        {
            history.record(&built.parsed);
        }
        self.views = views;
        self.model = ModelState::Live(built);
        if let Some(gesture) = &mut self.gesture {
            gesture.transactions.push(edits.to_vec());
            return HostOutcome::Accepted;
        }
        self.record_accepted(origin)
    }

    /// Captures one starting state for a key without changing history or redo.
    ///
    /// # Errors
    /// Returns key/capability, retired-instance, or overlapping-gesture errors.
    ///
    /// - Complexity: Key lookup and checkpoint costs.
    ///
    /// # Examples
    /// See [`SheetOwner`]; call `owner.begin_gesture("count")` before bound previews.
    pub fn begin_gesture(&mut self, key: &str) -> Result<(), BindingError> {
        let ModelState::Live(built) = &self.model else {
            return Err(BindingError::RetiredInstance);
        };
        if self.gesture.is_some() {
            return Err(BindingError::GestureInProgress);
        }
        let view = self
            .views
            .iter()
            .find(|view| view.key == key)
            .ok_or_else(|| BindingError::UnknownKey(key.into()))?;
        if view.flags.readonly {
            return Err(BindingError::IncompatibleEditor(key.into()));
        }
        if !view.codec_supported {
            return Err(BindingError::UnsupportedCodec(key.into()));
        }
        self.gesture = Some(Gesture {
            key: key.into(),
            start: built.parsed.checkpoint(),
            transactions: Vec::new(),
        });
        Ok(())
    }

    /// Reports whether a live interaction owns previews.
    pub(super) fn has_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Commits the originating key's previews as one history and recorder action.
    ///
    /// Returns `None` when no preview was accepted, otherwise the commit's outcome.
    /// `RecordingFailed` retains the model and history commit and stops recording;
    /// callers must report its diagnostic without retrying the accepted gesture.
    ///
    /// # Errors
    /// Returns retired-instance or wrong-owner errors without restoring a failed model.
    ///
    /// - Complexity: Checkpoint, capture, and retained transaction destruction costs.
    ///
    /// # Examples
    /// See [`Self::begin_gesture`]; `owner.commit_gesture("count")` ends the interaction.
    pub fn commit_gesture(&mut self, key: &str) -> Result<Option<HostOutcome>, BindingError> {
        self.finish_gesture(key)
            .map(|result| result.map(|commit| commit.outcome))
    }

    /// Transfers committed groups and recorder outcome to the host notification boundary.
    ///
    /// - Complexity: Checkpoint and capture costs.
    pub(super) fn finish_gesture(
        &mut self,
        key: &str,
    ) -> Result<Option<GestureCommit>, BindingError> {
        self.inspect(|_, _| ())?;
        if self
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.key != key)
        {
            return Err(BindingError::GestureInProgress);
        }
        let Some(gesture) = self.gesture.take() else {
            return Ok(None);
        };
        if gesture.transactions.is_empty() {
            return Ok(None);
        }
        if let ModelState::Live(built) = &self.model
            && let Some(history) = &mut self.history
        {
            history.record(&built.parsed);
        }
        Ok(Some(GestureCommit {
            transactions: gesture.transactions,
            outcome: self.record_accepted(UpdateOrigin::User),
        }))
    }

    /// Restores the originating key's starting state without changing redo.
    ///
    /// Returns false when no gesture exists.
    ///
    /// # Errors
    /// Returns wrong-owner or retired-instance errors; publication failure retires
    /// the model and preserves the owned diagnostic without attempting recovery.
    ///
    /// - Complexity: Checkpoint restore and publication costs.
    ///
    /// # Examples
    /// See [`Self::begin_gesture`]; `owner.cancel_gesture("count")` discards previews.
    pub fn cancel_gesture(&mut self, key: &str) -> Result<bool, BindingError> {
        self.inspect(|_, _| ())?;
        if self
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.key != key)
        {
            return Err(BindingError::GestureInProgress);
        }
        self.cancel_pending_gesture()
    }

    /// Restores a live pending gesture without propagating or discarding redo.
    ///
    /// - Complexity: Checkpoint restore, publication, and transaction destruction costs.
    fn cancel_pending_gesture(&mut self) -> Result<bool, BindingError> {
        let ModelState::Live(built) = &mut self.model else {
            return Err(BindingError::RetiredInstance);
        };
        let Some(gesture) = self.gesture.take() else {
            return Ok(false);
        };
        built.parsed.restore(&gesture.start);
        match publish(built, &self.views) {
            Ok(views) => self.views = views,
            Err(error) => {
                self.model = ModelState::Retired;
                return Err(BindingError::Publication(error));
            }
        }
        Ok(true)
    }

    /// Returns whether an enabled history has a preceding checkpoint.
    ///
    /// # Errors
    /// Returns `RetiredInstance` when the model is unavailable.
    ///
    /// # Examples
    /// See [`SheetOwner`].
    pub fn can_undo(&self) -> Result<bool, BindingError> {
        self.inspect(|_, _| self.history.as_ref().is_some_and(SheetHistory::can_undo))
    }

    /// Returns whether an enabled history has a following checkpoint.
    ///
    /// # Errors
    /// Returns `RetiredInstance` when the model is unavailable.
    ///
    /// # Examples
    /// See [`SheetOwner`]; undo makes `owner.can_redo()` true.
    pub fn can_redo(&self) -> Result<bool, BindingError> {
        self.inspect(|_, _| self.history.as_ref().is_some_and(SheetHistory::can_redo))
    }

    /// Cancels pending previews and restores the preceding history checkpoint if present.
    ///
    /// Returns whether history navigated; cancellation can occur when false.
    ///
    /// # Errors
    /// Returns `RetiredInstance` when unavailable, or `Publication` with the original
    /// owned diagnostic after discarding a model that could not publish.
    ///
    /// - Complexity: Checkpoint restore and publication costs when a step exists.
    ///
    /// # Examples
    /// See [`SheetOwner`].
    pub fn undo(&mut self) -> Result<bool, BindingError> {
        self.navigate(HistoryDirection::Undo)
    }

    /// Cancels pending previews and restores the following history checkpoint if present.
    ///
    /// Returns whether history navigated; cancellation can occur when false.
    ///
    /// # Errors
    /// Returns `RetiredInstance` when unavailable, or `Publication` with the original
    /// owned diagnostic after discarding a model that could not publish.
    ///
    /// - Complexity: Checkpoint restore and publication costs when a step exists.
    ///
    /// # Examples
    /// See [`SheetOwner`]; `owner.redo()` reverses a successful undo.
    pub fn redo(&mut self) -> Result<bool, BindingError> {
        self.navigate(HistoryDirection::Redo)
    }

    /// Navigates only a live fixed graph without propagating or recording writes.
    ///
    /// - Complexity: Checkpoint restore and publication costs.
    fn navigate(&mut self, direction: HistoryDirection) -> Result<bool, BindingError> {
        self.cancel_pending_gesture()?;
        let ModelState::Live(built) = &mut self.model else {
            return Err(BindingError::RetiredInstance);
        };
        let Some(history) = &mut self.history else {
            return Ok(false);
        };
        let changed = match direction {
            HistoryDirection::Undo => history.undo(&mut built.parsed),
            HistoryDirection::Redo => history.redo(&mut built.parsed),
        };
        if !changed {
            return Ok(false);
        }
        match publish(built, &self.views) {
            Ok(views) => self.views = views,
            Err(error) => {
                self.model = ModelState::Retired;
                return Err(BindingError::Publication(error));
            }
        }
        Ok(true)
    }

    /// Captures effective sources contributing to selected stable keys.
    ///
    /// Empty selection captures all sources. Aliases use the first registered key.
    ///
    /// # Errors
    /// Returns selection, source identity, codec, encoding, or availability errors.
    ///
    /// - Complexity: Source analysis plus key and encoded value bytes.
    ///
    /// # Examples
    /// See [`SheetOwner`]; `owner.capture("s/v1", &["count"])` captures that result.
    pub fn capture(
        &self,
        schema_key: &str,
        result_keys: &[&str],
    ) -> Result<Recording, CaptureError> {
        match &self.model {
            ModelState::Live(built) => {
                recording::capture(built, schema_key, result_keys.iter().copied())
            }
            ModelState::Retired => Err(CaptureError::Unavailable(BindingError::RetiredInstance)),
        }
    }

    /// Enables subsequent user-commit capture after validating schema selection.
    ///
    /// Failed starts preserve the previous selection; no initial recording is appended.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::capture`].
    ///
    /// - Complexity: Capture cost plus retained schema and selected key bytes.
    ///
    /// # Examples
    /// See [`SheetOwner`]; `owner.start_recording("s/v1".into(), &[])` selects all sources.
    pub fn start_recording(
        &mut self,
        schema_key: String,
        result_keys: &[&str],
    ) -> Result<(), CaptureError> {
        self.capture(&schema_key, result_keys)?;
        self.recording_results = Some((
            schema_key,
            result_keys.iter().map(|key| (*key).into()).collect(),
        ));
        Ok(())
    }

    /// Stops recording without deleting retained recordings.
    ///
    /// - Complexity: Destruction of retained schema and selected key bytes.
    ///
    /// # Examples
    /// See [`Self::start_recording`].
    pub fn stop_recording(&mut self) {
        self.recording_results = None;
    }

    /// Borrows immutable recordings without copying their values.
    ///
    /// # Examples
    /// See [`Self::start_recording`].
    pub fn recordings(&self) -> &[Rc<Recording>] {
        &self.recordings
    }

    /// Constructs a separate compatible owner and applies one recording without recording it.
    ///
    /// # Errors
    /// Returns schema, construction, conversion, publication, or runtime errors.
    ///
    /// - Complexity: Construction and transaction costs.
    ///
    /// # Examples
    /// See [`Self::capture`]; pass its recording and matching schema to this function.
    pub fn playback(
        factory: ModelFactory,
        schema_key: String,
        recording: &Recording,
        options: SheetOptions,
    ) -> Result<Self, PlaybackError> {
        if schema_key != recording.schema_key {
            return Err(PlaybackError::Capture(CaptureError::SchemaMismatch {
                expected: schema_key,
                actual: recording.schema_key.clone(),
            }));
        }
        let mut owner = factory()
            .and_then(|built| Self::new(built, options))
            .map_err(|error| match error {
                BuildError::Runtime(failure) => PlaybackError::Fatal(*failure),
                other => PlaybackError::Build(other),
            })?;
        match owner.apply(&recording.values, UpdateOrigin::Playback) {
            HostOutcome::Accepted => Ok(owner),
            HostOutcome::Rejected(error) => Err(PlaybackError::Rejected(error)),
            HostOutcome::Fatal(error) => Err(PlaybackError::Fatal(error)),
            HostOutcome::RecordingFailed(error) => Err(PlaybackError::Capture(error)),
        }
    }

    /// Captures one committed user action, stopping on capture failure.
    ///
    /// - Complexity: Capture cost.
    fn record_accepted(&mut self, origin: UpdateOrigin) -> HostOutcome {
        if origin != UpdateOrigin::User {
            return HostOutcome::Accepted;
        }
        let Some((schema, results)) = &self.recording_results else {
            return HostOutcome::Accepted;
        };
        let ModelState::Live(built) = &self.model else {
            unreachable!("capture follows publication");
        };
        match recording::capture(built, schema, results.iter().map(String::as_str)) {
            Ok(recording) => {
                self.recordings.push(Rc::new(recording));
                HostOutcome::Accepted
            }
            Err(error) => {
                self.stop_recording();
                HostOutcome::RecordingFailed(error)
            }
        }
    }

    /// Borrows the last successful immutable publication.
    ///
    /// # Examples
    /// See [`SheetOwner`].
    pub fn views(&self) -> &[Rc<CellView>] {
        &self.views
    }

    /// Resolves one host-schema key on a live model before inspecting its cell.
    ///
    /// # Errors
    /// Returns retired-instance or unknown-key errors without invoking the callback.
    ///
    /// - Complexity: O(key bytes) expected lookup plus callback cost.
    pub(super) fn inspect_cell<R>(
        &self,
        key: &str,
        f: impl FnOnce(&ParsedSheet, CellId) -> R,
    ) -> Result<R, BindingError> {
        match &self.model {
            ModelState::Live(built) => {
                let id = built
                    .keys
                    .get(key)
                    .copied()
                    .ok_or_else(|| BindingError::UnknownKey(key.into()))?;
                Ok(f(&built.parsed, id))
            }
            ModelState::Retired => Err(BindingError::RetiredInstance),
        }
    }

    /// Invokes a callback only on a live model.
    ///
    /// # Errors
    /// Returns `RetiredInstance` without invoking the callback after a mutating error.
    ///
    /// # Examples
    /// See [`SheetOwner`]; `owner.inspect(|parsed, _| parsed.cell_names.len())` counts cells.
    pub fn inspect<R>(
        &self,
        f: impl FnOnce(&ParsedSheet, &Labels) -> R,
    ) -> Result<R, BindingError> {
        match &self.model {
            ModelState::Live(built) => Ok(f(&built.parsed, &built.labels)),
            ModelState::Retired => Err(BindingError::RetiredInstance),
        }
    }
}

/// Moves retained diagnostic metadata out while discarding a failed model.
fn runtime_failure(built: BuiltSheet, error: Error) -> RuntimeFailure {
    RuntimeFailure {
        error,
        diagnostics: Box::new(built.diagnostics),
        file_name: built.file_name,
    }
}

/// Resolves and converts every edit without mutating the model.
///
/// - Complexity: O(edits + outputs + edit bytes) time and space.
fn prepare(
    built: &BuiltSheet,
    edits: &[CellEdit],
) -> Result<Vec<(CellId, PreparedWrite)>, HostRejection> {
    let outputs: HashSet<_> = built.parsed.out_cells().collect();
    edits
        .iter()
        .map(|edit| {
            let id = *built.keys.get(&edit.key).ok_or_else(|| {
                HostRejection::Binding(BindingError::UnknownKey(edit.key.clone()))
            })?;
            let meta = built
                .labels
                .cells
                .get(&id)
                .filter(|meta| meta.codec_supported)
                .ok_or_else(|| {
                    HostRejection::Binding(BindingError::UnsupportedCodec(edit.key.clone()))
                })?;
            if outputs.contains(&id) {
                return Err(HostRejection::Binding(BindingError::IncompatibleEditor(
                    edit.key.clone(),
                )));
            }
            (meta.prepare)(&edit.canonical)
                .map(|write| (id, write))
                .map_err(HostRejection::Input)
        })
        .collect()
}

/// Publishes all named cells with one batched requirement-validity analysis.
///
/// - Complexity: Batch validity and relevance analysis plus encoded value bytes.
fn publish(
    built: &BuiltSheet,
    previous: &[Rc<CellView>],
) -> Result<Vec<Rc<CellView>>, PublicationError> {
    let sheet = &built.parsed;
    let validity = sheet.cell_validity();
    let outputs: HashSet<CellId> = sheet.out_cells().collect();
    let relevant: HashSet<CellId> = outputs
        .iter()
        .flat_map(|&id| sheet.contributing_cells(id))
        .chain(sheet.requirement_relevant_cells())
        .chain(
            sheet
                .conditionals()
                .filter_map(|id| sheet.conditional_match_cells(id))
                .flatten()
                .copied(),
        )
        .collect();
    let invalid: HashSet<CellId> = sheet
        .filter_violation_cells()
        .into_iter()
        .chain(sheet.filter_violated_cells())
        .collect();
    built
        .keys
        .iter()
        .enumerate()
        .map(|(index, (key, &id))| {
            let meta = built
                .labels
                .cells
                .get(&id)
                .ok_or_else(|| PublicationError::UnsupportedCodec(key.clone()))?;
            let state = &validity[&id];
            let mut issues: Vec<_> = state
                .violations
                .iter()
                .map(|requirement_id| {
                    let requirement = sheet.requirement_names.get(requirement_id).cloned();
                    let message = requirement.as_ref().map_or_else(
                        || "requirement evaluated to false".into(),
                        |name| format!("requirement `{name}` evaluated to false"),
                    );
                    ValidationIssue {
                        key: key.clone(),
                        requirement,
                        message,
                        labels: sheet
                            .requirement_labels
                            .get(requirement_id)
                            .cloned()
                            .into_iter()
                            .collect(),
                    }
                })
                .collect();
            let text = if meta.codec_supported {
                (meta.capture)(sheet).map_err(PublicationError::Input)?
            } else {
                (meta.display)(sheet)
            };
            if let Some(violation) = sheet.filter_violation(id) {
                issues.push(ValidationIssue {
                    key: key.clone(),
                    requirement: None,
                    labels: Vec::new(),
                    message: format!("filter violation: {violation:?}"),
                });
            }
            let forced = sheet.is_forced(id);
            let relevant = outputs.is_empty() || relevant.contains(&id);
            let range = meta
                .exact_range
                .as_ref()
                .map(|range| range(sheet))
                .transpose()
                .map_err(PublicationError::Input)?;
            let flags = CellFlags {
                disabled: forced || !relevant,
                readonly: outputs.contains(&id),
                relevant,
                requirements_valid: state.valid,
                invalid: invalid.contains(&id),
                forced,
            };
            let is_source = sheet.is_source(id);
            if let Some(view) = previous.get(index).filter(|view| {
                view.key == *key
                    && view.text == text
                    && view.is_source == is_source
                    && view.flags == flags
                    && view.number_kind == meta.number_kind
                    && view.is_bool == meta.is_bool
                    && view.codec_supported == meta.codec_supported
                    && view.range == range
                    && view.issues == issues
            }) {
                return Ok(Rc::clone(view));
            }
            Ok(Rc::new(CellView {
                key: key.clone(),
                text,
                is_source,
                flags,
                number_kind: meta.number_kind,
                is_bool: meta.is_bool,
                codec_supported: meta.codec_supported,
                range,
                issues,
            }))
        })
        .collect()
}
