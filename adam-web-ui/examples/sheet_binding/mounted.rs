//! Exercises the actual calculator controls through their renderer transport boundary.
use super::*;
use dioxus::{
    core::{ElementId, Mutation},
    document::{Document, Eval, EvalError, Evaluator},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    task::{Context, Poll},
};

/// Retains renderer-owned source frames and applied display commands.
#[derive(Default)]
struct Source {
    token: usize,
    epoch: String,
    sequence: u64,
    value: String,
    frames: VecDeque<serde_json::Value>,
    waker: Option<std::task::Waker>,
}

impl Source {
    /// Enqueues an immutable source snapshot and wakes the mounted receiver.
    ///
    /// - Complexity: O(value bytes) time and space.
    fn push(&mut self, action: &str, value: &str) {
        self.sequence += 1;
        self.value = value.into();
        self.frames.push_back(serde_json::json!({
            "token": self.token.to_string(), "epoch": self.epoch,
            "sequence": self.sequence.to_string(), "session": "1",
            "action": action, "value": value,
        }));
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// Delivers renderer source events to the real numeric editor.
struct SourceReply(Rc<RefCell<Source>>);

impl Evaluator for SourceReply {
    /// Applies control display and reset messages at the simulated renderer boundary.
    ///
    /// - Complexity: O(display bytes) time and space.
    fn send(&self, message: serde_json::Value) -> Result<(), EvalError> {
        let mut source = self.0.borrow_mut();
        match message["kind"].as_str() {
            Some("close") => {}
            Some("reset") => {
                source.epoch = message["epoch"].as_str().unwrap().into();
                source.push("ready", message["value"].as_str().unwrap());
            }
            Some("display")
                if message["sequence"].as_str() == Some(&source.sequence.to_string()) =>
            {
                source.value = message["value"].as_str().unwrap().into();
            }
            Some("display") => {}
            _ => return Err(EvalError::Unsupported),
        }
        Ok(())
    }

    /// Receives the next captured source snapshot or waits for input.
    fn poll_recv(
        &mut self,
        context: &mut Context<'_>,
    ) -> Poll<Result<serde_json::Value, EvalError>> {
        let mut source = self.0.borrow_mut();
        match source.frames.pop_front() {
            Some(frame) => Poll::Ready(Ok(frame)),
            None => {
                source.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }

    /// Keeps the persistent renderer event source alive.
    fn poll_join(&mut self, _: &mut Context<'_>) -> Poll<Result<serde_json::Value, EvalError>> {
        Poll::Pending
    }
}

/// Supplies one document script reply, including unsupported transport.
struct Reply(Option<serde_json::Value>);

impl Evaluator for Reply {
    /// Rejects unused host messages on a one-shot evaluation.
    fn send(&self, _: serde_json::Value) -> Result<(), EvalError> {
        Err(EvalError::Unsupported)
    }

    /// Delivers the actual JavaScript transport envelope.
    fn poll_recv(&mut self, _: &mut Context<'_>) -> Poll<Result<serde_json::Value, EvalError>> {
        Poll::Ready(self.0.take().ok_or(EvalError::Unsupported))
    }

    /// Completes one-shot evaluation.
    fn poll_join(&mut self, _: &mut Context<'_>) -> Poll<Result<serde_json::Value, EvalError>> {
        Poll::Ready(Ok(serde_json::Value::Null))
    }
}

/// Runs real locale and clipboard scripts in Node with renderer transport fixtures.
#[derive(Default)]
struct NodeDocument {
    owner: generational_box::Owner,
    sources: RefCell<HashMap<usize, Rc<RefCell<Source>>>>,
    clipboard_error: RefCell<Option<String>>,
    clipboard_missing: Cell<bool>,
    transport_failure: Cell<bool>,
    copied: RefCell<Vec<String>>,
}

impl Document for NodeDocument {
    /// Executes JavaScript or registers a persistent native input source.
    ///
    /// - Complexity: O(script and reply bytes) plus Node execution.
    fn eval(&self, script: String) -> Eval {
        if script.starts_with("/* adam-control-styles */")
            || script.contains("setTimeout(() => resolve(null), 5000)")
        {
            return Eval::new(self.owner.insert(Box::new(Reply(None))));
        }
        if let Some((_, tail)) = script.rsplit_once("return await runNumericEvents(window, \"") {
            let token = tail.split('"').next().unwrap().parse().unwrap();
            let source = Rc::new(RefCell::new(Source {
                token,
                epoch: "0".into(),
                ..Default::default()
            }));
            source.borrow_mut().push("ready", "");
            self.sources.borrow_mut().insert(token, source.clone());
            return Eval::new(self.owner.insert(Box::new(SourceReply(source))));
        }
        if script.contains("navigator.clipboard") && self.transport_failure.get() {
            return Eval::new(self.owner.insert(Box::new(Reply(None))));
        }
        let program = format!(
            r#"const messages=[],copied=[];
            Object.defineProperty(globalThis,'navigator',{{value:{{clipboard:{}?undefined:{{writeText:async text=>{{
                const error={};
                if(error!==null) throw new Error(error);
                copied.push(text);
            }}}}}},configurable:true}});
            (async()=>{{
                const AsyncFunction=Object.getPrototypeOf(async function(){{}}).constructor;
                await new AsyncFunction('dioxus',{})({{send:value=>messages.push(value)}});
                console.log(JSON.stringify({{messages,copied}}));
            }})().catch(error=>{{console.error(error);process.exitCode=1;}});"#,
            self.clipboard_missing.get(),
            serde_json::to_string(&*self.clipboard_error.borrow()).unwrap(),
            serde_json::to_string(&script).unwrap(),
        );
        let output = std::process::Command::new("node")
            .args(["-e", &program])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        self.copied.borrow_mut().extend(
            reply["copied"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned()),
        );
        Eval::new(
            self.owner
                .insert(Box::new(Reply(reply["messages"].get(0).cloned()))),
        )
    }

    /// Leaves stylesheet installation to the real renderer checks.
    fn create_style(&self, _: document::StyleProps) {}

    /// Leaves head links to the real renderer checks.
    fn create_link(&self, _: document::LinkProps) {}
}

/// Exposes the mounted owner and status without adding production test hooks.
#[derive(Clone, Copy)]
struct Mounted {
    sheet: SheetHandle,
    status: Signal<String>,
}

/// Mounts the production calculator with its real history and event handler.
fn host() -> Element {
    let slot: Rc<RefCell<Option<Mounted>>> = consume_context();
    let status = use_signal(String::new);
    let factory = use_hook(|| demo_factory().unwrap());
    let sheet = use_sheet(
        factory,
        SheetOptions { history: true },
        EventHandler::new(move |event| handle_event(event, status)),
    )
    .unwrap();
    *slot.borrow_mut() = Some(Mounted { sheet, status });
    rsx! { Calculator { sheet, status } }
}

/// Owns the virtual DOM and independently observable renderer transport.
struct Harness {
    dom: VirtualDom,
    document: Rc<NodeDocument>,
    sheet: SheetHandle,
    status: Signal<String>,
    inputs: Vec<usize>,
    copy: ElementId,
    undo: ElementId,
    redo: ElementId,
}

impl Harness {
    /// Mounts all four actual controls and discovers their renderer event targets.
    ///
    /// - Complexity: Calculator construction and rendering.
    async fn mount() -> Self {
        let document = Rc::new(NodeDocument::default());
        let slot = Rc::new(RefCell::new(None::<Mounted>));
        let mut dom = VirtualDom::new(host);
        dom.provide_root_context(slot.clone());
        dom.provide_root_context(document.clone() as Rc<dyn Document>);
        let edits = dom.rebuild_to_vec().edits;
        let inputs = ["principal", "annual_rate", "months", "payment"]
            .into_iter()
            .map(|key| {
                let id = edits
                    .iter()
                    .find_map(|edit| match edit {
                        Mutation::SetAttribute {
                            name: "id",
                            value: dioxus::core::AttributeValue::Text(value),
                            id,
                            ..
                        } if value.contains(&format!(":{key}-"))
                            && !value.ends_with("-help")
                            && !value.ends_with("-error") =>
                        {
                            Some(id)
                        }
                        _ => None,
                    })
                    .unwrap();
                edits
                    .iter()
                    .find_map(|edit| match edit {
                        Mutation::SetAttribute {
                            name: "data-adam-number-source",
                            value: dioxus::core::AttributeValue::Text(token),
                            id: candidate,
                            ..
                        } if candidate == id => Some(token.parse().unwrap()),
                        _ => None,
                    })
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(inputs.len(), 4);
        let action_id = |name| {
            edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "id",
                        value: dioxus::core::AttributeValue::Text(value),
                        id,
                        ..
                    } if value == name => Some(*id),
                    _ => None,
                })
                .unwrap()
        };
        let undo = action_id("undo");
        let redo = action_id("redo");
        let copy = edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "data-style",
                    value: dioxus::core::AttributeValue::Text(value),
                    id,
                    ..
                } if value == "primary"
                    && *id != undo
                    && *id != redo
                    && !edits.iter().any(|edit| {
                        matches!(edit,
                    Mutation::SetAttribute {
                        name: "aria-label", id: candidate, ..
                    } if candidate == id)
                    }) =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .unwrap();
        let Mounted { sheet, status } = slot.borrow().unwrap();
        let mut harness = Self {
            dom,
            document,
            sheet,
            status,
            inputs,
            copy,
            undo,
            redo,
        };
        harness.settle().await;
        harness
    }

    /// Drains the mounted component's asynchronous event and formatting work.
    async fn settle(&mut self) {
        for _ in 0..8 {
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(5),
                self.dom.wait_for_work(),
            )
            .await;
            self.dom.render_immediate_to_vec();
        }
    }

    /// Sends one renderer-captured input event to its mounted receiver.
    ///
    /// - Complexity: O(value bytes) plus immediate rendering.
    fn frame(&mut self, index: usize, action: &str, value: &str) {
        let source = self.document.sources.borrow()[&self.inputs[index]].clone();
        let value = if value.is_empty() {
            source.borrow().value.clone()
        } else {
            value.into()
        };
        source.borrow_mut().push(action, &value);
        self.dom.render_immediate_to_vec();
    }

    /// Commits text through focus, input, Enter, and blur on a real numeric control.
    ///
    /// - Complexity: Input handling, transaction, and rendering costs.
    async fn commit(&mut self, index: usize, value: &str) {
        for action in ["focus", "input", "commit", "blur"] {
            self.frame(index, action, value);
        }
        self.settle().await;
    }

    /// Returns the renderer-applied display text.
    ///
    /// - Complexity: O(display bytes) time and space.
    fn display(&self, index: usize) -> String {
        self.document.sources.borrow()[&self.inputs[index]]
            .borrow()
            .value
            .clone()
    }

    /// Reads a full-precision accepted numeric publication.
    ///
    /// - Complexity: Named-cell lookup and decimal parsing.
    fn number(&self, key: &str) -> f64 {
        self.sheet.cell(key).view().unwrap().text.parse().unwrap()
    }

    /// Returns the mounted calculator's rendered HTML.
    ///
    /// - Complexity: O(rendered bytes) time and space.
    fn html(&self) -> String {
        dioxus_ssr::render(&self.dom)
    }

    /// Activates a mounted button through the actual Dioxus event runtime.
    fn click(&self, target: ElementId) {
        dioxus_html::set_event_converter(Box::new(dioxus_html::SerializedHtmlEventConverter));
        self.dom.runtime().handle_event(
            "click",
            Event::new(
                Rc::new(dioxus_html::PlatformEventData::new(Box::<
                    dioxus_html::SerializedMouseData,
                >::default(
                ))),
                true,
            )
            .into_any(),
            target,
        );
    }
}

/// Commits both amount directions and preserves priorities across mounted undo/redo.
#[tokio::test]
async fn mounted_controls_priorities_navigation_and_invalid_states() {
    let mut harness = Harness::mount().await;
    assert_eq!(harness.display(0), "20,000.00");
    assert_eq!(harness.display(3), "386.66");
    let initial = harness.number("payment");
    harness.frame(3, "focus", "");
    harness.frame(3, "blur", "");
    harness.settle().await;
    assert_eq!(harness.number("payment"), initial);
    assert!(!harness.sheet.can_undo().unwrap());
    harness.frame(0, "focus", "");
    harness.frame(0, "input", "30000");
    harness.settle().await;
    assert_eq!(harness.number("principal"), 30000.0);
    harness.frame(0, "commit", "30000");
    harness.frame(0, "blur", "30000");
    harness.settle().await;
    assert!((harness.number("payment") - 579.9840458828376).abs() < 1e-10);
    harness.commit(3, "400").await;
    harness.commit(1, "0").await;
    assert_eq!(harness.number("principal"), 24000.0);
    harness.commit(2, "120").await;
    assert_eq!(harness.number("principal"), 48000.0);
    for _ in 0..3 {
        harness.click(harness.undo);
        harness.settle().await;
    }
    assert_eq!(harness.number("principal"), 30000.0);
    for _ in 0..3 {
        harness.click(harness.redo);
        harness.settle().await;
    }
    assert_eq!(harness.number("principal"), 48000.0);
    harness.commit(1, "6").await;
    assert_eq!(harness.number("payment"), 400.0);
    for (input, invalid) in [(2, "0"), (0, "-1"), (3, "1e308")] {
        harness.commit(input, invalid).await;
        assert!(
            !harness
                .sheet
                .typed_cell::<String>("summary")
                .unwrap()
                .is_valid()
                .unwrap()
        );
        assert!(harness.html().contains("Unavailable"));
        let key = ["principal", "annual_rate", "months", "payment"][input];
        assert!(!harness.sheet.cell(key).view().unwrap().flags.disabled);
        harness.click(harness.copy);
        harness.settle().await;
        assert!(harness.document.copied.borrow().is_empty());
        harness.click(harness.undo);
        harness.settle().await;
        assert!(
            harness
                .sheet
                .typed_cell::<String>("summary")
                .unwrap()
                .is_valid()
                .unwrap()
        );
    }
    harness.commit(0, "20000").await;
    harness.commit(1, "0").await;
    assert!((harness.number("payment") - 166.66666666666666).abs() < 1e-10);
    harness.commit(0, "NaN").await;
    assert_eq!(harness.number("principal"), 20000.0);
    assert!(harness.sheet.inspect(|_, _| ()).is_ok());
}

/// Publishes each complete edit and records one undo entry per field-focus session.
#[tokio::test]
async fn mounted_live_edits_group_on_blur_and_enter() {
    let mut harness = Harness::mount().await;
    harness.frame(0, "focus", "");
    harness.frame(0, "input", "-");
    harness.settle().await;
    assert_eq!(harness.number("principal"), 20000.0);
    for text in ["2", "25", "25000"] {
        harness.frame(0, "input", text);
        harness.settle().await;
        assert_eq!(harness.number("principal"), text.parse::<f64>().unwrap());
        assert!(!harness.sheet.can_undo().unwrap());
    }
    harness.frame(0, "blur", "");
    harness.settle().await;
    harness.commit(1, "7").await;
    harness.click(harness.undo);
    harness.settle().await;
    assert_eq!(harness.number("annual_rate"), 6.0);
    assert_eq!(harness.number("principal"), 25000.0);
    harness.click(harness.undo);
    harness.settle().await;
    assert_eq!(harness.number("principal"), 20000.0);
    assert!(!harness.sheet.can_undo().unwrap());
    harness.click(harness.redo);
    harness.settle().await;
    assert_eq!(harness.number("principal"), 25000.0);

    harness.frame(0, "focus", "");
    harness.frame(0, "input", "26000");
    harness.frame(0, "commit", "");
    harness.settle().await;
    harness.frame(0, "input", "27000");
    harness.frame(0, "blur", "");
    harness.settle().await;
    for expected in [26000.0, 25000.0, 20000.0] {
        harness.click(harness.undo);
        harness.settle().await;
        assert_eq!(harness.number("principal"), expected);
    }
    assert!(!harness.sheet.can_undo().unwrap());
}

/// Keeps repeated nudges in the current edit group until the field loses focus.
#[tokio::test]
async fn mounted_nudges_preview_without_committing() {
    let mut harness = Harness::mount().await;
    harness.frame(0, "focus", "");
    harness.frame(0, "input", "25000");
    for (action, expected) in [("up", 25001.0), ("up", 25002.0), ("down", 25001.0)] {
        harness.frame(0, action, "");
        harness.settle().await;
        assert_eq!(harness.number("principal"), expected);
        assert!(!harness.sheet.can_undo().unwrap());
    }
    harness.frame(0, "blur", "");
    harness.settle().await;
    harness.click(harness.undo);
    harness.settle().await;
    assert_eq!(harness.number("principal"), 20000.0);
    assert!(!harness.sheet.can_undo().unwrap());
}

/// Renders the rate's model-derived slider with a quarter-point step.
#[tokio::test]
async fn mounted_rate_has_bounded_slider() {
    let mut harness = Harness::mount().await;
    let html = harness.html();
    assert!(html.contains("role=\"slider\""), "{html}");
    for bound in ["aria-valuemin=0 ", "aria-valuemax=25 "] {
        assert!(html.contains(bound), "{html}");
    }
    for (text, expected, direction) in [
        ("25", 25.0, "up"),
        ("0", 0.0, "down"),
        ("30", 25.0, "up"),
        ("-1", 0.0, "down"),
    ] {
        harness.frame(1, "focus", "");
        harness.frame(1, "input", text);
        harness.settle().await;
        assert_eq!(harness.number("annual_rate"), expected);
        let html = harness.html();
        let button = html
            .split("<button")
            .skip(1)
            .map(|button| button.split('>').next().unwrap())
            .filter(|button| button.contains(&format!("data-adam-number-nudge=\"{direction}\"")))
            .nth(1)
            .unwrap();
        assert!(button.contains(" disabled"), "{button}");
        harness.frame(1, "blur", "");
        harness.settle().await;
    }
}

/// Cancels live field edits and keeps keyboard stepping in the field's undo group.
#[tokio::test]
async fn mounted_live_escape_preserves_redo_and_rate_steps_by_quarters() {
    let mut harness = Harness::mount().await;
    harness.commit(0, "30000").await;
    harness.click(harness.undo);
    harness.settle().await;
    harness.frame(0, "focus", "");
    harness.frame(0, "input", "21000");
    harness.settle().await;
    assert_eq!(harness.number("principal"), 21000.0);
    harness.frame(0, "escape", "");
    harness.settle().await;
    assert_eq!(harness.number("principal"), 20000.0);
    assert!(harness.sheet.can_redo().unwrap());
    harness.frame(0, "blur", "");
    harness.settle().await;
    harness.click(harness.redo);
    harness.settle().await;
    assert_eq!(harness.number("principal"), 30000.0);

    harness.frame(1, "focus", "");
    harness.frame(1, "input", "6");
    harness.frame(1, "gesture_begin", "");
    harness.frame(1, "up", "");
    harness.frame(1, "gesture_commit", "");
    harness.settle().await;
    assert_eq!(harness.number("annual_rate"), 6.25);
    harness.frame(1, "gesture_begin", "");
    harness.frame(1, "up", "");
    harness.frame(1, "gesture_commit", "");
    harness.settle().await;
    assert_eq!(harness.number("annual_rate"), 6.5);
    harness.frame(1, "blur", "");
    harness.settle().await;
    harness.click(harness.undo);
    harness.settle().await;
    assert_eq!(harness.number("annual_rate"), 6.0);
    harness.click(harness.undo);
    harness.settle().await;
    assert_eq!(harness.number("principal"), 20000.0);
}

/// Removes steppers from sequential focus and renders all actions with shared styling.
#[tokio::test]
async fn mounted_stepper_tab_order_and_action_styles() {
    let harness = Harness::mount().await;
    let html = harness.html();
    let buttons: Vec<_> = html
        .split("<button")
        .skip(1)
        .map(|button| button.split('>').next().unwrap())
        .collect();
    let steppers: Vec<_> = buttons
        .iter()
        .filter(|button| button.contains("data-adam-number-nudge="))
        .collect();
    assert_eq!(steppers.len(), 8);
    assert!(
        steppers
            .iter()
            .all(|button| button.contains("tabindex=\"-1\""))
    );
    let actions: Vec<_> = buttons
        .iter()
        .filter(|button| button.contains("data-style=\"primary\""))
        .collect();
    assert_eq!(actions.len(), 3);
    for button in actions {
        assert!(button.contains("data-style=\"primary\""), "{button}");
    }
}

/// Copies the current typed output without a history step and keeps permission/transport failures usable.
#[tokio::test]
async fn mounted_copy_success_failure_and_history() {
    let mut harness = Harness::mount().await;
    harness.click(harness.copy);
    harness.settle().await;
    assert_eq!(&*harness.status.peek(), "Summary copied.");
    assert!(harness.document.copied.borrow()[0].contains("Monthly payment: $386.66"));
    assert!(!harness.sheet.can_undo().unwrap());
    harness.document.clipboard_missing.set(true);
    harness.click(harness.copy);
    harness.settle().await;
    assert!(harness.status.peek().contains("Clipboard is unavailable"));
    harness.document.clipboard_missing.set(false);
    harness.commit(0, "30000").await;
    *harness.document.clipboard_error.borrow_mut() = Some("permission denied".into());
    harness.click(harness.copy);
    harness.settle().await;
    assert_eq!(
        &*harness.status.peek(),
        "Could not copy summary: permission denied"
    );
    harness.click(harness.undo);
    harness.settle().await;
    assert_eq!(harness.number("principal"), 20000.0);
    assert!(!harness.sheet.can_undo().unwrap());
    assert!(harness.sheet.can_redo().unwrap());
    harness.document.transport_failure.set(true);
    harness.click(harness.copy);
    harness.settle().await;
    assert!(harness.status.peek().contains("Clipboard transport failed"));
    harness.commit(3, "400").await;
    assert_eq!(harness.number("payment"), 400.0);
    assert!(!harness.sheet.can_redo().unwrap());
}

/// Exercises the document boundary with text requiring JSON escaping.
fn escaping_probe() -> Element {
    use_future(|| copy_summary("A \"quoted\" loan\\summary\nwith <tags> and €.".into()));
    rsx! {}
}

/// Delivers quoted, multiline, and Unicode summary text unchanged to the clipboard.
#[tokio::test]
async fn clipboard_json_escaping() {
    let document = Rc::new(NodeDocument::default());
    let mut dom = VirtualDom::new(escaping_probe);
    dom.provide_root_context(document.clone() as Rc<dyn Document>);
    dom.rebuild_in_place();
    for _ in 0..8 {
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(5), dom.wait_for_work()).await;
        dom.render_immediate_to_vec();
    }
    assert_eq!(
        document.copied.borrow().as_slice(),
        ["A \"quoted\" loan\\summary\nwith <tags> and €."]
    );
}
