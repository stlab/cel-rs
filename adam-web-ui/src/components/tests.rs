//! Exercises numeric callbacks through mounted eval receivers and source-captured snapshots.
use super::number::{CommitPolicy, GesturePhase};
use super::*;
use crate::input::{InputError, NumberKind, NumericRange};
use dioxus::{
    core::{ElementId, Mutation},
    document::{Document, Eval, EvalError, Evaluator},
    prelude::*,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    task::{Context, Poll},
};

thread_local! {
    /// Retains renderer-owned channels independently of component implementation state.
    static SOURCES: RefCell<HashMap<usize, Rc<RefCell<SourceQueue>>>> = RefCell::default();
    /// Retains the upstream primitive's document-level pointer transport.
    static POINTER_SOURCE: RefCell<Option<Rc<RefCell<SourceQueue>>>> = const { RefCell::new(None) };
    /// Associates the mounted first slider with its element-local native receiver.
    static SLIDER_SOURCE: RefCell<Option<usize>> = const { RefCell::new(None) };
    /// Associates mounted slider targets with their capture-phase native receivers.
    static SLIDER_TARGETS: RefCell<HashMap<ElementId, usize>> = RefCell::default();
    /// Retains fixture source order across keyed slider remounts.
    static SLIDER_TOKENS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    /// Gates real upstream geometry futures independently of pointer transport.
    static SLIDER_GEOMETRY: RefCell<Option<Rc<RefCell<Gate>>>> = const { RefCell::new(None) };
}

/// Models the renderer's ordered JSON eval transport, including display/reset delivery.
#[derive(Default)]
struct SourceQueue {
    token: usize,
    sequence: u64,
    epoch: String,
    frames: VecDeque<serde_json::Value>,
    waker: Option<std::task::Waker>,
    value: String,
    composing: bool,
    closed: bool,
    fail_send: bool,
    drop_ack: bool,
    fail_recv: bool,
    pending_displays: Option<Vec<serde_json::Value>>,
}

impl SourceQueue {
    /// Enqueues an immutable source snapshot and wakes the component receiver.
    fn push(&mut self, action: &str, value: &str) {
        match action {
            "start" => self.composing = true,
            "end" | "cancel" | "blur" => self.composing = false,
            _ => {}
        }
        self.sequence += 1;
        if action != "slider" {
            self.value = value.to_string();
        }
        self.frames.push_back(serde_json::json!({
            "token":self.token.to_string(),"epoch":self.epoch,
            "sequence":self.sequence.to_string(),"session":"1","action":action,"value":value,
        }));
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// Delivers renderer messages to the actual component-scoped source receiver.
struct SourceReply(Rc<RefCell<SourceQueue>>);

impl Evaluator for SourceReply {
    /// Applies display/reset commands as the native event source would.
    fn send(&self, message: serde_json::Value) -> Result<(), EvalError> {
        let mut source = self.0.borrow_mut();
        if source.fail_send {
            return Err(EvalError::Unsupported);
        }
        match message["kind"].as_str() {
            Some("close") => source.closed = true,
            Some("reset") => {
                source.epoch = message["epoch"].as_str().unwrap().into();
                source.composing = false;
                if !source.drop_ack {
                    source.push("ready", message["value"].as_str().unwrap());
                }
            }
            Some("display") if source.pending_displays.is_some() => {
                source.pending_displays.as_mut().unwrap().push(message);
            }
            Some("display")
                if !source.composing
                    && message["sequence"].as_str() == Some(&source.sequence.to_string()) =>
            {
                source.value = message["value"].as_str().unwrap().into();
            }
            Some("display") => {}
            Some("slider") if message["epoch"].as_str() == Some(&source.epoch) => {
                source.push("slider", message["value"].as_str().unwrap());
            }
            Some("slider") => {}
            _ => return Err(EvalError::Unsupported),
        }
        Ok(())
    }

    /// Preserves asynchronous reception rather than completing a persistent eval.
    fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Result<serde_json::Value, EvalError>> {
        let mut source = self.0.borrow_mut();
        if source.fail_recv {
            return Poll::Ready(Err(EvalError::Unsupported));
        }
        if let Some(frame) = source.frames.pop_front() {
            Poll::Ready(Ok(frame))
        } else {
            source.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }

    /// Keeps the source evaluation alive until the component closes it.
    fn poll_join(&mut self, _: &mut Context<'_>) -> Poll<Result<serde_json::Value, EvalError>> {
        if self.0.borrow().closed {
            Poll::Ready(Ok(serde_json::Value::Null))
        } else {
            Poll::Pending
        }
    }
}

/// Runs real locale scripts in Node and models the renderer-owned persistent JSON channel.
#[derive(Default)]
pub(crate) struct NodeDocument {
    owner: generational_box::Owner,
    gate: Option<Rc<RefCell<Gate>>>,
}

/// Holds formatter transport replies until the test explicitly releases them.
#[derive(Default)]
struct Gate {
    held: bool,
    fail: bool,
    wakers: Vec<std::task::Waker>,
    script_match: Option<String>,
}

impl Gate {
    /// Releases pending replies and schedules their consumers.
    fn release(&mut self) {
        self.held = false;
        for waker in self.wakers.drain(..) {
            waker.wake();
        }
    }
}

impl Document for NodeDocument {
    /// Runs locale code with a single JSON message transport.
    fn eval(&self, script: String) -> Eval {
        if script.contains("window.addEventListener('pointerdown'") {
            let source = Rc::new(RefCell::new(SourceQueue::default()));
            POINTER_SOURCE.with(|slot| *slot.borrow_mut() = Some(source.clone()));
            return Eval::new(self.owner.insert(Box::new(SourceReply(source))));
        }
        if script.starts_with("/* adam-control-styles */") {
            return Eval::new(self.owner.insert(Box::new(Reply(
                None,
                None,
                Some(serde_json::Value::Null),
            ))));
        }
        if script.contains("setTimeout(() => resolve(null), 5000)") {
            return Eval::new(self.owner.insert(Box::new(Reply(
                None,
                None,
                Some(serde_json::Value::Null),
            ))));
        }
        if let Some((_, tail)) = script.rsplit_once("return await runNumericEvents(window, \"") {
            let token: usize = tail.split('"').next().unwrap().parse().unwrap();
            let source = Rc::new(RefCell::new(SourceQueue {
                token,
                epoch: "0".into(),
                ..Default::default()
            }));
            source.borrow_mut().push("ready", "12");
            SOURCES.with(|sources| sources.borrow_mut().insert(token, source.clone()));
            return Eval::new(self.owner.insert(Box::new(SourceReply(source))));
        }
        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(format!(
                "const messages=[];const returned=new Function('dioxus',{})({{send:x=>messages.push(x)}});console.log(JSON.stringify({{messages,returned}}));",
                serde_json::to_string(&script).unwrap()
            ))
            .output()
            .unwrap();
        let result = if output.status.success() {
            serde_json::from_slice(&output.stdout).ok()
        } else {
            None
        };
        let gate = script
            .contains("Ok: formatNumber(")
            .then(|| self.gate.clone())
            .flatten()
            .filter(|gate| {
                gate.borrow()
                    .script_match
                    .as_ref()
                    .is_none_or(|needle| script.contains(needle))
            });
        let message = result
            .as_ref()
            .and_then(|result: &serde_json::Value| result["messages"].get(0))
            .cloned();
        let returned = result.and_then(|result| result.get("returned").cloned());
        Eval::new(self.owner.insert(Box::new(Reply(message, gate, returned))))
    }

    /// Leaves head assets to the renderer rather than evaluating browser code in Node.
    fn create_link(&self, _: dioxus::document::LinkProps) {}

    /// Leaves head assets to the renderer rather than evaluating browser code in Node.
    fn create_style(&self, _: dioxus::document::StyleProps) {}
}

/// Supplies one script result, or a transport failure.
struct Reply(
    Option<serde_json::Value>,
    Option<Rc<RefCell<Gate>>>,
    Option<serde_json::Value>,
);

impl Evaluator for Reply {
    /// Rejects unused host messages.
    fn send(&self, _: serde_json::Value) -> Result<(), EvalError> {
        Err(EvalError::Unsupported)
    }

    /// Delivers the actual script result.
    fn poll_recv(
        &mut self,
        context: &mut Context<'_>,
    ) -> Poll<Result<serde_json::Value, EvalError>> {
        if let Some(gate) = &self.1 {
            let mut gate = gate.borrow_mut();
            if gate.fail {
                return Poll::Ready(Err(EvalError::Unsupported));
            }
            if gate.held {
                gate.wakers.push(context.waker().clone());
                return Poll::Pending;
            }
        }
        Poll::Ready(self.0.take().ok_or(EvalError::Unsupported))
    }

    /// Completes evaluation.
    fn poll_join(&mut self, _: &mut Context<'_>) -> Poll<Result<serde_json::Value, EvalError>> {
        Poll::Ready(self.2.take().ok_or(EvalError::Unsupported))
    }
}

/// A pending formatter cannot overwrite a newer incomplete native draft.
#[tokio::test]
async fn delayed_formatting_keeps_newer_incomplete_draft() {
    let gate = Rc::new(RefCell::new(Gate::default()));
    let document = Rc::new(NodeDocument {
        owner: Default::default(),
        gate: Some(gate.clone()),
    });
    let (mut dom, observed, id) = mount_config(false, NumberKind::F64, false, document);
    settle(&mut dom).await;
    gate.borrow_mut().held = true;
    let mut value = observed.borrow().controls.unwrap().value;
    value.set(Some("1234.5".into()));
    settle(&mut dom).await;
    assert!(
        !gate.borrow().wakers.is_empty(),
        "formatter actually suspended"
    );
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "-");
    gate.borrow_mut().release();
    settle(&mut dom).await;
    assert_display(id, "-");
    assert!(observed.borrow().writes.is_empty());
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_display(id, "1,234.5");
}

/// Mounts one official wrapper with a callback that reports its actual interaction.
fn official_host(which: u8) -> Element {
    let observed: Rc<RefCell<Observed>> = consume_context();
    match which {
        0 => {
            rsx! { Theme { Button { onclick: move |_| observed.borrow_mut().writes.push(Some("clicked".into())), "Action" } } }
        }
        1 => {
            rsx! { Theme { Checkbox { aria_label: "Enabled", on_checked_change: move |v: dioxus_primitives::checkbox::CheckboxState| observed.borrow_mut().writes.push(Some(format!("{v:?}"))) } } }
        }
        2 => {
            rsx! { Theme { Switch { aria_label: "Enabled", on_checked_change: move |v: bool| observed.borrow_mut().writes.push(Some(v.to_string())) } } }
        }
        3 => {
            rsx! { Theme { Slider { label: Some("Zoom".to_string()), value: Some(5.0), on_value_change: move |v: f64| observed.borrow_mut().writes.push(Some(v.to_string())) } } }
        }
        4 => {
            rsx! { Theme { RangeSlider { label: Some("Interval".to_string()), on_value_change: move |_| observed.borrow_mut().writes.push(Some("range".into())) } } }
        }
        _ => {
            rsx! { Theme { Label { html_for: "named", "Named" } Input { id: "named" } Separator { decorative: false } } }
        }
    }
}

/// Every imported wrapper preserves native interaction or its accessible structural role.
#[tokio::test]
async fn official_controls_keep_callbacks_and_semantics() {
    for which in 0..6 {
        let observed = Rc::new(RefCell::new(Observed::default()));
        let mut dom = VirtualDom::new_with_props(official_host, which);
        dom.provide_root_context(observed.clone());
        dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
        let mutations = dom.rebuild_to_vec();
        settle(&mut dom).await;
        if which == 5 {
            let html = dioxus_ssr::render(&dom);
            assert!(html.contains("for=\"named\"") && html.contains("id=\"named\""));
            assert!(html.contains("role=\"separator\""));
            continue;
        }
        let target = mutations
            .edits
            .into_iter()
            .find_map(|mutation| match mutation {
                Mutation::NewEventListener { name, id }
                    if name == if which < 3 { "click" } else { "keydown" } =>
                {
                    Some(id)
                }
                _ => None,
            })
            .expect("wrapper registers its interactive primitive");
        if which < 3 {
            dioxus_html::set_event_converter(Box::new(dioxus_html::SerializedHtmlEventConverter));
            dom.runtime().handle_event(
                "click",
                Event::new(
                    Rc::new(dioxus_html::PlatformEventData::new(Box::new(
                        dioxus_html::SerializedMouseData::default(),
                    ))),
                    true,
                )
                .into_any(),
                target,
            );
        } else {
            arrow_up(&mut dom, target);
        }
        assert_eq!(observed.borrow().writes.len(), 1, "control {which}");
    }
}
/// Captures only consumer-visible state and writes from the mounted controls.
#[derive(Clone, Copy)]
struct Controls {
    value: Signal<Option<String>>,
    disabled: Signal<bool>,
    readonly: Signal<bool>,
    invalid: Signal<bool>,
    range: Signal<Option<NumericRange>>,
    locale: Signal<Option<String>>,
    policy: Signal<CommitPolicy>,
    fraction_digits: Signal<Option<u8>>,
    reset_revision: Signal<u64>,
}

/// Shares fixture observations with the owning test.
#[derive(Default)]
struct Observed {
    controls: Option<Controls>,
    writes: Vec<Option<String>>,
    errors: Vec<InputError>,
    gestures: Vec<GesturePhase>,
    sheet: Option<crate::binding::SheetHandle>,
    changes: Vec<crate::binding::ModelChange>,
    outcomes: Vec<crate::binding::HostOutcome>,
}

/// Restores an invalid entered draft immediately without duplicating reports or submissions.
#[tokio::test]
async fn mounted_invalid_enter_restores_model_and_repeated_enter_blur_do_not_submit() {
    let (mut dom, observed, id) = mount_config(
        false,
        NumberKind::F64,
        false,
        Rc::new(NodeDocument::default()),
    );
    let mut controls = observed.borrow().controls.unwrap();
    controls.policy.set(CommitPolicy::OnCommit);
    controls.fraction_digits.set(Some(2));
    controls.value.set(Some("7".into()));
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "-");
    focus(&mut dom, id, "commit");
    settle(&mut dom).await;
    assert_display(id, "7.00");
    assert_eq!(
        observed.borrow().errors,
        vec![InputError::Lexical("-".into())]
    );
    focus(&mut dom, id, "commit");
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_display(id, "7.00");
    assert_eq!(
        observed.borrow().errors,
        vec![InputError::Lexical("-".into())]
    );
    assert!(observed.borrow().writes.is_empty());
}

/// Mounts a history-enabled bound editor with deferred text commits.
fn bound_host() -> Element {
    use crate::binding::*;
    let observed: Rc<RefCell<Observed>> = consume_context();
    let events = observed.clone();
    let sheet = use_sheet(
        Rc::new(|| crate::build_sheet("sheet s { cell x: f64 = 1.0; }", "bound.adm2")),
        SheetOptions { history: true },
        EventHandler::new(move |event: SheetEvent| {
            if let Some(change) = event.change {
                events.borrow_mut().changes.push(change);
            }
        }),
    )
    .unwrap();
    observed.borrow_mut().sheet = Some(sheet);
    rsx! { Theme { EditNumber { bind: sheet.cell("x"), commit_policy: CommitPolicy::OnCommit, fraction_digits: 2 } } }
}

/// Exercises draft resets and repeated keyboard preview transactions through the bound control.
#[tokio::test]
async fn mounted_binding_groups_repeated_steps_and_undo_discards_dirty_draft() {
    use crate::binding::ModelChange;
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(bound_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let id = dom
        .rebuild_to_vec()
        .edits
        .into_iter()
        .find_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "data-adam-number-source",
                value: dioxus::core::AttributeValue::Text(token),
                ..
            } => Some(ElementId(token.parse().unwrap())),
            _ => None,
        })
        .unwrap();
    settle(&mut dom).await;
    let sheet = observed.borrow().sheet.unwrap();
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "50");
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    focus(&mut dom, id, "commit");
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "50");
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "999");
    sheet.undo().unwrap();
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_display(id, "1.00");
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    observed.borrow_mut().changes.clear();
    focus(&mut dom, id, "gesture_begin");
    for expected in ["2", "3", "4"] {
        focus(&mut dom, id, "up");
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, expected);
    }
    focus(&mut dom, id, "gesture_commit");
    {
        let observed = observed.borrow();
        assert!(
            matches!(observed.changes.as_slice(), [ModelChange::Preview, ModelChange::Preview,
            ModelChange::Preview, ModelChange::Committed { transactions, .. }] if transactions.len() == 3)
        );
    }
    sheet.undo().unwrap();
    settle(&mut dom).await;
    assert_display(id, "1.00");
    sheet.redo().unwrap();
    settle(&mut dom).await;
    assert_display(id, "4.00");
    focus(&mut dom, id, "gesture_begin");
    focus(&mut dom, id, "up");
    settle(&mut dom).await;
    frame(&mut dom, id, "fatal", "");
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "4");
    drop(dom);
    assert!(matches!(
        observed.borrow().changes.last(),
        Some(ModelChange::GestureCancelled)
    ));
}

/// Dispatches a pointer boundary to a mounted gesture wrapper.
fn pointer(dom: &VirtualDom, id: ElementId, name: &'static str) {
    pointer_at(dom, id, name, 0.0);
}

/// Dispatches a primary pointer at a viewport coordinate to the real upstream handler.
fn pointer_at(dom: &VirtualDom, id: ElementId, name: &'static str, x: f64) {
    pointer_at_id(dom, id, name, x, 1);
}

/// Dispatches a pointer, including a distinct nonprimary touch, to the upstream slider.
fn pointer_at_id(dom: &VirtualDom, id: ElementId, name: &'static str, x: f64, pointer_id: i32) {
    let action = match name {
        "pointerdown" => Some("gesture_begin"),
        "pointerup" => Some("gesture_commit"),
        "pointercancel" | "lostpointercapture" => Some("escape"),
        _ => None,
    };
    if let Some(action) = action
        && let Some(token) = SLIDER_TARGETS.with(|targets| targets.borrow().get(&id).copied())
    {
        numeric_slider_frame(token, action);
    }
    pointer_event_at_id(dom, id, name, x, pointer_id);
}

/// Dispatches renderer pointer data independently of native-channel delivery.
fn pointer_event_at_id(
    dom: &VirtualDom,
    id: ElementId,
    name: &'static str,
    x: f64,
    pointer_id: i32,
) {
    dioxus_html::set_event_converter(Box::new(dioxus_html::SerializedHtmlEventConverter));
    let mut data = serde_json::to_value(dioxus_html::SerializedMouseData::default()).unwrap();
    let serde_json::Value::Object(fields) = serde_json::json!({
        "pointer_id":pointer_id, "width":1.0, "height":1.0, "pressure":0.0, "tangential_pressure":0.0,
        "tilt_x":0, "tilt_y":0, "twist":0,
        "pointer_type":if pointer_id == 1 { "mouse" } else { "touch" },
        "is_primary":pointer_id == 1,
        "client_x":x, "client_y":0.0, "button":0, "buttons":1,
    }) else {
        unreachable!("pointer fields form an object")
    };
    data.as_object_mut().unwrap().extend(fields);
    let data: dioxus_html::SerializedPointerData = serde_json::from_value(data).unwrap();
    dom.runtime().handle_event(
        name,
        Event::new(
            Rc::new(dioxus_html::PlatformEventData::new(Box::new(data))),
            true,
        ),
        id,
    );
}

/// Supplies a fixed viewport rectangle without replacing slider behavior.
struct SliderBacking(Option<Rc<RefCell<Gate>>>);

impl dioxus_html::RenderedElementBacking for SliderBacking {
    /// Exposes the renderer backing for downcasts.
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// Reports a 100-pixel track so coordinates equal the 0..100 domain.
    fn get_client_rect(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = dioxus_html::MountedResult<dioxus_html::geometry::PixelsRect>,
                >,
        >,
    > {
        let gate = self.0.clone();
        Box::pin(async move {
            std::future::poll_fn(|cx| {
                if let Some(gate) = &gate {
                    let mut gate = gate.borrow_mut();
                    if gate.held {
                        gate.wakers.push(cx.waker().clone());
                        return Poll::Pending;
                    }
                }
                Poll::Ready(())
            })
            .await;
            Ok(dioxus_html::geometry::PixelsRect::from_size(
                dioxus_html::geometry::PixelsSize::new(100.0, 10.0),
            ))
        })
    }
}

/// Forwards serialized events while providing renderer geometry for mount events.
struct SliderEventConverter;

/// Generates unchanged serialized conversions for non-mount events.
macro_rules! serialized_conversions {
    ($($method:ident => $data:ident),* $(,)?) => {$(
        /// Converts renderer data through the standard serialized adapter.
        fn $method(&self, event: &dioxus_html::PlatformEventData) -> dioxus_html::$data {
            dioxus_html::HtmlEventConverter::$method(&dioxus_html::SerializedHtmlEventConverter, event)
        }
    )*};
}

impl dioxus_html::HtmlEventConverter for SliderEventConverter {
    /// Supplies geometry to the upstream movement hook.
    fn convert_mounted_data(&self, _: &dioxus_html::PlatformEventData) -> MountedData {
        MountedData::new(SliderBacking(
            SLIDER_GEOMETRY.with(|gate| gate.borrow().clone()),
        ))
    }

    serialized_conversions! {
        convert_animation_data => AnimationData, convert_cancel_data => CancelData,
        convert_clipboard_data => ClipboardData, convert_composition_data => CompositionData,
        convert_drag_data => DragData, convert_focus_data => FocusData,
        convert_form_data => FormData, convert_image_data => ImageData,
        convert_keyboard_data => KeyboardData, convert_media_data => MediaData,
        convert_mouse_data => MouseData, convert_pointer_data => PointerData,
        convert_resize_data => ResizeData, convert_scroll_data => ScrollData,
        convert_selection_data => SelectionData, convert_toggle_data => ToggleData,
        convert_touch_data => TouchData, convert_transition_data => TransitionData,
        convert_visible_data => VisibleData, convert_wheel_data => WheelData,
    }
}

/// Delivers the document's pointer movement stream to the upstream primitive.
fn pointer_frame(action: &str, x: f64) {
    pointer_transport_frame(action, x, 1);
    if action == "up" {
        slider_source_frame("gesture_commit");
    }
}

/// Delivers one identified pointer's global frame without a local wrapper event.
fn pointer_transport_frame(action: &str, x: f64, pointer_id: i32) {
    POINTER_SOURCE.with(|slot| {
        let source = slot.borrow().as_ref().unwrap().clone();
        let mut source = source.borrow_mut();
        source
            .frames
            .push_back(serde_json::json!([action, [pointer_id, x, 0.0]]));
        if let Some(waker) = source.waker.take() {
            waker.wake();
        }
    });
}

/// Routes the native slider listener's frame through the mounted numeric channel.
fn slider_source_frame(action: &str) {
    SLIDER_SOURCE.with(|token| {
        if let Some(token) = *token.borrow() {
            numeric_slider_frame(token, action);
        }
    });
}

/// Delivers one capture-phase frame to the selected mounted numeric channel.
fn numeric_slider_frame(token: usize, action: &str) {
    SOURCES.with(|sources| {
        if let Some(source) = sources.borrow().get(&token)
            && !source.borrow().closed
        {
            source.borrow_mut().push(action, "");
        }
    });
}

/// Links the slider-only fixtures' native inputs, handles, and upstream targets.
///
/// - Complexity: O(renderer mutations) time and space.
fn index_slider_targets(mutations: &dioxus::core::Mutations) {
    let tokens: Vec<usize> = mutations
        .edits
        .iter()
        .filter_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "data-adam-number-source",
                value: dioxus::core::AttributeValue::Text(token),
                ..
            } => Some(token.parse().unwrap()),
            _ => None,
        })
        .collect();
    if !tokens.is_empty() {
        SLIDER_TOKENS.with(|previous| *previous.borrow_mut() = tokens);
        SLIDER_TARGETS.with(|targets| targets.borrow_mut().clear());
    }
    for attribute in ["data-adam-slider-handle", "aria-valuenow", "resize"] {
        let targets = mutations
            .edits
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetAttribute { name, id, .. } if *name == attribute => Some(*id),
                Mutation::NewEventListener { name, id }
                    if name == "resize" && attribute == "resize" =>
                {
                    Some(*id)
                }
                _ => None,
            });
        SLIDER_TOKENS.with(|tokens| {
            SLIDER_TARGETS.with(|indexed| {
                indexed
                    .borrow_mut()
                    .extend(targets.zip(tokens.borrow().iter().copied()))
            });
        });
    }
}

/// Mounts the first upstream slider's geometry and returns its group and thumb.
fn mount_slider(dom: &VirtualDom, mutations: &dioxus::core::Mutations) -> (ElementId, ElementId) {
    index_slider_targets(mutations);
    if let Some(token) = mutations.edits.iter().find_map(|mutation| match mutation {
        Mutation::SetAttribute {
            name: "data-adam-number-source",
            value: dioxus::core::AttributeValue::Text(token),
            ..
        } => Some(token.parse().unwrap()),
        _ => None,
    }) {
        SLIDER_SOURCE.with(|source| *source.borrow_mut() = Some(token));
    }
    let group = mutations
        .edits
        .iter()
        .find_map(|m| match m {
            Mutation::NewEventListener { name, id } if name == "resize" => Some(*id),
            _ => None,
        })
        .unwrap();
    let thumb = mutations
        .edits
        .iter()
        .find_map(|m| match m {
            Mutation::SetAttribute {
                name: "aria-valuenow",
                id,
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap();
    dioxus_html::set_event_converter(Box::new(SliderEventConverter));
    dom.runtime().handle_event(
        "mounted",
        Event::new(
            Rc::new(dioxus_html::PlatformEventData::new(Box::new(()))),
            false,
        ),
        group,
    );
    (group, thumb)
}

/// Synchronizes slider values with native text after a focused edit ends.
#[tokio::test]
async fn mounted_slider_updates_native_text_after_field_edit() {
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(overlapping_slider_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let mutations = dom.rebuild_to_vec();
    mount_slider(&dom, &mutations);
    settle(&mut dom).await;
    let id = ElementId(SLIDER_SOURCE.with(|source| source.borrow().unwrap()));
    let sheet = observed.borrow().sheet.unwrap();
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "7");
    settle(&mut dom).await;
    focus(&mut dom, id, "blur");
    frame(&mut dom, id, "gesture_begin", "7");
    settle(&mut dom).await;
    SOURCES.with(|sources| {
        sources.borrow()[&id.0].borrow_mut().pending_displays = Some(Vec::new());
    });
    frame(&mut dom, id, "slider", "65");
    settle(&mut dom).await;
    SOURCES.with(|sources| {
        let sources = sources.borrow();
        let mut source = sources[&id.0].borrow_mut();
        source.push("slider", "65");
        source.push("slider", "65");
        source.push("gesture_commit", "7");
    });
    settle(&mut dom).await;
    let source = SOURCES.with(|sources| sources.borrow()[&id.0].clone());
    let displays = source.borrow_mut().pending_displays.take().unwrap();
    assert!(!displays.is_empty());
    for display in displays {
        SourceReply(source.clone()).send(display).unwrap();
    }
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
    assert_display(id, "65");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "7");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
}

/// Cancels actual pointer-driven values without committing rollback echoes or losing redo.
#[tokio::test]
async fn mounted_slider_pointer_escape_retires_drag_and_preserves_redo() {
    use crate::binding::ModelChange;
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(overlapping_slider_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let mutations = dom.rebuild_to_vec();
    let (mut group, mut thumb) = mount_slider(&dom, &mutations);
    let wrapper = mutations
        .edits
        .iter()
        .find_map(|m| match m {
            Mutation::SetAttribute {
                name: "data-adam-slider-handle",
                id,
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap();
    settle(&mut dom).await;
    let sheet = observed.borrow().sheet.unwrap();
    pointer_at(&dom, group, "pointerdown", 20.0);
    settle(&mut dom).await;
    pointer_frame("move", 65.0);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
    assert!(!sheet.can_undo().unwrap());
    pointer_frame("up", 65.0);
    settle(&mut dom).await;
    assert!(sheet.undo().unwrap());
    let mutations = dom.render_immediate_to_vec();
    if mutations
        .edits
        .iter()
        .any(|m| matches!(m, Mutation::NewEventListener { name, .. } if name == "resize"))
    {
        (group, thumb) = mount_slider(&dom, &mutations);
    }
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.can_redo().unwrap());
    pointer_at(&dom, group, "pointerdown", 20.0);
    settle(&mut dom).await;
    pointer_frame("move", 45.0);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "45");
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.can_redo().unwrap());
    slider_key(&dom, thumb, "keydown", Key::Escape);
    settle(&mut dom).await;
    slider_key(&dom, wrapper, "keyup", Key::Escape);
    settle(&mut dom).await;
    assert_eq!(
        sheet.cell("x").view().unwrap().text,
        "1",
        "Escape reopened the preview"
    );
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.can_redo().unwrap());
    pointer_frame("move", 80.0);
    settle(&mut dom).await;
    pointer_frame("up", 80.0);
    pointer(&dom, wrapper, "pointerup");
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.can_redo().unwrap());
    assert!(matches!(
        observed.borrow().changes.last(),
        Some(ModelChange::GestureCancelled)
    ));
    assert!(sheet.redo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
    let mutations = dom.render_immediate_to_vec();
    let (_, thumb) = mount_slider(&dom, &mutations);
    settle(&mut dom).await;
    for expected in ["66", "67"] {
        slider_key(&dom, thumb, "keydown", Key::ArrowUp);
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, expected);
    }
    slider_key(&dom, thumb, "keyup", Key::ArrowUp);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "67");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
}

/// Commits a released track click after its real upstream geometry future completes.
#[tokio::test]
async fn mounted_slider_release_before_geometry_commits_without_stranding_preview() {
    use crate::binding::{CellEdit, ModelChange, UpdateOrigin};
    let gate = Rc::new(RefCell::new(Gate::default()));
    SLIDER_GEOMETRY.with(|geometry| *geometry.borrow_mut() = Some(gate.clone()));
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(overlapping_slider_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let mutations = dom.rebuild_to_vec();
    let (group, _) = mount_slider(&dom, &mutations);
    settle(&mut dom).await;
    let sheet = observed.borrow().sheet.unwrap();
    sheet.start_recording("delay/v1".into(), &["x"]).unwrap();
    gate.borrow_mut().held = true;
    pointer_at(&dom, group, "pointerdown", 65.0);
    settle(&mut dom).await;
    assert!(
        !gate.borrow().wakers.is_empty(),
        "geometry did not genuinely suspend"
    );
    pointer_frame("up", 65.0);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    gate.borrow_mut().release();
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
    assert!(
        sheet.can_undo().unwrap(),
        "released click was left as a preview"
    );
    assert_eq!(sheet.last_recording().unwrap().values[0].canonical, "65");
    {
        let events = observed.borrow();
        let commits: Vec<_> = events
            .changes
            .iter()
            .filter_map(|change| match change {
                ModelChange::Committed { transactions, .. } => Some(transactions),
                _ => None,
            })
            .collect();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].len(), 1);
        assert_eq!(commits[0][0][0].canonical, "65");
    }
    pointer_at(&dom, group, "pointerdown", 10.0);
    settle(&mut dom).await;
    pointer_frame("up", 10.0);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "10");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
    sheet.apply(
        &[CellEdit {
            key: "y".into(),
            canonical: "9".into(),
        }],
        UpdateOrigin::User,
    );
    assert_eq!(
        sheet.cell("y").view().unwrap().text,
        "9",
        "unrelated edit was blocked"
    );
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("y").view().unwrap().text, "2");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(sheet.redo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "65");
    assert!(sheet.redo().unwrap());
    assert_eq!(sheet.cell("y").view().unwrap().text, "9");
    drop(dom);
    SLIDER_GEOMETRY.with(|geometry| geometry.borrow_mut().take());
}

/// Retires pending initial geometry on Escape and host reset without consuming redo.
#[tokio::test]
async fn mounted_slider_pending_geometry_cancel_and_reset_preserve_redo() {
    for escape in [true, false] {
        let gate = Rc::new(RefCell::new(Gate::default()));
        SLIDER_GEOMETRY.with(|geometry| *geometry.borrow_mut() = Some(gate.clone()));
        let observed = Rc::new(RefCell::new(Observed::default()));
        let mut dom = VirtualDom::new(overlapping_slider_host);
        dom.provide_root_context(observed.clone());
        dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
        let mutations = dom.rebuild_to_vec();
        let (group, thumb) = mount_slider(&dom, &mutations);
        settle(&mut dom).await;
        let sheet = observed.borrow().sheet.unwrap();
        sheet.cell("x").submit("30".into());
        assert!(sheet.undo().unwrap());
        let mutations = dom.render_immediate_to_vec();
        let (group, thumb) = if mutations.edits.iter().any(|m| {
            matches!(m,
            Mutation::NewEventListener { name, .. } if name == "resize")
        }) {
            mount_slider(&dom, &mutations)
        } else {
            (group, thumb)
        };
        settle(&mut dom).await;
        gate.borrow_mut().held = true;
        pointer_at(&dom, group, "pointerdown", 65.0);
        settle(&mut dom).await;
        assert!(!gate.borrow().wakers.is_empty());
        if escape {
            slider_key(&dom, thumb, "keydown", Key::Escape);
        } else {
            assert!(!sheet.undo().unwrap());
        }
        settle(&mut dom).await;
        gate.borrow_mut().release();
        settle(&mut dom).await;
        pointer_frame("up", 65.0);
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "1");
        assert!(!sheet.can_undo().unwrap());
        assert!(sheet.can_redo().unwrap());
        assert!(sheet.redo().unwrap());
        assert_eq!(sheet.cell("x").view().unwrap().text, "30");
        drop(dom);
        SLIDER_GEOMETRY.with(|geometry| geometry.borrow_mut().take());
    }
}

/// Keeps a rejected slider's resumed geometry out of a still-active owner's preview.
#[tokio::test]
async fn mounted_rejected_slider_geometry_cannot_contaminate_active_owner() {
    rejected_slider_geometry(false).await;
}

/// Keeps a rejected slider's resumed geometry out of history after its owner commits.
#[tokio::test]
async fn mounted_rejected_slider_geometry_cannot_commit_after_owner_finishes() {
    rejected_slider_geometry(true).await;
}

/// Exercises a rejected nonprimary pointer whose real upstream geometry outlives release.
async fn rejected_slider_geometry(finish_owner: bool) {
    use crate::binding::{BindingError, HostOutcome, HostRejection, ModelChange};
    let gate = Rc::new(RefCell::new(Gate::default()));
    SLIDER_GEOMETRY.with(|geometry| *geometry.borrow_mut() = Some(gate.clone()));
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(overlapping_slider_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let mutations = dom.rebuild_to_vec();
    mount_slider(&dom, &mutations);
    let groups: Vec<_> = mutations
        .edits
        .iter()
        .filter_map(|mutation| match mutation {
            Mutation::NewEventListener { name, id } if name == "resize" => Some(*id),
            _ => None,
        })
        .collect();
    let tokens = SLIDER_TOKENS.with(|tokens| [tokens.borrow()[0], tokens.borrow()[1]]);
    dioxus_html::set_event_converter(Box::new(SliderEventConverter));
    dom.runtime().handle_event(
        "mounted",
        Event::new(
            Rc::new(dioxus_html::PlatformEventData::new(Box::new(()))),
            false,
        ),
        groups[1],
    );
    settle(&mut dom).await;
    let sheet = observed.borrow().sheet.unwrap();
    sheet
        .start_recording("rejected-delay/v1".into(), &["x"])
        .unwrap();
    pointer_at(&dom, groups[0], "pointerdown", 20.0);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "20");
    assert!(!sheet.can_undo().unwrap());
    gate.borrow_mut().held = true;
    // Native capture and renderer geometry use independent asynchronous transports.
    // Deliver admission after the upstream task has genuinely suspended.
    pointer_event_at_id(&dom, groups[1], "pointerdown", 65.0, 2);
    settle(&mut dom).await;
    assert!(
        !gate.borrow().wakers.is_empty(),
        "rejected slider geometry did not suspend"
    );
    numeric_slider_frame(tokens[1], "gesture_begin");
    settle(&mut dom).await;
    assert!(
        observed.borrow().outcomes.iter().any(|outcome| matches!(
            outcome,
            HostOutcome::Rejected(HostRejection::Binding(BindingError::GestureInProgress))
        )),
        "second slider wasn't rejected: {:?}",
        observed.borrow().outcomes
    );
    pointer_transport_frame("up", 65.0, 2);
    numeric_slider_frame(tokens[1], "gesture_commit");
    settle(&mut dom).await;
    if finish_owner {
        pointer_transport_frame("up", 20.0, 1);
        numeric_slider_frame(tokens[0], "gesture_commit");
        settle(&mut dom).await;
    }
    let changes_before = observed.borrow().changes.len();
    gate.borrow_mut().release();
    settle(&mut dom).await;
    assert_eq!(
        sheet.cell("x").view().unwrap().text,
        "20",
        "rejected delayed value overwrote its admitted owner"
    );
    assert_eq!(
        observed.borrow().changes.len(),
        changes_before,
        "rejected completion notified the host"
    );
    if !finish_owner {
        assert!(!sheet.can_undo().unwrap());
        assert!(sheet.last_recording().is_none());
        pointer_transport_frame("up", 20.0, 1);
        numeric_slider_frame(tokens[0], "gesture_commit");
        settle(&mut dom).await;
    }
    {
        let events = observed.borrow();
        let commits: Vec<_> = events
            .changes
            .iter()
            .filter_map(|change| match change {
                ModelChange::Committed { transactions, .. } => Some(transactions),
                _ => None,
            })
            .collect();
        assert_eq!(commits.len(), 1);
        assert!(!commits[0].is_empty());
        assert!(
            commits[0]
                .iter()
                .flatten()
                .all(|edit| edit.key == "x" && edit.canonical == "20")
        );
    }
    assert_eq!(sheet.last_recording().unwrap().values[0].canonical, "20");
    numeric_slider_frame(tokens[1], "gesture_begin");
    numeric_slider_frame(tokens[1], "up");
    numeric_slider_frame(tokens[1], "gesture_commit");
    settle(&mut dom).await;
    assert_eq!(
        sheet.cell("x").view().unwrap().text,
        "21",
        "rejection poisoned the next admitted interaction"
    );
    assert_eq!(sheet.last_recording().unwrap().values[0].canonical, "21");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "20");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.redo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "20");
    assert!(sheet.redo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "21");
    drop(dom);
    SLIDER_GEOMETRY.with(|geometry| geometry.borrow_mut().take());
}

/// Cancels admission and reports a failed slider aspiration transport without blocking other cells.
#[tokio::test]
async fn mounted_slider_value_transport_failure_cancels_admission() {
    use crate::binding::{CellEdit, HostOutcome, HostRejection, ModelChange, UpdateOrigin};
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(overlapping_slider_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let mutations = dom.rebuild_to_vec();
    let (group, _) = mount_slider(&dom, &mutations);
    settle(&mut dom).await;
    let sheet = observed.borrow().sheet.unwrap();
    SLIDER_SOURCE.with(|token| {
        SOURCES.with(|sources| {
            sources.borrow()[&token.borrow().unwrap()]
                .borrow_mut()
                .fail_send = true;
        });
    });
    pointer_at(&dom, group, "pointerdown", 65.0);
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    assert!(observed.borrow().outcomes.iter().any(|outcome| matches!(
        outcome,
        HostOutcome::Rejected(HostRejection::Input(InputError::EventSource(_)))
    )));
    assert!(
        observed
            .borrow()
            .changes
            .iter()
            .any(|change| matches!(change, ModelChange::GestureCancelled))
    );
    sheet.apply(
        &[CellEdit {
            key: "y".into(),
            canonical: "9".into(),
        }],
        UpdateOrigin::User,
    );
    assert_eq!(sheet.cell("y").view().unwrap().text, "9");
}

/// Steps a deferred draft once per key and never resubmits old text on blur.
#[tokio::test]
async fn mounted_dirty_commit_draft_steps_then_blurs_or_cancels() {
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(bound_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
    let id = dom
        .rebuild_to_vec()
        .edits
        .into_iter()
        .find_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "data-adam-number-source",
                value: dioxus::core::AttributeValue::Text(token),
                ..
            } => Some(ElementId(token.parse().unwrap())),
            _ => None,
        })
        .unwrap();
    settle(&mut dom).await;
    let sheet = observed.borrow().sheet.unwrap();
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "50");
    focus(&mut dom, id, "gesture_begin");
    for expected in ["51", "52"] {
        focus(&mut dom, id, "up");
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, expected);
    }
    focus(&mut dom, id, "gesture_commit");
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "52");
    assert_display(id, "52.00");
    assert!(sheet.undo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "70");
    focus(&mut dom, id, "gesture_begin");
    focus(&mut dom, id, "up");
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "71");
    focus(&mut dom, id, "escape");
    focus(&mut dom, id, "gesture_commit");
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.redo().unwrap());
    assert_eq!(sheet.cell("x").view().unwrap().text, "52");
}

/// Mounts two separately owned sliders for the same history-enabled cell.
fn overlapping_slider_host() -> Element {
    use crate::binding::*;
    let observed: Rc<RefCell<Observed>> = consume_context();
    let events = observed.clone();
    let sheet = use_sheet(
        Rc::new(|| {
            crate::build_sheet(
                "sheet s { cell x: f64 = 1.0 filter 0.0..=100.0; cell y: f64 = 2.0; }",
                "overlap.adm2",
            )
        }),
        SheetOptions { history: true },
        EventHandler::new(move |event: SheetEvent| {
            let mut observed = events.borrow_mut();
            observed.outcomes.push(event.outcome);
            if let Some(change) = event.change {
                observed.changes.push(change);
            }
        }),
    )
    .unwrap();
    observed.borrow_mut().sheet = Some(sheet);
    rsx! { Theme {
        crate::binding::EditSlider { bind: sheet.cell("x"), label: "A" }
        crate::binding::EditSlider { bind: sheet.cell("x"), label: "B" }
    } }
}

/// Captures slider arrows natively and dispatches other keys to the upstream slider.
fn slider_key(dom: &VirtualDom, id: ElementId, name: &'static str, key: Key) {
    use dioxus_html::{Code, Location, Modifiers};
    if let Some(token) = SLIDER_TARGETS.with(|targets| targets.borrow().get(&id).copied()) {
        if matches!(
            key,
            Key::ArrowUp | Key::ArrowRight | Key::ArrowDown | Key::ArrowLeft
        ) {
            if name == "keydown" {
                numeric_slider_frame(token, "gesture_begin");
                numeric_slider_frame(
                    token,
                    if matches!(key, Key::ArrowUp | Key::ArrowRight) {
                        "up"
                    } else {
                        "down"
                    },
                );
            } else if name == "keyup" {
                numeric_slider_frame(token, "gesture_commit");
            }
            return;
        }
        if name == "keydown" && key == Key::Escape {
            numeric_slider_frame(token, "escape");
        }
    }
    dioxus_html::set_event_converter(Box::new(dioxus_html::SerializedHtmlEventConverter));
    let data = dioxus_html::SerializedKeyboardData::new(
        key,
        Code::Unidentified,
        Location::Standard,
        false,
        Modifiers::empty(),
        false,
    );
    dom.runtime().handle_event(
        name,
        Event::new(
            Rc::new(dioxus_html::PlatformEventData::new(Box::new(data))),
            true,
        )
        .into_any(),
        id,
    );
}

/// Rejects a second slider's values and terminals without finishing the admitted gesture.
#[tokio::test]
async fn mounted_same_key_slider_overlap_cannot_preview_or_finish_owner_gesture() {
    use crate::binding::{BindingError, CellEdit, HostOutcome, HostRejection, ModelChange};
    for terminal in ["pointerup", "pointercancel", "escape"] {
        let observed = Rc::new(RefCell::new(Observed::default()));
        let mut dom = VirtualDom::new(overlapping_slider_host);
        dom.provide_root_context(observed.clone());
        dom.provide_root_context(Rc::new(NodeDocument::default()) as Rc<dyn Document>);
        let mutations = dom.rebuild_to_vec();
        index_slider_targets(&mutations);
        let wrappers: Vec<_> = mutations
            .edits
            .iter()
            .filter_map(|m| match m {
                Mutation::SetAttribute {
                    name: "data-adam-slider-handle",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        let mut sliders: Vec<_> = mutations
            .edits
            .iter()
            .filter_map(|m| match m {
                Mutation::SetAttribute {
                    name: "aria-valuenow",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(wrappers.len(), 2);
        assert_eq!(sliders.len(), 2);
        settle(&mut dom).await;
        let sheet = observed.borrow().sheet.unwrap();
        sheet.start_recording("s/v1".into(), &["x"]).unwrap();
        observed.borrow_mut().changes.clear();
        observed.borrow_mut().outcomes.clear();
        pointer(&dom, wrappers[0], "pointerdown");
        slider_key(&dom, sliders[0], "keydown", Key::ArrowUp);
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "2");
        assert!(!sheet.can_undo().unwrap());
        assert!(sheet.last_recording().is_none());
        pointer(&dom, wrappers[1], "pointerdown");
        slider_key(&dom, sliders[1], "keydown", Key::ArrowUp);
        settle(&mut dom).await;
        assert_eq!(
            sheet.cell("x").view().unwrap().text,
            "2",
            "rejected B changed A"
        );
        assert!(matches!(
            observed.borrow().outcomes.last(),
            Some(HostOutcome::Rejected(HostRejection::Binding(
                BindingError::GestureInProgress
            )))
        ));
        if terminal == "escape" {
            slider_key(&dom, wrappers[1], "keydown", Key::Escape);
        } else {
            pointer(&dom, wrappers[1], terminal);
        }
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "2");
        assert!(!sheet.can_undo().unwrap(), "B terminated A");
        slider_key(&dom, sliders[0], "keydown", Key::ArrowUp);
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "3");
        pointer(&dom, wrappers[0], "pointerup");
        pointer(&dom, wrappers[0], "lostpointercapture");
        settle(&mut dom).await;
        let expected = vec![
            vec![CellEdit {
                key: "x".into(),
                canonical: "2".into(),
            }],
            vec![CellEdit {
                key: "x".into(),
                canonical: "3".into(),
            }],
        ];
        assert!(matches!(observed.borrow().changes.as_slice(), [
            ModelChange::Preview, ModelChange::Preview,
            ModelChange::Committed { transactions, .. }
        ] if transactions == &expected));
        assert!(matches!(
            observed.borrow().outcomes.as_slice(),
            [
                HostOutcome::Accepted,
                HostOutcome::Rejected(HostRejection::Binding(BindingError::GestureInProgress)),
                HostOutcome::Accepted,
                HostOutcome::Accepted
            ]
        ));
        assert!(sheet.last_recording().is_some());
        assert!(sheet.undo().unwrap());
        let mutations = dom.render_immediate_to_vec();
        index_slider_targets(&mutations);
        sliders = mutations
            .edits
            .iter()
            .filter_map(|m| match m {
                Mutation::SetAttribute {
                    name: "aria-valuenow",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(sliders.len(), 2);
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "1");
        assert!(!sheet.can_undo().unwrap());
        assert!(sheet.can_redo().unwrap());
        pointer(&dom, wrappers[1], "pointerdown");
        slider_key(&dom, sliders[1], "keydown", Key::ArrowUp);
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "2");
        pointer(&dom, wrappers[1], "pointercancel");
        settle(&mut dom).await;
        assert_eq!(sheet.cell("x").view().unwrap().text, "1");
        assert!(sheet.can_redo().unwrap());
        assert!(matches!(
            observed.borrow().changes.last(),
            Some(ModelChange::GestureCancelled)
        ));
        assert!(sheet.redo().unwrap());
        assert_eq!(sheet.cell("x").view().unwrap().text, "3");
    }
}

/// Verifies mounted slider pointer release and cancellation produce balanced boundaries.
#[tokio::test]
async fn mounted_slider_pointer_boundaries_commit_or_cancel_once() {
    let (mut dom, observed, _) = mount_config(
        false,
        NumberKind::F64,
        true,
        Rc::new(NodeDocument::default()),
    );
    settle(&mut dom).await;
    let mut controls = observed.borrow().controls.unwrap();
    controls.range.set(Some(NumericRange {
        min: "0".into(),
        max: "100".into(),
    }));
    let mutations = dom.render_immediate_to_vec();
    index_slider_targets(&mutations);
    let id = mutations
        .edits
        .into_iter()
        .find_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "data-adam-slider-handle",
                id,
                ..
            } => Some(id),
            _ => None,
        })
        .unwrap();
    pointer(&dom, id, "pointerdown");
    pointer(&dom, id, "pointerup");
    pointer(&dom, id, "lostpointercapture");
    pointer(&dom, id, "pointerdown");
    pointer(&dom, id, "pointercancel");
    pointer(&dom, id, "pointerup");
    settle(&mut dom).await;
    assert_eq!(
        observed.borrow().gestures,
        vec![
            GesturePhase::Begin,
            GesturePhase::Commit,
            GesturePhase::Begin,
            GesturePhase::Cancel
        ]
    );
    pointer(&dom, id, "pointerdown");
    controls.disabled.set(true);
    settle(&mut dom).await;
    assert_eq!(
        observed.borrow().gestures.last(),
        Some(&GesturePhase::Cancel)
    );
    let before = observed.borrow().gestures.len();
    pointer(&dom, id, "pointerup");
    assert_eq!(observed.borrow().gestures.len(), before);
    controls.disabled.set(false);
    settle(&mut dom).await;
    pointer(&dom, id, "pointerdown");
    drop(dom);
    assert_eq!(
        observed.borrow().gestures.last(),
        Some(&GesturePhase::Cancel)
    );
}

/// Renders an editor with live controlled state and independently observable callbacks.
fn host((optional, kind, slider): (bool, NumberKind, bool)) -> Element {
    let value = use_signal(|| Some("12".to_string()));
    let disabled = use_signal(|| false);
    let readonly = use_signal(|| false);
    let invalid = use_signal(|| false);
    let range = use_signal(|| None::<NumericRange>);
    let locale = use_signal(|| Some("en-US".to_string()));
    let policy = use_signal(CommitPolicy::default);
    let fraction_digits = use_signal(|| None);
    let reset_revision = use_signal(|| 0);
    let observed: Rc<RefCell<Observed>> = consume_context();
    observed.borrow_mut().controls = Some(Controls {
        value,
        disabled,
        readonly,
        invalid,
        range,
        locale,
        policy,
        fraction_digits,
        reset_revision,
    });
    let errors = observed.clone();
    let gestures = observed.clone();
    rsx! {
        Theme {
            if slider {
                NumericSlider {
                    id: "amount", label: "Amount", value, kind, range, step: "1",
                    disabled, readonly, invalid, locale: locale(), optional,
                    commit_policy: policy(), fraction_digits: fraction_digits(), reset_revision: reset_revision(),
                    on_gesture: move |phase| gestures.borrow_mut().gestures.push(phase),
                    on_value: move |v| observed.borrow_mut().writes.push(v),
                    on_error: move |e| errors.borrow_mut().errors.push(e),
                }
            } else {
              NumericEditor {
                id: "amount", label: "Amount", value,
                kind,
                range,
                step: "1", disabled, readonly, invalid,
                locale: locale(), optional,
                commit_policy: policy(), fraction_digits: fraction_digits(), reset_revision: reset_revision(),
                on_gesture: move |phase| gestures.borrow_mut().gestures.push(phase),
                on_value: move |v| observed.borrow_mut().writes.push(v),
                on_error: move |e| errors.borrow_mut().errors.push(e),
            }
            }
        }
    }
}

/// Exercises commit policy, rounded display, Escape, and reset through mounted receivers.
#[tokio::test]
async fn mounted_committed_drafts_submit_once_and_reset_without_resurrection() {
    let gate = Rc::new(RefCell::new(Gate::default()));
    let document = Rc::new(NodeDocument {
        owner: Default::default(),
        gate: Some(gate.clone()),
    });
    let (mut dom, observed, id) = mount_config(false, NumberKind::F64, false, document);
    let mut controls = observed.borrow().controls.unwrap();
    controls.policy.set(CommitPolicy::OnCommit);
    controls.fraction_digits.set(Some(2));
    controls.value.set(Some("386.6666666666667".into()));
    settle(&mut dom).await;
    assert_display(id, "386.67");
    focus(&mut dom, id, "focus");
    focus(&mut dom, id, "commit");
    assert!(observed.borrow().writes.is_empty());
    input(&mut dom, id, "123");
    assert!(observed.borrow().writes.is_empty());
    focus(&mut dom, id, "commit");
    focus(&mut dom, id, "blur");
    assert_eq!(observed.borrow().writes, vec![Some("123".into())]);
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "-");
    focus(&mut dom, id, "blur");
    assert!(!observed.borrow().errors.is_empty());
    assert_eq!(observed.borrow().writes.len(), 1);
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "50");
    focus(&mut dom, id, "escape");
    focus(&mut dom, id, "blur");
    assert_eq!(observed.borrow().writes.len(), 1);
    gate.borrow_mut().held = true;
    controls.value.set(Some("25".into()));
    settle(&mut dom).await;
    assert!(!gate.borrow().wakers.is_empty());
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "777");
    controls.value.set(Some("8".into()));
    controls.reset_revision.set(1);
    settle(&mut dom).await;
    gate.borrow_mut().release();
    settle(&mut dom).await;
    assert_display(id, "8.00");
    focus(&mut dom, id, "blur");
    assert_eq!(observed.borrow().writes.len(), 1);
}

/// Defers optional composition clearing and retains explicit formatter support errors.
#[tokio::test]
async fn mounted_optional_commit_waits_for_composition_and_reports_invalid_precision() {
    let (mut dom, observed, id) = mount(true);
    let mut controls = observed.borrow().controls.unwrap();
    controls.policy.set(CommitPolicy::OnCommit);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    composition(&mut dom, id, "compositionstart");
    input(&mut dom, id, "");
    focus(&mut dom, id, "commit");
    assert!(observed.borrow().writes.is_empty());
    composition(&mut dom, id, "compositionend");
    assert!(observed.borrow().writes.is_empty());
    focus(&mut dom, id, "commit");
    focus(&mut dom, id, "blur");
    assert_eq!(observed.borrow().writes, vec![None]);
    controls.fraction_digits.set(Some(255));
    settle(&mut dom).await;
    assert!(
        observed
            .borrow()
            .errors
            .iter()
            .any(|error| matches!(error, InputError::Locale(_)))
    );
    assert_eq!(observed.borrow().writes, vec![None]);
    controls.fraction_digits.set(Some(2));
    settle(&mut dom).await;
    assert_display(id, "12.00");
}

/// Rejects late replies from previous precision settings, even when the model value is unchanged.
#[tokio::test]
async fn mounted_fraction_digits_rejects_late_previous_options() {
    let gate = Rc::new(RefCell::new(Gate {
        held: true,
        script_match: Some("\"minimumFractionDigits\":2".into()),
        ..Default::default()
    }));
    let document = Rc::new(NodeDocument {
        owner: Default::default(),
        gate: Some(gate.clone()),
    });
    let (mut dom, observed, id) = mount_config(false, NumberKind::F64, false, document);
    let mut controls = observed.borrow().controls.unwrap();
    controls.value.set(Some("12.345".into()));
    controls.fraction_digits.set(Some(2));
    settle(&mut dom).await;
    assert!(!gate.borrow().wakers.is_empty());
    controls.fraction_digits.set(Some(3));
    settle(&mut dom).await;
    assert_display(id, "12.345");
    gate.borrow_mut().release();
    settle(&mut dom).await;
    assert_display(id, "12.345");
    assert!(observed.borrow().writes.is_empty());
}

/// Mounts a real editor and records its opaque native source identity.
fn mount(optional: bool) -> (VirtualDom, Rc<RefCell<Observed>>, ElementId) {
    mount_config(
        optional,
        NumberKind::Signed(32),
        false,
        Rc::new(NodeDocument::default()),
    )
}

/// Mounts a configured control over a renderer-owned evaluator.
fn mount_config(
    optional: bool,
    kind: NumberKind,
    slider: bool,
    document: Rc<dyn Document>,
) -> (VirtualDom, Rc<RefCell<Observed>>, ElementId) {
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new_with_props(host, (optional, kind, slider));
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(document);
    let mutations = dom.rebuild_to_vec();
    index_slider_targets(&mutations);
    let id = mutations
        .edits
        .into_iter()
        .find_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "data-adam-number-source",
                value: dioxus::core::AttributeValue::Text(token),
                ..
            } => Some(ElementId(token.parse().unwrap())),
            _ => None,
        })
        .expect("numeric editor registers native input");
    (dom, observed, id)
}

/// Delivers a source-validated composition boundary without asynchronously reading the DOM.
fn composition(dom: &mut VirtualDom, id: ElementId, name: &str) {
    let value = SOURCES.with(|sources| {
        let sources = sources.borrow();
        let mut source = sources[&id.0].borrow_mut();
        source.composing = name == "compositionstart";
        source.value.clone()
    });
    frame(
        dom,
        id,
        if name == "compositionstart" {
            "start"
        } else {
            "end"
        },
        &value,
    );
}

/// Dispatches the native Arrow Up key to the editor.
pub(crate) fn arrow_up(dom: &mut VirtualDom, id: ElementId) {
    if SOURCES.with(|sources| sources.borrow().contains_key(&id.0)) {
        frame(dom, id, "up", "");
        return;
    }
    use dioxus_html::{Code, Location, Modifiers};
    dioxus_html::set_event_converter(Box::new(dioxus_html::SerializedHtmlEventConverter));
    let data = dioxus_html::SerializedKeyboardData::new(
        Key::ArrowUp,
        Code::ArrowUp,
        Location::Standard,
        false,
        Modifiers::empty(),
        false,
    );
    dom.runtime().handle_event(
        "keydown",
        Event::new(
            Rc::new(dioxus_html::PlatformEventData::new(Box::new(data))),
            true,
        )
        .into_any(),
        id,
    );
}

/// IME intermediates never submit, and the final native duplicate does not submit twice.
#[tokio::test]
async fn composition_submits_only_final_value_and_optional_clear_once() {
    for (optional, text, expected) in [
        (false, "17", vec![Some("17".to_string())]),
        (true, "", vec![None]),
    ] {
        let (mut dom, observed, id) = mount(optional);
        settle(&mut dom).await;
        focus(&mut dom, id, "focus");
        composition(&mut dom, id, "compositionstart");
        input(&mut dom, id, text);
        assert!(observed.borrow().writes.is_empty());
        composition(&mut dom, id, "compositionend");
        assert_eq!(observed.borrow().writes, expected);
    }
}

/// Compositionend cannot treat the last intermediate input as the final native value.
#[tokio::test]
async fn composition_end_waits_for_final_native_input_value() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    composition(&mut dom, id, "compositionstart");
    input(&mut dom, id, "17");
    settle(&mut dom).await;
    assert!(observed.borrow().writes.is_empty());
    frame(&mut dom, id, "end", "19");
    assert_eq!(observed.borrow().writes, [Some("19".into())]);
}

/// Delayed completion and ordinary equal-valued edits retain separate consumer aspirations.
#[tokio::test]
async fn delayed_source_completion_and_equal_ordinary_edit_have_exact_callback_counts() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    frame(&mut dom, id, "start", "12");
    frame(&mut dom, id, "draft", "17");
    settle(&mut dom).await;
    assert!(observed.borrow().writes.is_empty());
    frame(&mut dom, id, "end", "19");
    frame(&mut dom, id, "input", "19");
    assert_eq!(
        observed.borrow().writes,
        [Some("19".into()), Some("19".into())]
    );
}

/// Cancellation restores the model even when no new reactive display text is needed.
#[tokio::test]
async fn cancellation_restores_native_display_even_when_model_text_has_not_changed() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    frame(&mut dom, id, "start", "12");
    frame(&mut dom, id, "cancel", "999");
    settle(&mut dom).await;
    let source = SOURCES.with(|sources| sources.borrow()[&id.0].clone());
    assert_eq!(source.borrow().value, "12");
    assert!(observed.borrow().writes.is_empty());
}

/// A formatter transport failure retires pending native completion as a locale failure.
#[tokio::test]
async fn formatter_failure_retires_pending_composition() {
    let gate = Rc::new(RefCell::new(Gate::default()));
    let document = Rc::new(NodeDocument {
        owner: Default::default(),
        gate: Some(gate.clone()),
    });
    let (mut dom, observed, id) = mount_config(false, NumberKind::F64, false, document);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    composition(&mut dom, id, "compositionstart");
    input(&mut dom, id, "17");
    gate.borrow_mut().fail = true;
    let mut value = observed.borrow().controls.unwrap().value;
    value.set(Some("99".into()));
    settle(&mut dom).await;
    frame(&mut dom, id, "end", "19");
    assert!(
        observed
            .borrow()
            .errors
            .iter()
            .any(|e| matches!(e, InputError::Locale(_)))
    );
    assert!(observed.borrow().writes.is_empty());
}

/// Forced reset rejects queued old epochs without losing the next enabled input.
#[tokio::test]
async fn source_reset_rejects_old_completion_then_accepts_enabled_edit() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    frame(&mut dom, id, "start", "12");
    frame(&mut dom, id, "draft", "17");
    let source = SOURCES.with(|sources| sources.borrow()[&id.0].clone());
    let old_epoch = source.borrow().epoch.clone();
    let Controls {
        mut disabled,
        mut value,
        ..
    } = observed.borrow().controls.unwrap();
    disabled.set(true);
    value.set(Some("99".into()));
    settle(&mut dom).await;
    disabled.set(false);
    settle(&mut dom).await;
    {
        let mut source = source.borrow_mut();
        let current = source.epoch.clone();
        source.epoch = old_epoch;
        source.push("end", "19");
        source.epoch = current;
    }
    dom.render_immediate_to_vec();
    assert!(observed.borrow().writes.is_empty());
    input(&mut dom, id, "7");
    assert_eq!(observed.borrow().writes, [Some("7".into())]);
    drop(dom);
    assert!(
        source.borrow().closed,
        "unmount closes renderer-owned JS channel"
    );
}

/// Reset send failures and missing acknowledgments report explicit source errors.
#[tokio::test]
async fn source_reset_failure_is_visible_instead_of_indefinitely_inert() {
    for fail_send in [true, false] {
        let (mut dom, observed, id) = mount(false);
        settle(&mut dom).await;
        SOURCES.with(|sources| {
            let sources = sources.borrow();
            let mut source = sources[&id.0].borrow_mut();
            source.fail_send = fail_send;
            source.drop_ack = !fail_send;
        });
        let mut disabled = observed.borrow().controls.unwrap().disabled;
        disabled.set(true);
        settle(&mut dom).await;
        assert!(
            observed
                .borrow()
                .errors
                .iter()
                .any(|e| matches!(e, InputError::EventSource(_)))
        );
        assert!(dioxus_ssr::render(&dom).contains("Number event source error"));
    }
}

/// A persistent receiver failure reports once and disposes its source owner.
#[tokio::test]
async fn source_receive_failure_closes_the_owner() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    let source = SOURCES.with(|sources| sources.borrow()[&id.0].clone());
    {
        let mut source = source.borrow_mut();
        source.fail_recv = true;
        source.push("input", "19");
    }
    dom.render_immediate_to_vec();
    assert!(source.borrow().closed);
    assert!(observed.borrow().writes.is_empty());
    assert_eq!(
        observed
            .borrow()
            .errors
            .iter()
            .filter(|e| matches!(e, InputError::EventSource(_)))
            .count(),
        1
    );
}

/// Focused drafts retain their parsing locale while new formatting and blur use the new locale.
#[tokio::test]
async fn locale_changes_do_not_reinterpret_focused_drafts() {
    let (mut dom, observed, id) = mount_config(
        false,
        NumberKind::F64,
        false,
        Rc::new(NodeDocument::default()),
    );
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "-");
    let Controls {
        mut value,
        mut locale,
        ..
    } = observed.borrow().controls.unwrap();
    value.set(Some("1234.5".into()));
    locale.set(Some("de-DE".into()));
    settle(&mut dom).await;
    assert_display(id, "-");
    input(&mut dom, id, "1.5");
    assert_eq!(observed.borrow().writes, [Some("1.5".into())]);
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_display(id, "1.234,5");
}

/// Typed aspirations are not range-clamped, and changing bounds cannot rewrite the model display.
#[tokio::test]
async fn slider_ranges_and_wide_integers_preserve_exact_model_values() {
    for kind in [NumberKind::Signed(32), NumberKind::Unsigned(128)] {
        let (mut dom, observed, id) =
            mount_config(false, kind, true, Rc::new(NodeDocument::default()));
        settle(&mut dom).await;
        let Controls {
            mut range,
            mut value,
            ..
        } = observed.borrow().controls.unwrap();
        range.set(Some(NumericRange {
            min: "0".into(),
            max: "100".into(),
        }));
        settle(&mut dom).await;
        let html = dioxus_ssr::render(&dom);
        assert_eq!(
            html.contains("role=\"slider\""),
            kind == NumberKind::Signed(32)
        );
        focus(&mut dom, id, "focus");
        let aspiration = if kind == NumberKind::Unsigned(128) {
            "340282366920938463463374607431768211455"
        } else {
            "200"
        };
        input(&mut dom, id, aspiration);
        assert_eq!(observed.borrow().writes, [Some(aspiration.to_string())]);
        value.set(Some(aspiration.to_string()));
        range.set(Some(NumericRange {
            min: "0".into(),
            max: "10".into(),
        }));
        settle(&mut dom).await;
        assert_display(id, aspiration);
        assert_eq!(observed.borrow().writes.len(), 1);
    }
}

/// Keyboard stepping submits a checked aspiration but cannot step nonfinite or blocked values.
#[tokio::test]
async fn keyboard_stepping_rejects_nonfinite_and_blocked_values() {
    let (mut dom, observed, id) = mount_config(
        false,
        NumberKind::F64,
        false,
        Rc::new(NodeDocument::default()),
    );
    settle(&mut dom).await;
    arrow_up(&mut dom, id);
    assert_eq!(observed.borrow().writes, [Some("13".into())]);
    let Controls {
        mut value,
        mut readonly,
        ..
    } = observed.borrow().controls.unwrap();
    value.set(Some("NaN".into()));
    settle(&mut dom).await;
    arrow_up(&mut dom, id);
    assert_eq!(observed.borrow().writes.len(), 1);
    assert!(!observed.borrow().errors.is_empty());
    readonly.set(true);
    value.set(Some("10".into()));
    settle(&mut dom).await;
    arrow_up(&mut dom, id);
    assert_eq!(observed.borrow().writes.len(), 1);
}

/// Missing renderer eval support produces a locale diagnostic instead of a successful fallback.
#[tokio::test]
async fn eval_transport_failure_reaches_error_callback() {
    let (mut dom, observed, id) = mount_config(
        false,
        NumberKind::F64,
        false,
        Rc::new(dioxus::document::NoOpDocument),
    );
    settle(&mut dom).await;
    assert!(
        observed
            .borrow()
            .errors
            .iter()
            .any(|e| matches!(e, InputError::Locale(_)))
    );
    input(&mut dom, id, "3");
    assert!(observed.borrow().writes.is_empty());
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("Number locale error") || html.contains("Number event source error"));
}

/// Locale failure remains explicit while effective model values stay visible and recoverable.
#[tokio::test]
async fn locale_failure_keeps_effective_model_display_and_recovers() {
    let (mut dom, observed, id) = mount_config(
        false,
        NumberKind::F64,
        false,
        Rc::new(NodeDocument::default()),
    );
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "-");
    let Controls {
        mut value,
        mut locale,
        ..
    } = observed.borrow().controls.unwrap();
    locale.set(Some("not_a_locale".into()));
    settle(&mut dom).await;
    assert!(
        observed
            .borrow()
            .errors
            .iter()
            .any(|e| matches!(e, InputError::Locale(_)))
    );
    value.set(Some("99.5".into()));
    settle(&mut dom).await;
    assert_display(id, "99.5");
    locale.set(Some("de-DE".into()));
    settle(&mut dom).await;
    assert_display(id, "99,5");
    assert!(observed.borrow().writes.is_empty());
}

/// Authoritative focused updates remain valid text in the focus session's parsing locale.
#[tokio::test]
async fn focused_authoritative_updates_use_the_originating_locale() {
    let (mut dom, observed, id) = mount_config(
        false,
        NumberKind::F64,
        false,
        Rc::new(NodeDocument::default()),
    );
    settle(&mut dom).await;
    let Controls {
        mut value,
        mut locale,
        ..
    } = observed.borrow().controls.unwrap();
    locale.set(Some("de-DE".into()));
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    value.set(Some("99.5".into()));
    settle(&mut dom).await;
    assert_display(id, "99,5");
    locale.set(Some("en-US".into()));
    value.set(Some("88.5".into()));
    settle(&mut dom).await;
    assert_display(id, "88,5");
    input(&mut dom, id, "88,6");
    assert_eq!(observed.borrow().writes, [Some("88.6".into())]);
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_display(id, "88.5");
}

/// Browsers with no post-composition input still submit the final captured native value.
#[tokio::test]
async fn composition_end_without_following_input_finishes_once() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    composition(&mut dom, id, "compositionstart");
    input(&mut dom, id, "17");
    composition(&mut dom, id, "compositionend");
    settle(&mut dom).await;
    assert_eq!(observed.borrow().writes, [Some("17".into())]);
    assert!(observed.borrow().errors.is_empty());
}

/// Forced state and unmounting cancel delayed native composition work.
#[tokio::test]
async fn delayed_composition_is_cancelled_by_forced_state_and_unmount() {
    for unmount in [false, true] {
        let (mut dom, observed, id) = mount(false);
        settle(&mut dom).await;
        focus(&mut dom, id, "focus");
        composition(&mut dom, id, "compositionstart");
        input(&mut dom, id, "17");
        if unmount {
            drop(dom);
            tokio::task::yield_now().await;
        } else {
            observed.borrow().controls.unwrap().disabled.set(true);
            settle(&mut dom).await;
        }
        assert!(observed.borrow().writes.is_empty());
    }
}

/// Discarding a forced draft also discards its lexical error, not model validation.
#[tokio::test]
async fn forced_state_discards_local_error_but_preserves_model_validation() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "bad");
    settle(&mut dom).await;
    assert!(dioxus_ssr::render(&dom).contains("Invalid number"));
    let Controls {
        mut value,
        mut disabled,
        mut invalid,
        ..
    } = observed.borrow().controls.unwrap();
    value.set(Some("99".into()));
    disabled.set(true);
    settle(&mut dom).await;
    let html = dioxus_ssr::render(&dom);
    assert_display(id, "99");
    assert!(!html.contains("Invalid number"));
    invalid.set(true);
    settle(&mut dom).await;
    assert!(dioxus_ssr::render(&dom).contains("The model rejected this value."));
    assert!(observed.borrow().writes.is_empty());
}

/// Drains immediately-ready locale tasks and reactive renders without waiting on timers.
pub(crate) async fn settle(dom: &mut VirtualDom) {
    for _ in 0..8 {
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(5), dom.wait_for_work()).await;
        dom.render_immediate_to_vec();
    }
}

/// Delivers a synchronously captured native value rather than a later DOM read.
pub(crate) fn input(dom: &mut VirtualDom, id: ElementId, value: &str) {
    if !SOURCES.with(|sources| sources.borrow().contains_key(&id.0)) {
        return;
    }
    let composing = SOURCES.with(|sources| sources.borrow()[&id.0].borrow().composing);
    frame(dom, id, if composing { "draft" } else { "input" }, value);
}

/// Dispatches focus events to the same actual native input.
fn focus(dom: &mut VirtualDom, id: ElementId, name: &str) {
    let value = SOURCES.with(|sources| sources.borrow()[&id.0].borrow().value.clone());
    frame(dom, id, name, &value);
}

/// Asserts on renderer-applied display commands rather than an uncontrolled initial HTML attribute.
fn assert_display(id: ElementId, expected: &str) {
    SOURCES.with(|sources| assert_eq!(sources.borrow()[&id.0].borrow().value, expected));
}

/// Delivers a source-captured full-value frame through the component's real eval receiver.
fn frame(dom: &mut VirtualDom, id: ElementId, action: &str, value: &str) {
    SOURCES.with(|sources| sources.borrow()[&id.0].borrow_mut().push(action, value));
    dom.render_immediate_to_vec();
}

/// Blur restores valid text and clears draft errors without hiding source failures or resubmitting.
#[tokio::test]
async fn blur_recovers_draft_errors_without_hiding_source_failures() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "wrong");
    assert!(dioxus_ssr::render(&dom).contains("Invalid number"));
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_display(id, "12");
    assert!(!dioxus_ssr::render(&dom).contains("Invalid number"));
    assert!(observed.borrow().writes.is_empty());
    frame(&mut dom, id, "error", "");
    assert!(dioxus_ssr::render(&dom).contains("Number event source error"));
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert!(dioxus_ssr::render(&dom).contains("Number event source error"));
    assert!(observed.borrow().writes.is_empty());
}

/// Rendering a lexical diagnostic never overwrites the focused native draft.
#[tokio::test]
async fn lexical_error_render_preserves_native_draft() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    SOURCES.with(|sources| sources.borrow()[&id.0].borrow_mut().push("input", "wrong"));
    for _ in 0..8 {
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(5), dom.wait_for_work()).await;
        for edit in dom.render_immediate_to_vec().edits {
            if let dioxus::core::Mutation::SetAttribute {
                name: "value",
                value: dioxus::core::AttributeValue::Text(value),
                ..
            } = edit
            {
                assert_eq!(value, "wrong", "render must preserve the live native draft");
            }
        }
    }
    assert_display(id, "wrong");
    assert!(dioxus_ssr::render(&dom).contains("Invalid number"));
    assert!(observed.borrow().writes.is_empty());
}

/// Required blanks and blur never submit; optional clearing submits absence exactly once.
#[tokio::test]
async fn clearing_respects_optional_contract() {
    for optional in [false, true] {
        let (mut dom, observed, id) = mount(optional);
        settle(&mut dom).await;
        focus(&mut dom, id, "focus");
        input(&mut dom, id, "");
        focus(&mut dom, id, "blur");
        settle(&mut dom).await;
        let expected = if optional { vec![None] } else { vec![] };
        assert_eq!(observed.borrow().writes, expected);
        assert_display(id, "12");
    }
}

/// Model updates never submit, and forced flags discard drafts and reject synthetic input.
#[tokio::test]
async fn controlled_updates_and_blocked_events_do_not_submit() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    let Controls {
        mut value,
        mut disabled,
        mut readonly,
        ..
    } = observed.borrow().controls.unwrap();
    value.set(Some("99".into()));
    settle(&mut dom).await;
    assert_display(id, "99");
    assert!(observed.borrow().writes.is_empty());
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "-");
    disabled.set(true);
    settle(&mut dom).await;
    assert_display(id, "99");
    input(&mut dom, id, "10");
    disabled.set(false);
    readonly.set(true);
    settle(&mut dom).await;
    input(&mut dom, id, "11");
    assert!(observed.borrow().writes.is_empty());
}

/// Complete native input submits exact canonical text and preserves its focused spelling.
#[tokio::test]
async fn input_submits_and_acknowledgment_preserves_spelling() {
    let (mut dom, observed, id) = mount(false);
    settle(&mut dom).await;
    focus(&mut dom, id, "focus");
    input(&mut dom, id, "0013");
    assert_eq!(observed.borrow().writes, [Some("0013".to_string())]);
    let mut value = observed.borrow().controls.unwrap().value;
    value.set(Some("13".into()));
    settle(&mut dom).await;
    assert_display(id, "0013");
    focus(&mut dom, id, "blur");
    settle(&mut dom).await;
    assert_eq!(observed.borrow().writes.len(), 1);
    assert_display(id, "13");
}

/// Label, instructions, validation and blocked flags remain associated with the input;
/// read-only display drops the nudges and stepping instructions.
#[tokio::test]
async fn accessibility_and_validation_follow_controlled_state() {
    let (mut dom, observed, _) = mount(false);
    settle(&mut dom).await;
    let Controls {
        mut invalid,
        mut readonly,
        ..
    } = observed.borrow().controls.unwrap();
    invalid.set(true);
    settle(&mut dom).await;
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("for=\"amount\""));
    assert!(html.contains("aria-describedby=\"amount-help amount-error\""));
    assert!(html.contains("id=\"amount-help\"") && html.contains("id=\"amount-error\""));
    assert!(
        html.contains("id=\"amount-help\" class=\"adam_numeric_editor_visually_hidden\""),
        "help element should carry the visually hidden module class: {html}"
    );
    assert!(html.contains("aria-invalid=\"true\""), "{html}");
    assert!(html.contains("Increase Amount") && html.contains("Decrease Amount"));
    readonly.set(true);
    settle(&mut dom).await;
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("readonly") && html.contains("aria-invalid=\"true\""),
        "{html}"
    );
    assert!(html.contains("aria-describedby=\"amount-error\""), "{html}");
    assert!(!html.contains("id=\"amount-help\""), "{html}");
    assert!(!html.contains("Increase Amount") && !html.contains("Decrease Amount"));
}

/// Every embedded `rem` length scales with the host-settable `--adam-rem` custom property.
///
/// Outside the documented `var(--adam-rem, 1rem)` fallback, no ASCII digit or `.` in
/// `CONTROL_CSS` is immediately followed by the literal `rem`, confirming `build.rs` rewrote
/// every bare `<n>rem` literal into `calc(<n> * var(--adam-rem, 1rem))`.
#[test]
fn embedded_lengths_scale_with_adam_rem() {
    const FALLBACK: &str = "var(--adam-rem, 1rem)";
    assert!(
        CONTROL_CSS.contains(FALLBACK),
        "expected CONTROL_CSS to contain the documented --adam-rem fallback"
    );
    let scrubbed = CONTROL_CSS.replace(FALLBACK, "");
    let bytes = scrubbed.as_bytes();
    for (index, window) in bytes.windows(3).enumerate() {
        if window != b"rem" || index == 0 {
            continue;
        }
        let preceding = bytes[index - 1];
        assert!(
            !preceding.is_ascii_digit() && preceding != b'.',
            "found a bare rem length in CONTROL_CSS near: {:?}",
            String::from_utf8_lossy(&bytes[index.saturating_sub(10)..(index + 3).min(bytes.len())])
        );
    }
}

/// `Card` and `CardContent` render the upstream `data-slot` attributes, the scoped class
/// exported for the official `.dx-card` selector, and caller-supplied inline style untouched.
#[test]
fn card_renders_upstream_slots() {
    fn app() -> Element {
        rsx! {
            Card { style: "max-width: 24rem",
                CardContent { "x" }
            }
        }
    }
    let mut dom = VirtualDom::new(app);
    dom.rebuild_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("data-slot=\"card\""), "{html}");
    assert!(html.contains("data-slot=\"card-content\""), "{html}");
    assert!(html.contains("adam_card_dx-card"), "{html}");
    assert!(html.contains("style=\"max-width: 24rem\""), "{html}");
}
