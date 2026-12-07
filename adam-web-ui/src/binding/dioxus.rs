//! Binds scope-owned reactive handles to the single reviewed transaction owner.
//!
//! Initialize with [`use_sheet`], pass [`SheetHandle::cell`] to bound controls,
//! and match [`SheetEvent::outcome`] at the host boundary. Hosts retain committed
//! groups from [`SheetEvent::change`]. All access stays on the owning event loop.
use super::*;
use crate::{BuildError, Labels};
use ::dioxus::prelude::*;
use adam_lang::ParsedSheet;
use std::{
    any::{Any, TypeId},
    cell::{Cell, RefCell},
    collections::VecDeque,
    marker::PhantomData,
    rc::Rc,
};

thread_local! {
    /// Allocates event-loop-wide identities, including independent Dioxus roots.
    static INSTANCE: Cell<u64> = const { Cell::new(0) };
}

/// Returns a distinct identity without wrapping into a retired identity.
fn next_instance() -> u64 {
    INSTANCE.with(|counter| {
        let next = counter
            .get()
            .checked_add(1)
            .expect("sheet identities exhausted");
        counter.set(next);
        next
    })
}

/// Owns the model, callback, and ordered outcomes awaiting a safe delivery boundary.
struct HandleState {
    owner: RefCell<SheetOwner>,
    instance: Cell<u64>,
    reset_revision: Cell<u64>,
    on_outcome: EventHandler<SheetEvent>,
    pending_outcomes: RefCell<VecDeque<(HostOutcome, Option<ModelChange>)>>,
    draining_outcomes: Cell<bool>,
}

/// Clears the outcome-drain guard if host callback delivery unwinds.
struct OutcomeDrainGuard<'a>(&'a Cell<bool>);

impl Drop for OutcomeDrainGuard<'_> {
    /// Marks the event queue available for a later drain.
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Shares a scope-owned model; copying a handle does not copy its model.
///
/// Signals track accepted publications, while checked borrows reject reentrancy.
/// Handles make no `Send` or `Sync` promise and expire with their Dioxus scope.
///
/// # Examples
/// See [`use_sheet`] for initialization and a bound editor.
#[derive(Clone, Copy, PartialEq)]
pub struct SheetHandle {
    state: Signal<Rc<HandleState>>,
    revision: Signal<u64>,
}

/// Delivers a structured outcome after all enclosing model borrows end.
///
/// # Examples
/// See [`use_sheet`] for installing a callback.
pub struct SheetEvent {
    /// Addresses the owner without circular callback initialization.
    pub sheet: SheetHandle,
    /// Preserves acceptance, recorder failure, rejection, and fatal categories.
    pub outcome: HostOutcome,
    /// Describes a publication, including a commit whose recorder failed.
    pub change: Option<ModelChange>,
}

/// Initializes one owner per mounted hook, including cached construction failure.
///
/// Later factory or option changes do not replace the owner; call [`SheetHandle::replace`].
///
/// # Errors
/// Returns independently owned construction diagnostics without a partial model.
///
/// - Complexity: Factory and publication cost once; O(1) on subsequent renders.
///
/// # Examples
/// ```
/// use adam_web_ui::{binding::*, build_sheet};
/// use dioxus::prelude::*;
/// use std::rc::Rc;
/// fn app() -> Element {
///     let factory: ModelFactory = Rc::new(||
///         build_sheet("sheet s { cell x: i32 = 1; }", "s.adm2"));
///     match use_sheet(factory, SheetOptions::default(), EventHandler::new(|_| {})) {
///         Ok(sheet) => rsx! { EditNumber { bind: sheet.cell("x") } },
///         Err(error) => rsx! { pre { "{error:?}" } },
///     }
/// }
/// ```
pub fn use_sheet(
    factory: ModelFactory,
    options: SheetOptions,
    on_outcome: EventHandler<SheetEvent>,
) -> Result<SheetHandle, Rc<BuildError>> {
    use_hook(move || SheetHandle::new(factory, options, on_outcome).map_err(Rc::new))
}

impl SheetHandle {
    /// Constructs a scope-owned handle without installing a failed model.
    ///
    /// Call once during scope initialization, or prefer [`use_sheet`].
    ///
    /// # Errors
    /// Returns the factory's construction or initial publication error.
    ///
    /// - Complexity: Factory and publication cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `SheetHandle::new` uses the same arguments inside a hook.
    pub fn new(
        factory: ModelFactory,
        options: SheetOptions,
        on_outcome: EventHandler<SheetEvent>,
    ) -> Result<Self, BuildError> {
        Ok(Self::from_owner(
            SheetOwner::new(factory()?, options)?,
            on_outcome,
        ))
    }

    /// Adopts an owner without rebuilding or duplicating its model.
    ///
    /// Call in a mounted Dioxus scope; this transfers recordings and availability,
    /// and starts history at the installed state. A retired owner stays unavailable.
    ///
    /// - Complexity: Checkpoint reset and prior-history destruction when history has steps.
    ///
    /// # Examples
    /// See [`SheetOwner`] for construction; inside a hook call
    /// `SheetHandle::from_owner(owner, EventHandler::new(|_| {}))`.
    pub fn from_owner(mut owner: SheetOwner, on_outcome: EventHandler<SheetEvent>) -> Self {
        owner.begin_installation();
        Self {
            state: Signal::new(Rc::new(HandleState {
                owner: RefCell::new(owner),
                instance: Cell::new(next_instance()),
                reset_revision: Cell::new(0),
                on_outcome,
                pending_outcomes: RefCell::new(VecDeque::new()),
                draining_outcomes: Cell::new(false),
            })),
            revision: Signal::new(0),
        }
    }

    /// Returns the shared state without subscribing callers to internal ownership.
    fn state(&self) -> Rc<HandleState> {
        self.state.peek().clone()
    }

    /// Publishes one transition without retaining a model borrow across notification.
    fn publish(&self) {
        let mut revision = self.revision;
        revision += 1;
    }

    /// Queues an outcome and delivers queued events when no model borrow is active.
    ///
    /// - Complexity: O(q) callback work for q queued outcomes.
    fn emit(&self, outcome: HostOutcome) {
        self.emit_change(outcome, None);
    }

    /// Queues a state transition for delivery after every owner borrow ends.
    ///
    /// - Complexity: Queued callback work.
    fn emit_change(&self, outcome: HostOutcome, change: Option<ModelChange>) {
        self.queue_change(outcome, change);
        self.drain_outcomes();
    }

    /// Appends a transition without delivering callbacks inside a compound operation.
    ///
    /// - Complexity: Amortized O(1) bookkeeping, with O(q) moves on reallocation
    ///   for q queued events.
    fn queue_change(&self, outcome: HostOutcome, change: Option<ModelChange>) {
        let state = self.state();
        state
            .pending_outcomes
            .borrow_mut()
            .push_back((outcome, change));
    }

    /// Delivers pending outcomes in order without holding model or queue borrows.
    ///
    /// - Complexity: O(q) callback work and O(q) queue space for q outcomes.
    fn drain_outcomes(&self) {
        let state = self.state();
        if state.draining_outcomes.replace(true) {
            return;
        }
        let _guard = OutcomeDrainGuard(&state.draining_outcomes);
        loop {
            let outcome = {
                let Ok(owner) = state.owner.try_borrow_mut() else {
                    break;
                };
                drop(owner);
                state.pending_outcomes.borrow_mut().pop_front()
            };
            let Some((outcome, change)) = outcome else {
                break;
            };
            state.on_outcome.call(SheetEvent {
                sheet: *self,
                outcome,
                change,
            });
        }
    }

    /// Returns the reactive instance identity used to key replacement controls.
    ///
    /// # Examples
    /// See [`Self::replace`]; a successful replacement changes `sheet.instance()`.
    pub fn instance(&self) -> u64 {
        let _ = self.revision.read();
        self.state().instance.get()
    }

    /// Returns the draft-reset revision without changing installation identity.
    ///
    /// # Examples
    /// See [`use_sheet`]; navigation advances `sheet.reset_revision()`.
    pub fn reset_revision(&self) -> u64 {
        let _ = self.revision.read();
        self.state().reset_revision.get()
    }

    /// Invalidates local drafts without remounting controls or wrapping revisions.
    fn reset_drafts(&self) {
        let state = self.state();
        state.reset_revision.set(
            state
                .reset_revision
                .get()
                .checked_add(1)
                .expect("draft reset revisions exhausted"),
        );
    }

    /// Creates a symbolic binding owned by this exact model installation.
    ///
    /// Lookup errors are returned by [`CellBinding::view`], not hidden here.
    ///
    /// - Complexity: O(name bytes).
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.cell("x")` binds the named cell.
    pub fn cell(&self, name: &str) -> CellBinding {
        CellBinding {
            sheet: *self,
            instance: self.instance(),
            key: name.into(),
        }
    }

    /// Binds an argument of the registered type to this exact installation.
    ///
    /// # Errors
    /// Returns unknown-key, type-mismatch, unavailable, retired, or reentrancy errors.
    ///
    /// - Complexity: O(key bytes) expected lookup time and owned key space,
    ///   plus queued outcome delivery.
    ///
    /// # Examples
    /// Inside a mounted scope, `sheet.typed_cell::<String>("message")?`
    /// creates a binding for [`Button`].
    pub fn typed_cell<T: Any + Clone + 'static>(
        &self,
        key: &str,
    ) -> Result<TypedCellBinding<T>, BindingError> {
        let state = self
            .state
            .try_peek()
            .map_err(|_| BindingError::Unavailable)?;
        let binding = TypedCellBinding {
            bind: CellBinding {
                sheet: *self,
                instance: state.instance.get(),
                key: key.into(),
            },
            argument: PhantomData,
        };
        drop(state);
        binding.inspect(|_, _, _| ())?;
        Ok(binding)
    }

    /// Submits an ordered group and delivers each structured outcome to the host.
    ///
    /// Reentrant access rejects without invoking the transaction. Rejections that
    /// discard a candidate retire its bindings. Conversion rejection preserves them.
    /// Reentrant outcomes wait until every enclosing owner borrow ends, then drain
    /// in submission order without recursive callback invocation.
    ///
    /// - Complexity: Transaction/publication cost plus queued callback work.
    ///
    /// # Examples
    /// See [`SheetOwner`] for `CellEdit` groups; call `sheet.apply(&edits, UpdateOrigin::User)`.
    pub fn apply(&self, edits: &[CellEdit], origin: UpdateOrigin) {
        self.apply_from(edits, origin, None);
    }

    /// Publishes a bound preview or ordinary transaction after releasing owner borrows.
    ///
    /// - Complexity: Transaction costs plus committed edit bytes and callback work.
    fn apply_from(&self, edits: &[CellEdit], origin: UpdateOrigin, key: Option<&str>) {
        let state = self.state();
        let mut preview = false;
        let outcome = match state.owner.try_borrow_mut() {
            Ok(mut owner) => {
                let outcome = owner.apply_from(edits, origin, key);
                preview = owner.has_gesture();
                if owner.inspect(|_, _| ()).is_err() {
                    state.instance.set(next_instance());
                }
                outcome
            }
            Err(_) => {
                HostOutcome::Rejected(HostRejection::Binding(BindingError::ReentrantMutation))
            }
        };
        let change = (!edits.is_empty()
            && matches!(
                outcome,
                HostOutcome::Accepted | HostOutcome::RecordingFailed(_)
            ))
        .then(|| {
            if preview {
                ModelChange::Preview
            } else {
                ModelChange::Committed {
                    transactions: vec![edits.to_vec()],
                    origin,
                }
            }
        });
        self.publish();
        self.emit_change(outcome, change);
    }

    /// Returns whether history can navigate backward.
    ///
    /// # Errors
    /// Returns availability or reentrancy errors.
    ///
    /// # Examples
    /// See [`use_sheet`]; enable `SheetOptions::history` to retain checkpoints.
    pub fn can_undo(&self) -> Result<bool, BindingError> {
        let _ = self.revision.read();
        let state = self.state();
        let result = state
            .owner
            .try_borrow()
            .map_err(|_| BindingError::ReentrantMutation)
            .and_then(|owner| owner.can_undo());
        self.drain_outcomes();
        result
    }

    /// Returns whether history can navigate forward.
    ///
    /// # Errors
    /// Returns availability or reentrancy errors.
    ///
    /// # Examples
    /// See [`Self::can_undo`].
    pub fn can_redo(&self) -> Result<bool, BindingError> {
        let _ = self.revision.read();
        let state = self.state();
        let result = state
            .owner
            .try_borrow()
            .map_err(|_| BindingError::ReentrantMutation)
            .and_then(|owner| owner.can_redo());
        self.drain_outcomes();
        result
    }

    /// Cancels pending previews and publishes the preceding checkpoint when present.
    ///
    /// Returns whether history navigated. Successful calls reset drafts even
    /// when no preceding checkpoint exists.
    ///
    /// Publication failure retires the installation and delivers its original
    /// rejection diagnostic after releasing the model borrow.
    ///
    /// # Errors
    /// Returns availability, publication, or reentrancy errors.
    ///
    /// - Complexity: History navigation, publication, and queued callback costs.
    ///
    /// # Examples
    /// See [`Self::can_undo`]; `sheet.undo()` returns false at the start.
    pub fn undo(&self) -> Result<bool, BindingError> {
        self.navigate(HistoryDirection::Undo)
    }

    /// Cancels pending previews and publishes the following checkpoint when present.
    ///
    /// Returns whether history navigated; cancellation and draft reset can occur when false.
    ///
    /// Publication failure has the same retirement and notification guarantees
    /// as [`Self::undo`].
    ///
    /// # Errors
    /// Returns availability, publication, or reentrancy errors.
    ///
    /// - Complexity: History navigation, publication, and queued callback costs.
    ///
    /// # Examples
    /// See [`Self::undo`].
    pub fn redo(&self) -> Result<bool, BindingError> {
        self.navigate(HistoryDirection::Redo)
    }

    /// Notifies navigation or retirement after releasing the mutable borrow.
    ///
    /// - Complexity: History navigation, publication, and queued callback costs.
    fn navigate(&self, direction: HistoryDirection) -> Result<bool, BindingError> {
        let state = self.state();
        let (result, cancelled) = match state.owner.try_borrow_mut() {
            Ok(mut owner) => {
                let cancelled = owner.has_gesture();
                let result = match direction {
                    HistoryDirection::Undo => owner.undo(),
                    HistoryDirection::Redo => owner.redo(),
                };
                if matches!(&result, Err(BindingError::Publication(_))) {
                    state.instance.set(next_instance());
                }
                (result, cancelled)
            }
            Err(_) => (Err(BindingError::ReentrantMutation), false),
        };
        if result.is_ok() {
            self.reset_drafts();
            self.publish();
            if cancelled {
                self.queue_change(HostOutcome::Accepted, Some(ModelChange::GestureCancelled));
            }
        }
        match &result {
            Ok(true) => {
                self.queue_change(
                    HostOutcome::Accepted,
                    Some(ModelChange::Navigated(direction)),
                );
            }
            Err(BindingError::Publication(error)) => {
                self.publish();
                self.emit(HostOutcome::Rejected(error.clone().into()));
            }
            _ => {}
        }
        self.drain_outcomes();
        result
    }

    /// Tracks a read of an accepted live model without exposing mutable ownership.
    ///
    /// # Errors
    /// Returns unavailable, retired, or reentrant diagnostics without calling `f`.
    /// Outcomes submitted inside `f` reach the host after `f` returns.
    ///
    /// - Complexity: O(1) plus callback and queued outcome delivery cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.inspect(|parsed, _| parsed.cell_names.len())`
    /// counts named cells, and can project application-specific graph data.
    pub fn inspect<R>(
        &self,
        f: impl FnOnce(&ParsedSheet, &Labels) -> R,
    ) -> Result<R, BindingError> {
        let _ = self.revision.read();
        let state = self.state();
        let result = match state.owner.try_borrow() {
            Ok(owner) => {
                let result = owner.inspect(f);
                drop(owner);
                result
            }
            Err(_) => Err(BindingError::ReentrantMutation),
        };
        self.drain_outcomes();
        result
    }

    /// Captures exact effective sources from the accepted live model.
    ///
    /// # Errors
    /// Returns capture capability, encoding, availability, or reentrancy failures.
    ///
    /// - Complexity: Source analysis, encoded bytes, and queued callback cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.capture("s/v1", &["x"])` selects the named result.
    pub fn capture(
        &self,
        schema_key: &str,
        result_keys: &[&str],
    ) -> Result<Recording, CaptureError> {
        let state = self.state();
        let result = state
            .owner
            .try_borrow()
            .map_err(|_| capture_busy())
            .and_then(|owner| owner.capture(schema_key, result_keys));
        self.drain_outcomes();
        result
    }

    /// Enables capture for subsequent accepted user actions without cloning history.
    ///
    /// # Errors
    /// Returns capture validation, availability, or reentrancy errors.
    ///
    /// - Complexity: Capture cost, selected-key bytes, and queued callback cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.start_recording("s/v1".into(), &["x"])` starts capture.
    pub fn start_recording(
        &self,
        schema_key: String,
        result_keys: &[&str],
    ) -> Result<(), CaptureError> {
        let state = self.state();
        let result = state
            .owner
            .try_borrow_mut()
            .map_err(|_| capture_busy())
            .and_then(|mut owner| owner.start_recording(schema_key, result_keys));
        self.drain_outcomes();
        result
    }

    /// Stops recording, reporting contention through the host outcome boundary.
    ///
    /// - Complexity: O(selected-key bytes) destruction plus queued callback cost.
    ///
    /// # Examples
    /// See [`Self::start_recording`]; call `sheet.stop_recording()` to stop capture.
    pub fn stop_recording(&self) {
        let state = self.state();
        let result = match state.owner.try_borrow_mut() {
            Ok(mut owner) => {
                owner.stop_recording();
                Ok(())
            }
            Err(_) => Err(BindingError::ReentrantMutation),
        };
        if let Err(error) = result {
            self.emit(HostOutcome::Rejected(HostRejection::Binding(error)));
        }
        self.drain_outcomes();
    }

    /// Returns the latest immutable recording without copying its values.
    ///
    /// Contention reports a structured host outcome and returns no recording.
    ///
    /// - Complexity: O(1) plus queued callback cost.
    ///
    /// # Examples
    /// See [`Self::start_recording`]; before an action `sheet.last_recording().is_none()`.
    pub fn last_recording(&self) -> Option<Rc<Recording>> {
        let _ = self.revision.read();
        let state = self.state();
        let result = state
            .owner
            .try_borrow()
            .map(|owner| owner.recordings().last().cloned());
        let recording = match result {
            Ok(recording) => recording,
            Err(_) => {
                self.emit(HostOutcome::Rejected(HostRejection::Binding(
                    BindingError::ReentrantMutation,
                )));
                None
            }
        };
        self.drain_outcomes();
        recording
    }

    /// Installs a fully validated replacement and retires all prior bindings on success.
    ///
    /// # Errors
    /// Returns construction or reentrancy errors, preserving the prior owner.
    /// A fatal owner rejects replacement without invoking the factory.
    ///
    /// - Complexity: Factory/publication cost, old-model destruction, and queued
    ///   callback cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.replace(factory, SheetOptions::default())` replaces explicitly.
    pub fn replace(&self, factory: ModelFactory, options: SheetOptions) -> Result<(), BuildError> {
        let state = self.state();
        let result = match state.owner.try_borrow_mut() {
            Ok(mut owner) => match replacement_allowed(&owner) {
                Ok(()) => match factory().and_then(|built| SheetOwner::new(built, options)) {
                    Ok(replacement) => {
                        *owner = replacement;
                        state.instance.set(next_instance());
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                Err(error) => Err(BuildError::Publication(Box::new(HostRejection::Binding(
                    error,
                )))),
            },
            Err(_) => Err(build_busy()),
        };
        if result.is_ok() {
            self.publish();
            self.emit_change(HostOutcome::Accepted, Some(ModelChange::Installed));
        }
        self.drain_outcomes();
        result
    }

    /// Adopts a prevalidated replacement and retires the preceding installation.
    ///
    /// This avoids rebuilding a candidate already checked by a host's load path.
    ///
    /// # Errors
    /// Returns candidate availability, fatal retirement, or reentrancy errors
    /// without replacing the current owner.
    ///
    /// - Complexity: Old model/history destruction, optional checkpoint reset,
    ///   and queued callback cost.
    ///
    /// # Examples
    /// See [`Self::from_owner`]; `sheet.install(owner)` installs a validated load.
    pub fn install(&self, mut candidate: SheetOwner) -> Result<(), BindingError> {
        let state = self.state();
        let result = match candidate.inspect(|_, _| ()) {
            Ok(()) => match state.owner.try_borrow_mut() {
                Ok(mut owner) => match replacement_allowed(&owner) {
                    Ok(()) => {
                        candidate.begin_installation();
                        *owner = candidate;
                        state.instance.set(next_instance());
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                Err(_) => Err(BindingError::ReentrantMutation),
            },
            Err(error) => Err(error),
        };
        if result.is_ok() {
            self.publish();
            self.emit_change(HostOutcome::Accepted, Some(ModelChange::Installed));
        }
        self.drain_outcomes();
        result
    }

    /// Installs a fresh successfully replayed owner without recording playback as a user edit.
    ///
    /// # Errors
    /// Returns compatibility, construction, playback or reentrancy errors;
    /// failed replay leaves the prior owner installed. A retired owner never
    /// invokes the factory.
    ///
    /// - Complexity: Factory, replay, publication, old-model destruction, and queued
    ///   callback cost.
    ///
    /// # Examples
    /// See [`Self::capture`]; pass its recording to
    /// `sheet.playback(factory, "s/v1".into(), &recording, SheetOptions::default())`.
    pub fn playback(
        &self,
        factory: ModelFactory,
        schema_key: String,
        recording: &Recording,
        options: SheetOptions,
    ) -> Result<(), PlaybackError> {
        let state = self.state();
        let result = match state.owner.try_borrow_mut() {
            Ok(mut owner) => match replacement_allowed(&owner) {
                Ok(()) => match SheetOwner::playback(factory, schema_key, recording, options) {
                    Ok(mut playback) => {
                        playback.begin_installation();
                        *owner = playback;
                        state.instance.set(next_instance());
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                Err(error) => Err(PlaybackError::Capture(CaptureError::Unavailable(error))),
            },
            Err(_) => Err(PlaybackError::Capture(capture_busy())),
        };
        if result.is_ok() {
            self.publish();
            self.emit_change(HostOutcome::Accepted, Some(ModelChange::Installed));
        }
        self.drain_outcomes();
        result
    }

    /// Copies shared view references, never the accepted history.
    ///
    /// # Errors
    /// Returns an owner-state or reentrancy error without inspecting a failed model.
    ///
    /// - Complexity: O(named cells) time and space plus queued callback cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.views()` enumerates accepted published cells.
    pub fn views(&self) -> Result<Vec<Rc<CellView>>, BindingError> {
        let _ = self.revision.read();
        let state = self.state();
        let result = state
            .owner
            .try_borrow()
            .map_err(|_| BindingError::ReentrantMutation)
            .and_then(|owner| owner.inspect(|_, _| ()).map(|()| owner.views().to_vec()));
        self.drain_outcomes();
        result
    }
}

/// Addresses one cell in one installation, never a later same-named replacement.
///
/// # Examples
/// See [`use_sheet`] for creating a binding and passing it to a widget.
#[derive(Clone, PartialEq)]
pub struct CellBinding {
    sheet: SheetHandle,
    instance: u64,
    key: Rc<str>,
}

/// Addresses a typed action argument in one model installation.
///
/// Equality compares binding identity, never the argument value. Cloning an
/// argument uses `T::clone`; its ownership semantics are those of `T`.
///
/// # Examples
/// See [`Button`] for a requirement-bound action.
pub struct TypedCellBinding<T: Any + Clone + 'static> {
    bind: CellBinding,
    argument: PhantomData<fn() -> T>,
}

impl<T: Any + Clone + 'static> Clone for TypedCellBinding<T> {
    /// Copies the binding identity without reading or cloning its argument.
    fn clone(&self) -> Self {
        Self {
            bind: self.bind.clone(),
            argument: PhantomData,
        }
    }
}

impl<T: Any + Clone + 'static> PartialEq for TypedCellBinding<T> {
    /// Compares the originating owner, installation, and schema key.
    ///
    /// - Complexity: O(key bytes).
    fn eq(&self, other: &Self) -> bool {
        self.bind == other.bind
    }
}

impl<T: Any + Clone + 'static> TypedCellBinding<T> {
    /// Checks availability, installation, key, and type under one owner borrow.
    ///
    /// - Complexity: O(key bytes) expected lookup plus callback and queued outcome cost.
    fn inspect<R>(
        &self,
        f: impl FnOnce(&ParsedSheet, adam_rs::CellId, &[Rc<CellView>]) -> R,
    ) -> Result<R, BindingError> {
        let sheet = self.bind.sheet;
        let _ = sheet
            .revision
            .try_read()
            .map_err(|_| BindingError::Unavailable)?;
        let state = sheet
            .state
            .try_peek()
            .map_err(|_| BindingError::Unavailable)?
            .clone();
        let result = (|| {
            let owner = state
                .owner
                .try_borrow()
                .map_err(|_| BindingError::ReentrantMutation)?;
            if self.bind.instance != state.instance.get() {
                return Err(BindingError::RetiredInstance);
            }
            owner.inspect_cell(&self.bind.key, |parsed, id| {
                let actual = parsed.cell_type_id(id).ok_or(BindingError::Unavailable)?;
                let expected = TypeId::of::<T>();
                if actual != expected {
                    return Err(BindingError::TypeMismatch {
                        key: self.bind.key.to_string(),
                        expected,
                        actual,
                    });
                }
                Ok(f(parsed, id, owner.views()))
            })?
        })();
        sheet.drain_outcomes();
        result
    }

    /// Returns batch-published requirement validity, independently of editor flags.
    ///
    /// # Errors
    /// Returns unavailable, retired, key, type, or reentrancy errors.
    ///
    /// - Complexity: O(named cells + key bytes) plus queued outcome cost.
    ///
    /// # Examples
    /// For a binding from [`SheetHandle::typed_cell`], `bind.is_valid()?`
    /// determines whether its action is enabled.
    pub fn is_valid(&self) -> Result<bool, BindingError> {
        self.inspect(|_, _, views| {
            views
                .iter()
                .find(|view| view.key == self.bind.key.as_ref())
                .map(|view| view.flags.requirements_valid)
                .ok_or_else(|| BindingError::UnknownKey(self.bind.key.to_string()))
        })?
    }

    /// Clones the current argument, or returns `None` for unsatisfied live requirements.
    ///
    /// Checks core requirement validity and clones under one owner borrow. No owner
    /// borrow remains on return, so an action callback may edit the model.
    ///
    /// # Errors
    /// Returns unavailable, retired, key, type, or reentrancy errors.
    ///
    /// - Complexity: Core [`adam_rs::Sheet::cell_valid`] and `T::clone` costs,
    ///   plus expected key lookup and queued outcome delivery.
    ///
    /// # Examples
    /// For a binding from [`SheetHandle::typed_cell`],
    /// `if let Some(value) = bind.clone_argument()? { consume(value); }`
    /// activates only a requirement-valid argument.
    pub fn clone_argument(&self) -> Result<Option<T>, BindingError> {
        self.inspect(|parsed, id, _| {
            if !parsed.cell_valid(id) {
                return Ok(None);
            }
            parsed
                .read::<T>(id)
                .cloned()
                .map(Some)
                .map_err(|_| BindingError::Unavailable)
        })?
    }

    /// Reports an activation error after releasing the model borrow.
    ///
    /// - Complexity: Host callback and queued outcome delivery cost.
    pub(super) fn report(&self, error: BindingError) {
        self.bind.report(HostRejection::Binding(error));
    }
}

impl CellBinding {
    /// Tracks draft invalidation independently of this binding's installation key.
    pub(super) fn reset_revision(&self) -> u64 {
        self.sheet.reset_revision()
    }

    /// Rejects queued control actions immediately after navigation, before reactive effects run.
    pub(super) fn accepts_reset_revision(&self, revision: u64) -> bool {
        self.sheet.state().reset_revision.get() == revision
    }

    /// Starts one key-owned gesture in this installation.
    ///
    /// # Errors
    /// Returns stale-instance, key/capability, contention, or overlapping-gesture errors.
    ///
    /// - Complexity: Checkpoint and key lookup costs.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.cell("x").begin_gesture()?` groups subsequent submissions.
    pub fn begin_gesture(&self) -> Result<(), BindingError> {
        let state = self.sheet.state();
        let result = if self.instance != state.instance.get() {
            Err(BindingError::RetiredInstance)
        } else {
            state
                .owner
                .try_borrow_mut()
                .map_err(|_| BindingError::ReentrantMutation)
                .and_then(|mut owner| owner.begin_gesture(&self.key))
        };
        self.sheet.drain_outcomes();
        result
    }

    /// Commits accepted previews once, preserving their actual transaction boundaries.
    ///
    /// Returns false when no preview was accepted.
    /// Recorder failure emits `HostOutcome::RecordingFailed` with the committed
    /// change, retaining the model and history; callers must not retry the gesture.
    ///
    /// # Errors
    /// Returns stale-instance, contention, or wrong-gesture-owner errors.
    ///
    /// - Complexity: Checkpoint, capture, and host callback costs.
    ///
    /// # Examples
    /// See [`Self::begin_gesture`]; `bind.commit_gesture()?` ends its interaction.
    pub fn commit_gesture(&self) -> Result<bool, BindingError> {
        let state = self.sheet.state();
        let result = if self.instance != state.instance.get() {
            Err(BindingError::RetiredInstance)
        } else {
            state
                .owner
                .try_borrow_mut()
                .map_err(|_| BindingError::ReentrantMutation)
                .and_then(|mut owner| owner.finish_gesture(&self.key))
        };
        let result = result.map(|commit| {
            if let Some(commit) = commit {
                self.sheet.publish();
                self.sheet.emit_change(
                    commit.outcome,
                    Some(ModelChange::Committed {
                        transactions: commit.transactions,
                        origin: UpdateOrigin::User,
                    }),
                );
                true
            } else {
                false
            }
        });
        self.sheet.drain_outcomes();
        result
    }

    /// Restores the starting state and resets local drafts without consuming redo.
    ///
    /// Returns whether a gesture existed; either successful outcome resets drafts.
    ///
    /// # Errors
    /// Returns stale-instance, contention, wrong-owner, or owned publication errors.
    /// Publication failure retires the installation and notifies the host.
    ///
    /// - Complexity: Restore, publication, and host callback costs.
    ///
    /// # Examples
    /// See [`Self::begin_gesture`]; `bind.cancel_gesture()?` discards previews.
    pub fn cancel_gesture(&self) -> Result<bool, BindingError> {
        let state = self.sheet.state();
        let result = if self.instance != state.instance.get() {
            Err(BindingError::RetiredInstance)
        } else {
            state
                .owner
                .try_borrow_mut()
                .map_err(|_| BindingError::ReentrantMutation)
                .and_then(|mut owner| owner.cancel_gesture(&self.key))
        };
        match &result {
            Ok(_) => {
                self.sheet.reset_drafts();
                self.sheet.publish();
                if matches!(result, Ok(true)) {
                    self.sheet
                        .emit_change(HostOutcome::Accepted, Some(ModelChange::GestureCancelled));
                }
            }
            Err(BindingError::Publication(error)) => {
                state.instance.set(next_instance());
                self.sheet.publish();
                self.sheet.emit(HostOutcome::Rejected(error.clone().into()));
            }
            _ => {}
        }
        self.sheet.drain_outcomes();
        result
    }

    /// Returns the accepted published view after checked instance and name lookup.
    ///
    /// # Errors
    /// Returns unknown key, unavailable, retired-instance, or reentrancy errors.
    ///
    /// - Complexity: O(named cells + key bytes) plus queued callback cost.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.cell("x").view()` reads its exact effective value.
    pub fn view(&self) -> Result<Rc<CellView>, BindingError> {
        let result = if self.instance != self.sheet.instance() {
            Err(BindingError::RetiredInstance)
        } else {
            let state = self.sheet.state();
            state
                .owner
                .try_borrow()
                .map_err(|_| BindingError::ReentrantMutation)
                .and_then(|owner| {
                    owner.inspect(|_, _| ())?;
                    owner
                        .views()
                        .iter()
                        .find(|view| view.key == self.key.as_ref())
                        .cloned()
                        .ok_or_else(|| BindingError::UnknownKey(self.key.to_string()))
                })
        };
        self.sheet.drain_outcomes();
        result
    }

    /// Submits canonical user input only to the originating instance.
    ///
    /// All outcomes, including stale events and conversion errors, reach the host.
    ///
    /// - Complexity: Transaction cost plus key and input bytes.
    ///
    /// # Examples
    /// See [`use_sheet`]; `sheet.cell("x").submit("2".into())` submits an aspiration.
    pub fn submit(&self, canonical: String) {
        // A reactive caller must not subscribe to the revision this edit publishes.
        if self.instance != self.sheet.state().instance.get() {
            self.report(HostRejection::Binding(BindingError::RetiredInstance));
            return;
        }
        self.sheet.apply_from(
            &[CellEdit {
                key: self.key.to_string(),
                canonical,
            }],
            UpdateOrigin::User,
            Some(&self.key),
        );
    }

    /// Reports widget input/configuration failures without mutating the model.
    pub(super) fn report(&self, rejection: HostRejection) {
        let rejection = if self.instance == self.sheet.state().instance.get() {
            rejection
        } else {
            HostRejection::Binding(BindingError::RetiredInstance)
        };
        self.sheet.emit(HostOutcome::Rejected(rejection));
    }

    /// Returns a stable installation-qualified key for component remounts.
    ///
    /// - Complexity: O(key bytes) time and space.
    pub(super) fn identity(&self) -> String {
        format!("{}:{}", self.instance, self.key)
    }

    /// Supplies the stable name when a widget omits its accessible label.
    ///
    /// - Complexity: O(key bytes) time and space when the label is empty.
    pub(super) fn label(&self, label: String) -> String {
        if label.is_empty() {
            self.key.to_string()
        } else {
            label
        }
    }
}

/// Wraps checked owner contention in the construction/recovery error channel.
fn build_busy() -> BuildError {
    BuildError::Publication(Box::new(HostRejection::Binding(
        BindingError::ReentrantMutation,
    )))
}

/// Wraps checked owner contention in the recording error channel.
fn capture_busy() -> CaptureError {
    CaptureError::Unavailable(BindingError::ReentrantMutation)
}

/// Forbids factory calls and installation on a permanently retired owner.
fn replacement_allowed(owner: &SheetOwner) -> Result<(), BindingError> {
    match owner.inspect(|_, _| ()) {
        Err(BindingError::RetiredInstance) => Err(BindingError::RetiredInstance),
        _ => Ok(()),
    }
}
