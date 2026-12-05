//! Exercises post-borrow publication, installation identity, and optional history.
use super::*;
use ::dioxus::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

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
