//! Exercises post-borrow publication, installation identity, and optional history.
use super::*;
use ::dioxus::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Groups actual preview propagations and preserves redo through cancellation.
#[test]
fn gesture_has_one_history_step_and_preserves_host_groups() {
    let (_dom, sheet, observed) = mounted(factory());
    let bind = sheet.cell("x");
    let identity = sheet.instance();
    sheet.start_recording("s/v1".into(), &["x"]).unwrap();
    bind.begin_gesture().unwrap();
    let before_rejection = observed.borrow().events.len();
    let competing = sheet.cell("x");
    assert_eq!(
        competing.begin_gesture(),
        Err(BindingError::GestureInProgress)
    );
    assert_eq!(
        sheet.cell("result").begin_gesture(),
        Err(BindingError::GestureInProgress)
    );
    assert_eq!(observed.borrow().events.len(), before_rejection);
    assert!(!sheet.can_undo().unwrap());
    assert!(sheet.last_recording().is_none());
    for text in ["2", "3", "4"] {
        bind.submit(text.into());
        assert_eq!(bind.view().unwrap().text, text);
        assert!(!sheet.can_undo().unwrap());
        assert!(sheet.last_recording().is_none());
    }
    sheet.apply(
        &[CellEdit {
            key: "x".into(),
            canonical: "9".into(),
        }],
        UpdateOrigin::Recovery,
    );
    assert_eq!(bind.view().unwrap().text, "4");
    assert!(matches!(
        observed.borrow().events.last().unwrap().0,
        HostOutcome::Rejected(HostRejection::Binding(BindingError::GestureInProgress))
    ));
    assert!(bind.commit_gesture().unwrap());
    assert!(sheet.last_recording().is_some());
    assert!(!bind.commit_gesture().unwrap());
    let events = observed.borrow();
    let commits: Vec<_> = events
        .events
        .iter()
        .filter_map(|(_, change, _)| match change {
            Some(ModelChange::Committed { transactions, .. }) => Some(transactions),
            _ => None,
        })
        .collect();
    assert_eq!(
        commits,
        vec![&vec![
            vec![CellEdit {
                key: "x".into(),
                canonical: "2".into()
            }],
            vec![CellEdit {
                key: "x".into(),
                canonical: "3".into()
            }],
            vec![CellEdit {
                key: "x".into(),
                canonical: "4".into()
            }],
        ]]
    );
    assert_eq!(
        events
            .events
            .iter()
            .filter(|(_, c, _)| matches!(c, Some(ModelChange::Preview)))
            .count(),
        3
    );
    assert_eq!(events.events.last().unwrap().2.as_ref().unwrap(), "4");
    drop(events);
    let reset = sheet.reset_revision();
    assert!(sheet.undo().unwrap());
    assert_eq!(bind.view().unwrap().text, "1");
    assert!(sheet.reset_revision() > reset);
    bind.begin_gesture().unwrap();
    bind.submit("6".into());
    assert!(bind.cancel_gesture().unwrap());
    assert_eq!(bind.view().unwrap().text, "1");
    assert!(sheet.can_redo().unwrap());
    assert!(sheet.redo().unwrap());
    assert_eq!(bind.view().unwrap().text, "4");
    assert_eq!(sheet.instance(), identity);
    bind.begin_gesture().unwrap();
    bind.submit("7".into());
    assert!(sheet.undo().unwrap());
    assert_eq!(bind.view().unwrap().text, "1");
    assert!(sheet.redo().unwrap());
    assert_eq!(bind.view().unwrap().text, "4");
}

/// Keeps conversion rejections usable, but never restores a model after a mutating failure.
#[test]
fn gesture_rejections_preserve_owner_until_mutation_retires_it() {
    let (_dom, sheet, observed) = mounted(factory());
    let bind = sheet.cell("x");
    bind.begin_gesture().unwrap();
    bind.submit("not an integer".into());
    assert_eq!(bind.view().unwrap().text, "1");
    assert!(!sheet.can_undo().unwrap());
    bind.submit("-2".into());
    assert!(
        !sheet
            .cell("result")
            .view()
            .unwrap()
            .flags
            .requirements_valid
    );
    assert!(!bind.view().unwrap().flags.disabled);
    bind.submit("2".into());
    assert!(bind.commit_gesture().unwrap());
    assert!(sheet.undo().unwrap());
    assert_eq!(bind.view().unwrap().text, "1");
    bind.begin_gesture().unwrap();
    bind.submit("0".into());
    assert!(matches!(
        observed.borrow().events.last().unwrap().0,
        HostOutcome::Fatal(_)
    ));
    assert_eq!(bind.cancel_gesture(), Err(BindingError::RetiredInstance));
    assert_eq!(bind.commit_gesture(), Err(BindingError::RetiredInstance));
    assert_eq!(sheet.undo(), Err(BindingError::RetiredInstance));
}

/// Preserves the owned cancellation diagnostic and retires before notifying the host.
#[test]
fn gesture_cancel_publication_failure_retires_without_recovery() {
    let fail = Rc::new(Cell::new(false));
    let should_fail = fail.clone();
    let make: ModelFactory = Rc::new(move || {
        let mut built = factory()()?;
        let id = built.keys["x"];
        let fail = should_fail.clone();
        built.labels.cells.get_mut(&id).unwrap().capture = Box::new(move |parsed| {
            if fail.get() {
                Err(crate::input::InputError::UnsupportedEditor(
                    "cancel capture failed".into(),
                ))
            } else {
                Ok(parsed.read::<i32>(id).unwrap().to_string())
            }
        });
        Ok(built)
    });
    let (_dom, sheet, observed) = mounted(make);
    let bind = sheet.cell("x");
    bind.begin_gesture().unwrap();
    bind.submit("2".into());
    observed.borrow_mut().events.clear();
    fail.set(true);
    assert_eq!(
        bind.cancel_gesture(),
        Err(BindingError::Publication(PublicationError::Input(
            crate::input::InputError::UnsupportedEditor("cancel capture failed".into())
        )))
    );
    assert_eq!(sheet.can_undo(), Err(BindingError::RetiredInstance));
    assert_eq!(sheet.undo(), Err(BindingError::RetiredInstance));
    let observed = observed.borrow();
    assert_eq!(observed.events.len(), 1);
    assert!(matches!(&observed.events[0], (
        HostOutcome::Rejected(HostRejection::Input(crate::input::InputError::UnsupportedEditor(message))),
        None, Err(BindingError::RetiredInstance)
    ) if message == "cancel capture failed"));
}

/// Queues both navigation transitions before delivering a reentrant cancellation callback.
#[test]
fn cancelling_navigation_keeps_host_events_ahead_of_reentrant_commits() {
    let (_dom, sheet, observed) = mounted(factory());
    let bind = sheet.cell("x");
    bind.submit("5".into());
    bind.begin_gesture().unwrap();
    bind.submit("7".into());
    observed.borrow_mut().events.clear();
    observed.borrow_mut().reenter = true;
    assert!(sheet.undo().unwrap());
    let observed = observed.borrow();
    assert_eq!(observed.events.len(), 3);
    assert!(matches!(
        observed.events[0].1,
        Some(ModelChange::GestureCancelled)
    ));
    assert!(matches!(
        observed.events[1].1,
        Some(ModelChange::Navigated(HistoryDirection::Undo))
    ));
    assert!(
        matches!(&observed.events[2].1, Some(ModelChange::Committed { transactions, .. })
        if transactions[0][0].canonical == "6")
    );
}

/// Reports final recorder failure with the committed groups and keeps the accepted model live.
#[test]
fn gesture_recorder_failure_keeps_commit_and_ordered_groups() {
    let captures = Rc::new(Cell::new(0));
    let make: ModelFactory = Rc::new(move || {
        let mut built = factory()()?;
        let id = built.keys["x"];
        let captures = captures.clone();
        built.labels.cells.get_mut(&id).unwrap().capture = Box::new(move |parsed| {
            captures.set(captures.get() + 1);
            if captures.get() == 5 {
                Err(crate::input::InputError::UnsupportedEditor(
                    "capture failed".into(),
                ))
            } else {
                Ok(parsed.read::<i32>(id).unwrap().to_string())
            }
        });
        Ok(built)
    });
    let (_dom, sheet, observed) = mounted(make);
    sheet.start_recording("s/v1".into(), &["result"]).unwrap();
    let bind = sheet.cell("x");
    bind.begin_gesture().unwrap();
    bind.submit("2".into());
    bind.submit("3".into());
    assert!(sheet.last_recording().is_none());
    assert!(bind.commit_gesture().unwrap());
    assert!(matches!(observed.borrow().events.last().unwrap(),
        (HostOutcome::RecordingFailed(_), Some(ModelChange::Committed { transactions, .. }), Ok(value))
        if transactions.len() == 2 && value == "3"));
    assert!(sheet.undo().unwrap());
    assert_eq!(bind.view().unwrap().text, "1");
    assert!(sheet.redo().unwrap());
    assert_eq!(bind.view().unwrap().text, "3");
}

/// Retains callback-time observations without borrowing the model.
#[derive(Default)]
struct Observed {
    sheet: Option<SheetHandle>,
    events: Vec<(
        HostOutcome,
        Option<ModelChange>,
        Result<String, BindingError>,
    )>,
    reenter: bool,
}

/// Builds an editable value with both requirement and runtime failure boundaries.
fn factory() -> ModelFactory {
    Rc::new(|| {
        crate::build_sheet(
            "sheet s { cell x: i32 = 1; out result := 10 / x require { x > 0, positive; }; }",
            "same.adm2",
        )
    })
}

/// Mounts a history-enabled owner and observes callbacks through public APIs.
fn host() -> Element {
    let observed: Rc<RefCell<Observed>> = consume_context();
    let slot = observed.clone();
    let make = try_consume_context::<ModelFactory>().unwrap_or_else(factory);
    let sheet = use_sheet(
        make,
        SheetOptions { history: true },
        EventHandler::new(move |event: SheetEvent| {
            let value = event.sheet.cell("x").view().map(|view| view.text.clone());
            let reenter = {
                let mut observed = observed.borrow_mut();
                let reenter = std::mem::take(&mut observed.reenter);
                observed.events.push((event.outcome, event.change, value));
                reenter
            };
            if reenter {
                event.sheet.cell("x").submit("6".into());
            }
        }),
    )
    .unwrap();
    slot.borrow_mut().sheet = Some(sheet);
    rsx! {}
}

/// Returns a mounted owner and its observable event log.
fn mounted(make: ModelFactory) -> (VirtualDom, SheetHandle, Rc<RefCell<Observed>>) {
    let observed = Rc::new(RefCell::new(Observed::default()));
    let mut dom = VirtualDom::new(host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(make);
    dom.rebuild_in_place();
    let sheet = observed.borrow().sheet.unwrap();
    (dom, sheet, observed)
}

/// Retains typed action deliveries and the originating installation.
#[derive(Default)]
struct Actions {
    sheet: Option<SheetHandle>,
    values: Vec<String>,
    outcomes: Vec<HostOutcome>,
}

/// Builds a derived string gated by an independently editable requirement.
fn action_factory() -> ModelFactory {
    Rc::new(|| {
        crate::build_sheet(
            r#"sheet actions {
                cell ready: bool = true;
                cell text: String = "first" require { ready, permitted; };
                out argument := text;
            }"#,
            "actions.adm2",
        )
    })
}

/// Mounts a typed action whose callback edits the same model.
fn action_host() -> Element {
    let actions: Rc<RefCell<Actions>> = consume_context();
    let outcomes = actions.clone();
    let sheet = use_sheet(
        action_factory(),
        SheetOptions::default(),
        EventHandler::new(move |event: SheetEvent| {
            outcomes.borrow_mut().outcomes.push(event.outcome);
        }),
    )
    .unwrap();
    actions.borrow_mut().sheet = Some(sheet);
    let bind = use_hook(move || sheet.typed_cell::<String>("argument").unwrap());
    rsx! {
        Button {
            bind,
            onaction: move |value| {
                actions.borrow_mut().values.push(value);
                sheet.cell("text").submit("from callback".into());
            },
            "Activate"
        }
    }
}

/// Dispatches a queued native click without first updating the rendered props.
fn click(dom: &VirtualDom, target: ::dioxus::core::ElementId) {
    dioxus_html::set_event_converter(Box::new(dioxus_html::SerializedHtmlEventConverter));
    dom.runtime().handle_event(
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

/// Rechecks queued activation against live requirements and releases ownership before callbacks.
#[test]
fn typed_action_rechecks_validity_and_releases_borrow() {
    let actions = Rc::new(RefCell::new(Actions::default()));
    let mut dom = VirtualDom::new(action_host);
    dom.provide_root_context(actions.clone());
    let mutations = dom.rebuild_to_vec();
    let target = mutations
        .edits
        .iter()
        .find_map(|mutation| match mutation {
            ::dioxus::core::Mutation::NewEventListener { name, id } if name == "click" => Some(*id),

            _ => None,
        })
        .unwrap();
    let sheet = actions.borrow().sheet.unwrap();
    let bind = sheet.typed_cell::<String>("argument").unwrap();
    assert!(bind.is_valid().unwrap());
    assert!(sheet.cell("argument").view().unwrap().flags.readonly);
    sheet.cell("ready").submit("false".into());
    assert_eq!(bind.clone_argument(), Ok(None));
    click(&dom, target);
    assert!(actions.borrow().values.is_empty());

    sheet.cell("ready").submit("true".into());
    sheet.cell("text").submit("latest".into());
    click(&dom, target);
    assert_eq!(actions.borrow().values, ["latest"]);
    assert_eq!(bind.clone_argument(), Ok(Some("from callback".into())));

    sheet
        .replace(action_factory(), SheetOptions::default())
        .unwrap();
    assert_eq!(bind.is_valid(), Err(BindingError::RetiredInstance));
    assert_eq!(bind.clone_argument(), Err(BindingError::RetiredInstance));
    click(&dom, target);
    assert_eq!(actions.borrow().values, ["latest"]);
    assert!(matches!(
        actions.borrow().outcomes.last(),
        Some(HostOutcome::Rejected(HostRejection::Binding(
            BindingError::RetiredInstance
        )))
    ));
    dom.render_immediate_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("role=\"alert\""), "{html}");
    assert!(
        html.contains("model instance is permanently retired"),
        "{html}"
    );
}

/// Updates the native disabled state from transitive requirements, not output readonly state.
#[test]
fn typed_action_render_tracks_requirement_validity() {
    let actions = Rc::new(RefCell::new(Actions::default()));
    let mut dom = VirtualDom::new(action_host);
    dom.provide_root_context(actions.clone());
    dom.rebuild_in_place();
    let sheet = actions.borrow().sheet.unwrap();
    let enabled = dioxus_ssr::render(&dom);
    assert!(enabled.contains("<button"), "{enabled}");
    assert!(!enabled.contains("disabled"), "{enabled}");
    sheet.cell("ready").submit("false".into());
    dom.render_immediate_to_vec();
    let disabled = dioxus_ssr::render(&dom);
    assert!(disabled.contains("disabled"), "{disabled}");
    assert!(
        !sheet
            .typed_cell::<String>("argument")
            .unwrap()
            .is_valid()
            .unwrap()
    );
    sheet.cell("ready").submit("true".into());
    dom.render_immediate_to_vec();
    let enabled = dioxus_ssr::render(&dom);
    assert!(!enabled.contains("disabled"), "{enabled}");
}

/// Resolves host-schema aliases and refuses authored cells omitted from that schema.
#[test]
fn typed_action_uses_host_schema_keys() {
    let make: ModelFactory = Rc::new(|| {
        let mut built = action_factory()()?;
        built
            .keys
            .insert("host-argument".into(), built.keys["argument"]);
        built.keys.shift_remove("text");
        Ok(built)
    });
    let (_dom, sheet, _) = mounted(make);
    let binding = sheet.typed_cell::<String>("host-argument").unwrap();
    assert!(binding.is_valid().unwrap());
    assert_eq!(binding.clone_argument().unwrap().as_deref(), Some("first"));
    assert!(matches!(
        sheet.typed_cell::<String>("text"),
        Err(BindingError::UnknownKey(key)) if key == "text"
    ));
}

/// Keeps action argument bounds independent of core cell equality requirements.
#[derive(Clone)]
struct NoEquality(Vec<String>);

/// Type-checks component props for an argument with no equality operation.
fn no_equality_action(sheet: SheetHandle) -> Result<Element, BindingError> {
    let bind = sheet.typed_cell::<NoEquality>("argument")?;
    let handler = EventHandler::new(|value: NoEquality| {
        assert!(!value.0.is_empty());
    });
    let props = ButtonProps {
        bind: bind.clone(),
        onaction: handler,
        children: rsx! { "Send" },
    };
    assert!(props == props.clone());
    Ok(rsx! { Button { bind, onaction: handler, "Send" } })
}

/// Compares action props by binding and callback identity, never the current cell value.
#[test]
fn typed_action_props_compare_binding_and_handler_identity() {
    /// Retains two distinct scope-owned callback identities.
    type Handlers = Rc<RefCell<Option<[EventHandler<String>; 2]>>>;

    /// Allocates action callbacks inside a mounted scope.
    fn callback_host() -> Element {
        let _ = host();
        let handlers: Handlers = consume_context();
        *handlers.borrow_mut() = Some([
            EventHandler::new(|_: String| {}),
            EventHandler::new(|_: String| {}),
        ]);
        rsx! {}
    }

    let observed = Rc::new(RefCell::new(Observed::default()));
    let handlers = Handlers::default();
    let mut dom = VirtualDom::new(callback_host);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(handlers.clone());
    dom.provide_root_context(action_factory());
    dom.rebuild_in_place();
    let sheet = observed.borrow().sheet.unwrap();
    let [first_handler, second_handler] = handlers.borrow().unwrap();
    {
        let props = ButtonProps {
            bind: sheet.typed_cell::<String>("argument").unwrap(),
            onaction: first_handler,
            children: rsx! { "Send" },
        };
        assert!(props == props.clone());
        sheet.cell("text").submit("changed".into());
        assert!(props.bind == sheet.typed_cell::<String>("argument").unwrap());
        let other_cell = ButtonProps {
            bind: sheet.typed_cell::<String>("text").unwrap(),
            ..props.clone()
        };
        assert!(props != other_cell);
        let other_handler = ButtonProps {
            onaction: second_handler,
            ..props.clone()
        };
        assert!(props != other_handler);
        sheet
            .replace(action_factory(), SheetOptions::default())
            .unwrap();
        let other_installation = ButtonProps {
            bind: sheet.typed_cell::<String>("argument").unwrap(),
            ..props.clone()
        };
        assert!(props != other_installation);
    }
}

/// Rejects missing keys, wrong argument types, and expired scopes without inventing values.
#[test]
fn typed_action_reports_key_type_and_unavailable_errors() {
    let (dom, sheet, _) = mounted(action_factory());
    assert!(matches!(
        sheet.typed_cell::<String>("missing"),
        Err(BindingError::UnknownKey(key)) if key == "missing"
    ));
    let mismatch = BindingError::TypeMismatch {
        key: "argument".into(),
        expected: std::any::TypeId::of::<i32>(),
        actual: std::any::TypeId::of::<String>(),
    };
    assert!(matches!(
        sheet.typed_cell::<i32>("argument"),
        Err(error) if error == mismatch
    ));
    assert!(mismatch.to_string().contains("argument"));
    // Core registration requires PartialEq; the binding and component do not.
    dom.in_runtime(|| {
        assert!(matches!(
            no_equality_action(sheet),
            Err(BindingError::TypeMismatch { expected, .. })
                if expected == std::any::TypeId::of::<NoEquality>()
        ));
    });
    let bind = sheet.typed_cell::<String>("argument").unwrap();
    drop(dom);
    assert_eq!(bind.is_valid(), Err(BindingError::Unavailable));
    assert_eq!(bind.clone_argument(), Err(BindingError::Unavailable));
    assert!(matches!(
        sheet.typed_cell::<String>("argument"),
        Err(BindingError::Unavailable)
    ));
}

/// Uses contributing requirements rather than writability or unrelated requirements.
#[test]
fn typed_action_accepts_forced_derived_and_output_cells() {
    let make: ModelFactory = Rc::new(|| {
        crate::build_sheet(
            r#"sheet s {
                cell input: String = "value";
                cell derived: String = "";
                cell forced: String = "";
                cell other: i32 = -1 require { other > 0, unrelated; };
                relationship { derived := input; input := derived; }
                relationship { forced := "fixed"; }
                out argument := derived;
            }"#,
            "capabilities.adm2",
        )
    });
    let (_dom, sheet, _) = mounted(make);
    sheet.cell("input").submit("value".into());
    assert!(
        !sheet
            .typed_cell::<i32>("other")
            .unwrap()
            .is_valid()
            .unwrap()
    );
    let forced = sheet.cell("forced").view().unwrap();
    assert!(forced.flags.disabled && forced.flags.forced);
    assert!(sheet.cell("argument").view().unwrap().flags.readonly);
    let derived = ["input", "derived"]
        .into_iter()
        .find(|key| !sheet.cell(key).view().unwrap().is_source)
        .unwrap();
    for (key, expected) in [
        (derived, "value"),
        ("forced", "fixed"),
        ("argument", "value"),
    ] {
        let binding = sheet.typed_cell::<String>(key).unwrap();
        assert!(binding.is_valid().unwrap());
        assert_eq!(binding.clone_argument().unwrap().as_deref(), Some(expected));
    }
}

/// Mounts a compound action that mutates its owned argument independently of the model.
fn compound_action_host() -> Element {
    let make: ModelFactory = consume_context();
    let actions: Rc<RefCell<Actions>> = consume_context();
    let sheet = use_sheet(make, SheetOptions::default(), EventHandler::new(|_| {})).unwrap();
    actions.borrow_mut().sheet = Some(sheet);
    rsx! {
        Button {
            bind: sheet.typed_cell::<Vec<Vec<String>>>("compound").unwrap(),
            onaction: move |mut value: Vec<Vec<String>>| {
                value[0][0].push_str(" callback");
                actions.borrow_mut().values.push(value[0][0].clone());
            },
            "Send compound"
        }
    }
}

/// Returns independent nested owned values without requiring scalar codecs.
#[test]
fn typed_action_compound_clones_are_independent() {
    let make: ModelFactory = Rc::new(|| {
        let mut built = action_factory()()?;
        let id = built.parsed.add_cell(vec![vec!["original".to_owned()]]);
        built.parsed.cell_names.insert(
            "compound".into(),
            (
                id,
                adam_lang::type_registry::TypeShape::Named(
                    std::any::TypeId::of::<Vec<Vec<String>>>(),
                ),
            ),
        );
        built.keys.insert("compound".into(), id);
        built.labels = crate::labels_from_cell_names(&built.parsed, &built.parsed.cell_names);
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    let actions = Rc::new(RefCell::new(Actions::default()));
    let mut dom = VirtualDom::new(compound_action_host);
    dom.provide_root_context(actions.clone());
    dom.provide_root_context(make);
    let mutations = dom.rebuild_to_vec();
    let sheet = actions.borrow().sheet.unwrap();
    let target = mutations
        .edits
        .iter()
        .find_map(|mutation| match mutation {
            ::dioxus::core::Mutation::NewEventListener { name, id } if name == "click" => Some(*id),
            _ => None,
        })
        .unwrap();
    let bind = sheet.typed_cell::<Vec<Vec<String>>>("compound").unwrap();
    assert!(!sheet.cell("compound").view().unwrap().codec_supported);
    let mut first = bind.clone_argument().unwrap().unwrap();
    let mut second = bind.clone_argument().unwrap().unwrap();
    first[0][0].push_str(" changed");
    second[0].push("second".into());
    assert_eq!(first, [vec!["original changed"]]);
    assert_eq!(second, [vec!["original", "second"]]);
    assert_eq!(bind.clone_argument().unwrap().unwrap(), [vec!["original"]]);
    click(&dom, target);
    click(&dom, target);
    assert_eq!(
        actions.borrow().values,
        ["original callback", "original callback"]
    );
    assert_eq!(bind.clone_argument().unwrap().unwrap(), [vec!["original"]]);
}

/// Publishes navigation retirement to settled reactive consumers with its original diagnostic.
#[test]
fn navigation_publication_failure_notifies_reactive_consumers() {
    /// Retains memo evaluations independently of the model and event callback.
    type Availability = Rc<RefCell<Vec<Result<bool, BindingError>>>>;

    /// Tracks navigation availability through a memo without another reactive trigger.
    #[component]
    fn AvailabilityObserver(sheet: SheetHandle) -> Element {
        let observed: Availability = consume_context();
        let available = use_memo(move || sheet.can_undo());
        observed.borrow_mut().push(available());
        rsx! {}
    }

    /// Mounts the normal callback fixture and a reactive availability observer.
    fn app() -> Element {
        let _ = host();
        let observed: Rc<RefCell<Observed>> = consume_context();
        let sheet = observed.borrow().sheet.unwrap();
        rsx! { AvailabilityObserver { sheet } }
    }

    let captures = Rc::new(Cell::new(0));
    let fail = Rc::new(Cell::new(false));
    let capture_count = captures.clone();
    let should_fail = fail.clone();
    let make: ModelFactory = Rc::new(move || {
        let mut built = factory()()?;
        let id = built.keys["x"];
        let captures = capture_count.clone();
        let fail = should_fail.clone();
        built.labels.cells.get_mut(&id).unwrap().capture = Box::new(move |parsed| {
            captures.set(captures.get() + 1);
            if fail.get() {
                Err(crate::input::InputError::UnsupportedEditor(
                    "undo capture failed".into(),
                ))
            } else {
                Ok(parsed.read::<i32>(id).unwrap().to_string())
            }
        });
        Ok(built)
    });
    let observed = Rc::new(RefCell::new(Observed::default()));
    let availability = Availability::default();
    let mut dom = VirtualDom::new(app);
    dom.provide_root_context(observed.clone());
    dom.provide_root_context(availability.clone());
    dom.provide_root_context(make);
    dom.rebuild_in_place();
    let sheet = observed.borrow().sheet.unwrap();
    sheet.start_recording("s/v1".into(), &["result"]).unwrap();
    sheet.cell("x").submit("5".into());
    dom.render_immediate_to_vec();
    assert_eq!(availability.borrow().last(), Some(&Ok(true)));
    let recording = sheet.last_recording().unwrap();
    let before = captures.get();
    observed.borrow_mut().events.clear();
    fail.set(true);

    let error = sheet.undo().unwrap_err();
    dom.render_immediate_to_vec();
    assert_eq!(
        availability.borrow().last(),
        Some(&Err(BindingError::RetiredInstance))
    );
    assert_eq!(
        error,
        BindingError::Publication(PublicationError::Input(
            crate::input::InputError::UnsupportedEditor("undo capture failed".into())
        ))
    );
    assert_eq!(captures.get(), before + 1);
    assert!(Rc::ptr_eq(&recording, &sheet.last_recording().unwrap()));
    assert_eq!(
        sheet.inspect(|_, _| panic!("retired model must not be inspected")),
        Err::<(), _>(BindingError::RetiredInstance)
    );
    assert_eq!(sheet.undo(), Err(BindingError::RetiredInstance));
    assert_eq!(sheet.redo(), Err(BindingError::RetiredInstance));
    assert_eq!(captures.get(), before + 1);
    let observed = observed.borrow();
    assert_eq!(observed.events.len(), 1);
    assert!(matches!(
        &observed.events[0],
        (
            HostOutcome::Rejected(HostRejection::Input(
                crate::input::InputError::UnsupportedEditor(message)
            )),
            None,
            Err(BindingError::RetiredInstance)
        ) if message == "undo capture failed"
    ));
}

/// Accepts an invalid initial requirement without disabling its input.
#[test]
fn owner_publishes_initial_false_output_requirement() {
    let owner = SheetOwner::new(crate::build_sheet(
        "sheet s { cell amount: i32 = 0; out total := amount require { total > 0, positive; }; }",
        "initial-output.adm2").unwrap(), SheetOptions::default()).unwrap();
    let amount = owner
        .views()
        .iter()
        .find(|view| view.key == "amount")
        .unwrap();
    assert!(amount.flags.requirements_valid);
    assert!(!amount.flags.disabled && !amount.flags.readonly && !amount.flags.invalid);
    let total = owner
        .views()
        .iter()
        .find(|view| view.key == "total")
        .unwrap();
    assert!(!total.flags.requirements_valid);
    let issue = &total.issues[0];
    assert_eq!(issue.requirement.as_deref(), Some("positive"));
    assert!(
        issue.labels[0]
            .location
            .as_ref()
            .unwrap()
            .source
            .text()
            .contains("total > 0, positive")
    );
}

/// Preserves live inspection and redo on conversion rejection without a commit event.
#[test]
fn rejected_conversion_preserves_redo_and_instance() {
    let (_dom, sheet, observed) = mounted(factory());
    let binding = sheet.cell("x");
    binding.submit("4".into());
    assert!(sheet.undo().unwrap());
    let before = binding.view().unwrap();
    binding.submit("bad".into());
    assert!(Rc::ptr_eq(&before, &binding.view().unwrap()));
    assert!(sheet.inspect(|_, _| ()).is_ok());
    assert!(sheet.can_redo().unwrap());
    assert!(sheet.redo().unwrap());
    assert_eq!(binding.view().unwrap().text, "4");
    let observed = observed.borrow();
    assert!(matches!(
        observed.events[0].1,
        Some(ModelChange::Committed { .. })
    ));
    assert_eq!(
        observed.events[1].1,
        Some(ModelChange::Navigated(HistoryDirection::Undo))
    );
    assert!(matches!(
        observed.events[2],
        (HostOutcome::Rejected(HostRejection::Input(_)), None, Ok(_))
    ));
    assert_eq!(
        observed.events[3].1,
        Some(ModelChange::Navigated(HistoryDirection::Redo))
    );
}

/// Emits actual ordered groups for invalid commits and no groups for navigation or no-ops.
#[test]
fn committed_events_are_distinct_from_navigation_and_empty_apply() {
    let (_dom, sheet, observed) = mounted(factory());
    sheet.apply(&[], UpdateOrigin::User);
    let edits = [
        CellEdit {
            key: "x".into(),
            canonical: "-3".into(),
        },
        CellEdit {
            key: "x".into(),
            canonical: "-2".into(),
        },
    ];
    sheet.apply(&edits, UpdateOrigin::User);
    let invalid = sheet.cell("x").view().unwrap();
    assert_eq!(invalid.text, "-2");
    assert!(
        !sheet
            .cell("result")
            .view()
            .unwrap()
            .flags
            .requirements_valid
    );
    assert!(sheet.undo().unwrap());
    assert!(
        sheet
            .cell("result")
            .view()
            .unwrap()
            .flags
            .requirements_valid
    );
    assert!(sheet.redo().unwrap());
    assert!(
        !sheet
            .cell("result")
            .view()
            .unwrap()
            .flags
            .requirements_valid
    );
    let observed = observed.borrow();
    assert!(observed.events[0].1.is_none());
    assert_eq!(
        observed.events[1].1,
        Some(ModelChange::Committed {
            transactions: vec![edits.to_vec()],
            origin: UpdateOrigin::User,
        })
    );
    assert!(observed.events.iter().all(|(_, _, value)| value.is_ok()));
}

/// Delivers queued rejection callbacks after inspection ends and permits callback reentry.
#[test]
fn callbacks_run_after_borrow_and_reenter_in_order() {
    let (_dom, sheet, observed) = mounted(factory());
    observed.borrow_mut().reenter = true;
    sheet
        .inspect(|parsed, _| {
            sheet.cell("x").submit("5".into());
            assert!(observed.borrow().events.is_empty());
            assert_eq!(*parsed.read::<i32>(parsed.cell_names["x"].0).unwrap(), 1);
        })
        .unwrap();
    let observed = observed.borrow();
    assert_eq!(observed.events.len(), 2);
    assert!(matches!(
        observed.events[0],
        (
            HostOutcome::Rejected(HostRejection::Binding(BindingError::ReentrantMutation)),
            None,
            Ok(_)
        )
    ));
    assert_eq!(observed.events[0].2, Ok("1".into()));
    assert_eq!(observed.events[1].2, Ok("6".into()));
    assert_eq!(sheet.cell("x").view().unwrap().text, "6");
}

/// Queues factory-initiated writes and widget errors until installation is published.
#[test]
fn replacement_factory_outcomes_follow_publication() {
    let (_dom, sheet, observed) = mounted(factory());
    let old = sheet.cell("x");
    let make: ModelFactory = Rc::new(move || {
        sheet.cell("x").submit("9".into());
        sheet.stop_recording();
        assert!(sheet.last_recording().is_none());
        sheet
            .cell("x")
            .report(HostRejection::Binding(BindingError::Unavailable));
        factory()()
    });
    sheet.replace(make, SheetOptions { history: true }).unwrap();
    assert!(matches!(old.view(), Err(BindingError::RetiredInstance)));
    assert!(!sheet.can_undo().unwrap());
    let observed = observed.borrow();
    assert_eq!(observed.events.len(), 5);
    assert!(
        observed.events[..4]
            .iter()
            .all(|(_, change, value)| change.is_none() && value == &Ok("1".into()))
    );
    assert_eq!(observed.events[4].1, Some(ModelChange::Installed));
}

/// Drains factory reentrancy after a failed replacement while retaining old bindings.
#[test]
fn failed_replacement_factory_delivers_queued_outcomes() {
    let (_dom, sheet, observed) = mounted(factory());
    let old = sheet.cell("x");
    let make: ModelFactory = Rc::new(move || {
        sheet.cell("x").submit("9".into());
        crate::build_sheet("sheet broken { cell }", "invalid.adm2")
    });
    assert!(sheet.replace(make, SheetOptions::default()).is_err());
    assert_eq!(old.view().unwrap().text, "1");
    let observed = observed.borrow();
    assert_eq!(observed.events.len(), 1);
    assert!(observed.events[0].1.is_none());
    assert_eq!(observed.events[0].2, Ok("1".into()));
}

/// Discards a failed model and forbids navigation, inspection, and implicit reconstruction.
#[test]
fn fatal_retirement_never_consults_the_model_again() {
    let (_dom, sheet, observed) = mounted(factory());
    sheet.cell("x").submit("4".into());
    sheet.cell("x").submit("0".into());
    assert_eq!(
        sheet.inspect(|_, _| panic!("failed model")),
        Err(BindingError::RetiredInstance)
    );
    assert_eq!(sheet.can_undo(), Err(BindingError::RetiredInstance));
    assert_eq!(sheet.undo(), Err(BindingError::RetiredInstance));
    assert_eq!(sheet.redo(), Err(BindingError::RetiredInstance));
    let calls = Rc::new(Cell::new(0_usize));
    let marker = calls.clone();
    assert!(
        sheet
            .replace(
                Rc::new(move || {
                    marker.set(marker.get() + 1);
                    factory()()
                }),
                SheetOptions::default()
            )
            .is_err()
    );
    assert_eq!(calls.get(), 0);
    let observed = observed.borrow();
    assert!(matches!(
        observed.events[1],
        (
            HostOutcome::Fatal(_),
            None,
            Err(BindingError::RetiredInstance)
        )
    ));
}

/// Recorder failure retains and announces the commit once; navigation records nothing.
#[test]
fn recording_failure_callback_observes_committed_publication() {
    let captures = Rc::new(Cell::new(0));
    let make: ModelFactory = Rc::new(move || {
        let mut built = factory()()?;
        let id = built.keys["x"];
        let captures = captures.clone();
        built.labels.cells.get_mut(&id).unwrap().capture = Box::new(move |parsed| {
            captures.set(captures.get() + 1);
            if captures.get() == 4 {
                Err(crate::input::InputError::UnsupportedEditor(
                    "capture failed".into(),
                ))
            } else {
                Ok(parsed.read::<i32>(id).unwrap().to_string())
            }
        });
        Ok(built)
    });
    let (_dom, sheet, observed) = mounted(make);
    sheet.start_recording("s/v1".into(), &["result"]).unwrap();
    sheet.cell("x").submit("5".into());
    assert!(sheet.undo().unwrap());
    assert!(sheet.redo().unwrap());
    assert!(sheet.last_recording().is_none());
    sheet.cell("x").submit("6".into());
    let observed = observed.borrow();
    assert!(matches!(
        observed.events[0],
        (
            HostOutcome::RecordingFailed(_),
            Some(ModelChange::Committed { .. }),
            Ok(_)
        )
    ));
    assert_eq!(observed.events[0].2, Ok("5".into()));
    assert_eq!(
        observed
            .events
            .iter()
            .filter(|(_, change, _)| matches!(change, Some(ModelChange::Committed { .. })))
            .count(),
        2
    );
}

/// Fresh playback and installation retire old bindings and keep roots independent.
#[test]
fn reactive_recording_installation_and_independent_roots() {
    let (_first_dom, first, _) = mounted(factory());
    let (_second_dom, second, _) = mounted(factory());
    first.start_recording("s/v1".into(), &["result"]).unwrap();
    first.cell("x").submit("5".into());
    let recording = first.last_recording().unwrap();
    assert!(Rc::ptr_eq(&recording, &first.last_recording().unwrap()));
    let captured = first.capture("s/v1", &["result"]).unwrap();
    first.stop_recording();
    first.cell("x").submit("6".into());
    let old = first.cell("x");
    first
        .playback(
            factory(),
            "s/v1".into(),
            &captured,
            SheetOptions { history: true },
        )
        .unwrap();
    assert!(!first.can_undo().unwrap());
    assert!(matches!(old.view(), Err(BindingError::RetiredInstance)));
    old.submit("9".into());
    assert_eq!(first.cell("x").view().unwrap().text, "5");
    assert!(first.last_recording().is_none());
    let mut candidate =
        SheetOwner::new(factory()().unwrap(), SheetOptions { history: true }).unwrap();
    assert!(matches!(
        candidate.apply(
            &[CellEdit {
                key: "x".into(),
                canonical: "2".into()
            }],
            UpdateOrigin::User
        ),
        HostOutcome::Accepted
    ));
    assert!(candidate.can_undo().unwrap());
    first.install(candidate).unwrap();
    assert!(!first.can_undo().unwrap());
    assert_eq!(first.cell("x").view().unwrap().text, "2");
    assert_eq!(second.cell("x").view().unwrap().text, "1");
    second.cell("x").submit("7".into());
    assert_eq!(first.cell("x").view().unwrap().text, "2");
}

/// A retired candidate cannot replace a live installation.
#[test]
fn install_rejects_an_unavailable_candidate() {
    let (_dom, sheet, _) = mounted(factory());
    let mut candidate = SheetOwner::new(factory()().unwrap(), SheetOptions::default()).unwrap();
    assert!(matches!(
        candidate.apply(
            &[CellEdit {
                key: "x".into(),
                canonical: "0".into()
            }],
            UpdateOrigin::User
        ),
        HostOutcome::Fatal(_)
    ));
    assert_eq!(sheet.install(candidate), Err(BindingError::RetiredInstance));
    assert_eq!(sheet.cell("x").view().unwrap().text, "1");
}

/// Retains hook results and a render trigger without accessing private owner state.
#[derive(Default)]
struct Cached {
    tick: Option<Signal<bool>>,
    results: Vec<Result<SheetHandle, Rc<crate::BuildError>>>,
}

/// Reuses successful owners and the exact construction diagnostic across renders.
#[test]
fn use_sheet_caches_success_and_failure_across_renders() {
    /// Calls the initialization hook with a distinct factory on each render.
    fn app(fail: bool) -> Element {
        let (calls, observed): (Rc<Cell<usize>>, Rc<RefCell<Cached>>) = consume_context();
        let tick = use_signal(|| false);
        let _ = tick();
        let make: ModelFactory = Rc::new(move || {
            calls.set(calls.get() + 1);
            crate::build_sheet(
                if fail {
                    "sheet s { cell }"
                } else {
                    "sheet s {}"
                },
                "s.adm2",
            )
        });
        let result = use_sheet(make, SheetOptions::default(), EventHandler::new(|_| {}));
        let mut observed = observed.borrow_mut();
        observed.tick = Some(tick);
        observed.results.push(result);
        rsx! {}
    }
    for fail in [false, true] {
        let observed = Rc::new(RefCell::new(Cached::default()));
        let calls = Rc::new(Cell::new(0_usize));
        let mut dom = VirtualDom::new_with_props(app, fail);
        dom.provide_root_context((calls.clone(), observed.clone()));
        dom.rebuild_in_place();
        observed.borrow().tick.unwrap().set(true);
        dom.render_immediate_to_vec();
        assert_eq!(calls.get(), 1);
        let observed = observed.borrow();
        assert_eq!(observed.results.len(), 2);
        match (&observed.results[0], &observed.results[1]) {
            (Ok(first), Ok(second)) => assert!(first == second),
            (Err(first), Err(second)) => assert!(Rc::ptr_eq(first, second)),
            _ => panic!("cached initialization changed category"),
        }
    }
}
