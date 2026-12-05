//! Tests public transaction, recovery, scalar-codec, and publication contracts.

use super::*;

/// Exposes key-owned previews without requiring a reactive UI host.
#[test]
fn owner_gesture_groups_bound_submissions_and_cancels_without_history() {
    let built = crate::build_sheet("sheet s { cell x: i32 = 1; }", "gesture.adm2").unwrap();
    let mut owner = SheetOwner::new(built, SheetOptions::default()).unwrap();
    owner.begin_gesture("x").unwrap();
    assert!(matches!(
        owner.submit("x", "2".into()),
        HostOutcome::Accepted
    ));
    assert_eq!(owner.views()[0].text, "2");
    assert!(matches!(
        owner.apply(&[edit("x", "9")], UpdateOrigin::User),
        HostOutcome::Rejected(HostRejection::Binding(BindingError::GestureInProgress))
    ));
    assert!(owner.cancel_gesture("x").unwrap());
    assert_eq!(owner.views()[0].text, "1");
    owner.begin_gesture("x").unwrap();
    assert!(matches!(
        owner.submit("x", "3".into()),
        HostOutcome::Accepted
    ));
    assert!(matches!(
        owner.commit_gesture("x").unwrap(),
        Some(HostOutcome::Accepted)
    ));
    assert!(!owner.undo().unwrap());
    assert_eq!(owner.views()[0].text, "3");
}
use crate::{BuildError, BuiltSheet, PreparedWrite, build_sheet};
use adam_rs::Method;
use std::{cell::Cell, rc::Rc};

/// Exposes recorder failure without losing accepted gesture history or retrying capture.
#[test]
fn owner_gesture_recorder_failure_is_observable_without_retry() {
    let fail = Rc::new(Cell::new(false));
    let captures = Rc::new(Cell::new(0));
    let mut built = build_sheet("sheet s { cell x: i32 = 1; }", "capture.adm2").unwrap();
    let id = built.keys["x"];
    let failing = fail.clone();
    let count = captures.clone();
    built.labels.cells.get_mut(&id).unwrap().capture = Box::new(move |parsed| {
        count.set(count.get() + 1);
        if failing.get() {
            Err(crate::input::InputError::UnsupportedEditor(
                "capture failed".into(),
            ))
        } else {
            Ok(parsed.read::<i32>(id).unwrap().to_string())
        }
    });
    let mut owner = SheetOwner::new(built, SheetOptions { history: true }).unwrap();
    owner.start_recording("s/v1".into(), &["x"]).unwrap();
    owner.begin_gesture("x").unwrap();
    assert!(matches!(
        owner.submit("x", "3".into()),
        HostOutcome::Accepted
    ));
    fail.set(true);
    let outcome = owner.commit_gesture("x").unwrap();
    assert!(
        matches!(outcome, Some(HostOutcome::RecordingFailed(CaptureError::Encoding {
        key, error: crate::input::InputError::UnsupportedEditor(message),
    })) if key == "x" && message == "capture failed")
    );
    assert_eq!(owner.views()[0].text, "3");
    let captured = captures.get();
    assert!(owner.commit_gesture("x").unwrap().is_none());
    assert_eq!(captures.get(), captured);
    fail.set(false);
    assert!(owner.undo().unwrap());
    assert_eq!(owner.views()[0].text, "1");
    assert!(owner.redo().unwrap());
    assert_eq!(owner.views()[0].text, "3");
    assert!(matches!(
        owner.submit("x", "4".into()),
        HostOutcome::Accepted
    ));
    assert!(owner.recordings().is_empty());
}

/// Captures filtered effective values without replacing recovery aspirations.
#[test]
fn recording_captures_effective_not_aspired_values() {
    let (mut owner, _) = owner();
    owner
        .start_recording("test/v1".into(), &["limited", "limited"])
        .unwrap();
    assert!(matches!(
        owner.apply(&[edit("limited", "20")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    let recording = &owner.recordings()[0];
    assert_eq!(recording.values, [edit("limited", "10")]);
    assert_eq!(
        owner
            .inspect(|p, _| *p.source::<i32>(p.cell_names["limited"].0).unwrap())
            .unwrap(),
        20
    );
    let json = serde_json::to_string(recording.as_ref()).unwrap();
    let persisted: Recording = serde_json::from_str(&json).unwrap();
    let replayed = SheetOwner::playback(
        Rc::new(model),
        "test/v1".into(),
        &persisted,
        SheetOptions::default(),
    )
    .unwrap();
    assert_eq!(
        replayed
            .inspect(|p, _| *p.read::<i32>(p.cell_names["limited"].0).unwrap())
            .unwrap(),
        10
    );
    owner.stop_recording();
    owner.apply(&[edit("limited", "9")], UpdateOrigin::User);
    assert_eq!(owner.recordings().len(), 1);
}

/// Starts a new installation at its current state, not an earlier preview checkpoint.
#[test]
fn installation_does_not_inherit_pending_gesture_or_pre_preview_history() {
    let built = crate::build_sheet("sheet s { cell x: i32 = 1; }", "install.adm2").unwrap();
    let mut owner = SheetOwner::new(built, SheetOptions { history: true }).unwrap();
    owner.begin_gesture("x").unwrap();
    owner.submit("x", "2".into());
    owner.begin_installation();
    assert!(!owner.cancel_gesture("x").unwrap());
    assert!(!owner.undo().unwrap());
    owner.submit("x", "3".into());
    assert!(owner.undo().unwrap());
    assert_eq!(owner.views()[0].text, "2");
}

/// Requires the complete captured group to satisfy a requirement at propagation.
#[test]
fn playback_writes_all_sources_before_propagating() {
    let evaluations = Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = evaluations.clone();
    let factory: ModelFactory = Rc::new(move || {
        let mut built = build_sheet(
            "sheet s { source a: i32 = 1; source b: i32 = 1; source valid: bool = true require { a == b, equal; }; }",
            "batch.adm2",
        )?;
        let result = built.parsed.add_cell(0_i32);
        let observed = observed.clone();
        built
            .parsed
            .add_relationship(vec![Method::from_fn_2_1(
                [built.keys["a"], built.keys["b"]],
                result,
                move |a: &i32, b: &i32| {
                    observed.borrow_mut().push((*a, *b));
                    Ok(*a)
                },
            )])
            .unwrap();
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    let recording = Recording {
        schema_key: "batch/v1".into(),
        values: vec![edit("a", "9"), edit("b", "9")],
    };
    let owner = SheetOwner::playback(
        factory,
        "batch/v1".into(),
        &recording,
        SheetOptions::default(),
    )
    .unwrap();
    assert_eq!(*evaluations.borrow(), [(1, 1), (9, 9)]);
    assert_eq!(
        owner.views().iter().find(|v| v.key == "a").unwrap().text,
        "9"
    );
}

/// Playback and recovery origins never append user action recordings.
#[test]
fn playback_does_not_record_itself() {
    let (mut owner, _) = owner();
    owner.start_recording("test/v1".into(), &[]).unwrap();
    owner.apply(&[edit("limited", "20")], UpdateOrigin::Playback);
    owner.apply(&[edit("limited", "8")], UpdateOrigin::Recovery);
    assert!(owner.recordings().is_empty());
    let captured = owner.capture("test/v1", &[]).unwrap();
    let replayed = SheetOwner::playback(
        Rc::new(model),
        "test/v1".into(),
        &captured,
        SheetOptions::default(),
    )
    .unwrap();
    assert!(replayed.recordings().is_empty());
}

/// Captures self-referencing producers even when they are not unclaimed sources.
#[test]
fn recording_self_reference_and_exact_float() {
    let factory: ModelFactory = Rc::new(|| {
        let mut built = build_sheet("sheet s { cell x: f64 = 1.2345678901234567; }", "self.adm2")?;
        let x = built.keys["x"];
        built
            .parsed
            .add_relationship(vec![Method::from_fn_1_1(x, x, |x: &f64| Ok(*x))])
            .unwrap();
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    let owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    assert!(
        !owner
            .inspect(|p, _| p.is_source(p.cell_names["x"].0))
            .unwrap()
    );
    assert_ne!(
        owner
            .inspect(|p, labels| (labels.cells[&p.cell_names["x"].0].display)(p))
            .unwrap(),
        "1.2345678901234567"
    );
    let captured = owner.capture("float/v1", &["x", "x"]).unwrap();
    assert_eq!(captured.values, [edit("x", "1.2345678901234567")]);
    let replayed = SheetOwner::playback(
        factory,
        "float/v1".into(),
        &captured,
        SheetOptions::default(),
    )
    .unwrap();
    assert_eq!(
        replayed
            .inspect(|p, _| p.read::<f64>(p.cell_names["x"].0).unwrap().to_bits())
            .unwrap(),
        1.2345678901234567_f64.to_bits()
    );
}

/// Selects the first registered alias independently of lexical order.
#[test]
fn recording_alias_uses_first_registered_key() {
    for aliases in [["z-first", "a-second"], ["a-second", "z-first"]] {
        let factory: ModelFactory = Rc::new(move || {
            let mut built = build_sheet("sheet s {}", "alias.adm2")?;
            let id = built.parsed.add_source(7_i32);
            built.labels.add_cell::<i32>(id, "value");
            for alias in aliases {
                built.keys.insert(alias.into(), id);
            }
            built.parsed.propagate().unwrap();
            Ok(built)
        });
        let owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
        assert_eq!(
            owner.capture("alias/v1", &[]).unwrap().values,
            [edit(aliases[0], "7")]
        );
        assert_eq!(
            owner.capture("alias/v1", &[aliases[1]]).unwrap().values,
            [edit(aliases[0], "7")]
        );
    }
}

/// Preserves wide integers, custom scalar codecs, private host keys, and aliases.
#[test]
fn recording_private_custom_and_wide_values_round_trip() {
    /// Holds a host-defined scalar that has no display or parsing implementation.
    #[derive(Clone, Debug, PartialEq)]
    struct Token(u8);
    let factory: ModelFactory = Rc::new(|| {
        let mut built = build_sheet(
            "sheet s { cell wide: u128 = 340282366920938463463374607431768211455u128; }",
            "wide.adm2",
        )?;
        let id = built.parsed.add_source(Token(9));
        built.keys.insert("private-token".into(), id);
        built.keys.insert("alias".into(), id);
        built.labels.add_cell_with_codec(
            id,
            "Token",
            crate::ScalarCodec {
                encode: |v: &Token| format!("token:{}", v.0),
                decode: |text| {
                    text.strip_prefix("token:")
                        .and_then(|v| v.parse().ok())
                        .map(Token)
                        .ok_or_else(|| crate::input::InputError::Lexical(text.into()))
                },
            },
        );
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    let owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    let captured = owner.capture("custom/v1", &[]).unwrap();
    assert_eq!(captured.values.len(), 2);
    assert!(captured.values.contains(&edit("private-token", "token:9")));
    assert!(
        captured
            .values
            .contains(&edit("wide", "340282366920938463463374607431768211455"))
    );
    let replayed = SheetOwner::playback(
        factory,
        "custom/v1".into(),
        &captured,
        SheetOptions::default(),
    )
    .unwrap();
    assert_eq!(
        replayed
            .inspect(|p, _| *p.read::<u128>(p.cell_names["wide"].0).unwrap())
            .unwrap(),
        u128::MAX
    );
    assert_eq!(
        replayed
            .views()
            .iter()
            .find(|v| v.key == "private-token")
            .unwrap()
            .text,
        "token:9"
    );
}

/// Empty models capture and replay without manufacturing a user action.
#[test]
fn recording_empty_model_has_empty_sources() {
    let factory: ModelFactory = Rc::new(|| build_sheet("sheet s {}", "empty.adm2"));
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    owner.start_recording("empty/v1".into(), &[]).unwrap();
    assert!(matches!(
        owner.apply(&[], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    let recording = owner.capture("empty/v1", &[]).unwrap();
    assert!(recording.values.is_empty());
    let replayed = SheetOwner::playback(
        factory,
        "empty/v1".into(),
        &recording,
        SheetOptions::default(),
    )
    .unwrap();
    assert!(!replayed.can_undo().unwrap());
    assert!(replayed.recordings().is_empty());
}

/// Retains shared recordings across rejection and explicit aspiration-based recovery.
#[test]
fn recording_rejected_actions_do_not_append() {
    let (mut owner, _) = owner();
    owner
        .start_recording("test/v1".into(), &["limited"])
        .unwrap();
    assert!(matches!(
        owner.apply(&[edit("limited", "20")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    let first = owner.recordings()[0].clone();
    assert!(matches!(
        owner.apply(&[edit("limited", "bad")], UpdateOrigin::User),
        HostOutcome::Rejected(_)
    ));
    assert_eq!(owner.recordings().len(), 1);
    assert!(owner.inspect(|_, _| ()).is_ok());
    assert!(Rc::ptr_eq(&first, &owner.recordings()[0]));
    assert!(matches!(
        owner.apply(&[edit("limited", "7")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert_eq!(owner.recordings().len(), 2);
    assert_eq!(owner.recordings()[1].values, [edit("limited", "7")]);
}

/// Recomputes source membership after each conditional selection.
#[test]
fn recording_conditional_source_changes() {
    let factory: ModelFactory = Rc::new(|| {
        let mut built = build_sheet(
            "sheet s { source enabled: bool = true; source input: i32 = 7; cell result: i32 = 0; }",
            "conditional.adm2",
        )?;
        let relationship = built
            .parsed
            .add_relationship(vec![Method::from_fn_1_1(
                built.keys["input"],
                built.keys["result"],
                |v: &i32| Ok(*v),
            )])
            .unwrap();
        built
            .parsed
            .add_conditional(
                adam_rs::MatchExpr::cell(built.keys["enabled"]),
                vec![(vec![true], vec![relationship])],
                vec![],
            )
            .unwrap();
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    let before = owner.capture("conditional/v1", &["result"]).unwrap();
    assert!(before.values.iter().any(|e| e.key == "input"));
    owner
        .start_recording("conditional/v1".into(), &["result"])
        .unwrap();
    owner.apply(&[edit("enabled", "false")], UpdateOrigin::User);
    let after = &owner.recordings()[0];
    assert!(!after.values.iter().any(|e| e.key == "input"));
    assert!(after.values.iter().any(|e| e.key == "result"));
    let replayed = SheetOwner::playback(
        factory,
        "conditional/v1".into(),
        after,
        SheetOptions::default(),
    )
    .unwrap();
    assert_eq!(
        replayed
            .views()
            .iter()
            .find(|v| v.key == "result")
            .unwrap()
            .text,
        "0"
    );
}

/// Reports unknown results, missing stable identities/codecs, and unavailable models.
#[test]
fn recording_capture_errors_are_explicit() {
    let (mut owner, _) = owner();
    assert!(matches!(
        owner.capture("test/v1", &["absent"]),
        Err(CaptureError::UnknownResult(_))
    ));
    assert!(
        owner
            .start_recording("test/v1".into(), &["absent"])
            .is_err()
    );
    owner.apply(&[edit("left", "bad")], UpdateOrigin::User);
    assert!(owner.capture("test/v1", &[]).is_ok());
    let factory: ModelFactory = Rc::new(|| {
        let mut built = model()?;
        built.parsed.add_source(3_i32);
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    assert!(matches!(
        SheetOwner::new(factory().unwrap(), SheetOptions::default())
            .unwrap()
            .capture("private/v1", &[]),
        Err(CaptureError::UnnamedSource)
    ));
    let factory: ModelFactory = Rc::new(|| {
        let mut built = model()?;
        built
            .labels
            .cells
            .get_mut(&built.keys["limited"])
            .unwrap()
            .codec_supported = false;
        Ok(built)
    });
    assert!(matches!(
        SheetOwner::new(factory().unwrap(), SheetOptions::default())
            .unwrap()
            .capture("unsupported/v1", &["limited"]),
        Err(CaptureError::MissingCodec(_))
    ));
}

/// Preserves typed playback errors without retrying a failed runtime.
#[test]
fn recording_playback_errors_are_classified() {
    let recording = Recording {
        schema_key: "test/v1".into(),
        values: vec![edit("limited", "true")],
    };
    assert!(matches!(
        SheetOwner::playback(
            Rc::new(model),
            "other/v1".into(),
            &recording,
            SheetOptions::default()
        ),
        Err(PlaybackError::Capture(CaptureError::SchemaMismatch { .. }))
    ));
    assert!(matches!(
        SheetOwner::playback(
            Rc::new(model),
            "test/v1".into(),
            &recording,
            SheetOptions::default()
        ),
        Err(PlaybackError::Rejected(HostRejection::Input(_)))
    ));
    let unknown = Recording {
        schema_key: "test/v1".into(),
        values: vec![edit("absent", "1")],
    };
    assert!(matches!(
        SheetOwner::playback(
            Rc::new(model),
            "test/v1".into(),
            &unknown,
            SheetOptions::default()
        ),
        Err(PlaybackError::Rejected(HostRejection::Binding(
            BindingError::UnknownKey(_)
        )))
    ));
    let invalid = Recording {
        schema_key: "test/v1".into(),
        values: vec![edit("valid", "false")],
    };
    assert!(
        SheetOwner::playback(
            Rc::new(model),
            "test/v1".into(),
            &invalid,
            SheetOptions::default()
        )
        .is_ok()
    );
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let factory: ModelFactory = Rc::new(move || {
        count.set(count.get() + 1);
        build_sheet(
            "sheet s { cell divisor: i32 = 1; out result: i32 := 10 / divisor; }",
            "fatal.adm2",
        )
    });
    let fatal = Recording {
        schema_key: "fatal/v1".into(),
        values: vec![edit("divisor", "0")],
    };
    assert!(matches!(
        SheetOwner::playback(factory, "fatal/v1".into(), &fatal, SheetOptions::default()),
        Err(PlaybackError::Fatal(_))
    ));
    assert_eq!(calls.get(), 1);
    assert!(matches!(
        SheetOwner::playback(
            Rc::new(|| build_sheet("bad", "bad.adm2")),
            "test/v1".into(),
            &recording,
            SheetOptions::default()
        ),
        Err(PlaybackError::Build(_))
    ));
}

/// Stops a failed recorder while retaining the newly accepted state and journal.
#[test]
fn recording_failure_preserves_accepted_transaction() {
    let captures = Rc::new(Cell::new(0));
    let counter = captures.clone();
    let factory: ModelFactory = Rc::new(move || {
        let mut built = model()?;
        let counter = counter.clone();
        let id = built.keys["limited"];
        built.labels.cells.get_mut(&id).unwrap().capture = Box::new(move |sheet| {
            counter.set(counter.get() + 1);
            if counter.get() == 4 {
                Err(crate::input::InputError::UnsupportedEditor(
                    "capture unavailable".into(),
                ))
            } else {
                Ok(sheet.read::<i32>(id).unwrap().to_string())
            }
        });
        Ok(built)
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap();
    owner
        .start_recording("record/v1".into(), &["limited"])
        .unwrap();
    assert!(matches!(
        owner.apply(&[edit("limited", "20")], UpdateOrigin::User),
        HostOutcome::RecordingFailed(CaptureError::Encoding { .. })
    ));
    assert_eq!(
        owner
            .views()
            .iter()
            .find(|v| v.key == "limited")
            .unwrap()
            .text,
        "10"
    );
    assert_eq!(
        owner
            .inspect(|p, _| *p.source::<i32>(p.cell_names["limited"].0).unwrap())
            .unwrap(),
        20
    );
    assert!(owner.inspect(|_, _| ()).is_ok());
    assert!(owner.recordings().is_empty());
    assert!(matches!(
        owner.apply(&[edit("limited", "8")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert!(owner.recordings().is_empty());
    assert!(owner.undo().unwrap());
    assert!(owner.redo().unwrap());
    assert_eq!(
        owner
            .views()
            .iter()
            .find(|v| v.key == "limited")
            .unwrap()
            .text,
        "8"
    );
}

/// Creates one canonical edit.
fn edit(key: &str, canonical: &str) -> CellEdit {
    CellEdit {
        key: key.into(),
        canonical: canonical.into(),
    }
}

/// Builds a filtered model with a reversible relationship and a requirement.
fn model() -> Result<BuiltSheet, BuildError> {
    let mut built = build_sheet(
        "sheet s {
            cell limited: i32 = 5 filter 0..=10;
            cell left: i32 = 1;
            cell right: i32 = 1;
            source valid: bool = true require { valid, accepted; };
        }",
        "owner.adm2",
    )?;
    let left = built.keys["left"];
    let right = built.keys["right"];
    built
        .parsed
        .add_relationship(vec![
            Method::from_fn_1_1(left, right, |x: &i32| Ok(*x)),
            Method::from_fn_1_1(right, left, |x: &i32| Ok(*x)),
        ])
        .unwrap();
    let file_name = built.file_name;
    let mut initialized = crate::initialize_sheet(built.parsed)?;
    initialized.file_name = file_name;
    Ok(initialized)
}

/// Counts construction without making recovery policy implicit.
fn owner() -> (SheetOwner, Rc<Cell<usize>>) {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let factory: ModelFactory = Rc::new(move || {
        count.set(count.get() + 1);
        model()
    });
    (
        SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap(),
        calls,
    )
}

/// Conversion of the entire group precedes every write and retains accepted views.
#[test]
fn conversion_rejection_does_not_mutate() {
    let (mut owner, calls) = owner();
    owner.apply(&[edit("left", "7")], UpdateOrigin::User);
    assert!(owner.undo().unwrap());
    let before = owner.views()[0].clone();
    assert!(matches!(
        owner.apply(
            &[edit("limited", "8"), edit("left", "bad")],
            UpdateOrigin::User
        ),
        HostOutcome::Rejected(HostRejection::Input(_))
    ));
    assert!(Rc::ptr_eq(&before, &owner.views()[0]));
    assert_eq!(calls.get(), 1);
    assert!(owner.can_redo().unwrap());
    assert_eq!(
        owner
            .inspect(|p, _| *p.read::<i32>(p.cell_names["limited"].0).unwrap())
            .unwrap(),
        5
    );
    assert!(owner.redo().unwrap());
    assert_eq!(
        owner
            .views()
            .iter()
            .find(|view| view.key == "left")
            .unwrap()
            .text,
        "7"
    );
}

/// Requirements publish invalid editable states and history restores their validity.
#[test]
fn invalid_requirement_navigation_preserves_aspiration_and_direction() {
    let (mut owner, calls) = owner();
    assert!(matches!(
        owner.apply(
            &[edit("limited", "20"), edit("right", "7")],
            UpdateOrigin::User
        ),
        HostOutcome::Accepted
    ));
    let direction = owner
        .inspect(|p, _| p.is_source(p.cell_names["right"].0))
        .unwrap();
    assert!(direction);
    assert!(matches!(
        owner.apply(
            &[edit("left", "9"), edit("valid", "false")],
            UpdateOrigin::Playback
        ),
        HostOutcome::Accepted
    ));
    let invalid = owner
        .views()
        .iter()
        .find(|view| view.key == "valid")
        .unwrap();
    assert_eq!(invalid.text, "false");
    assert!(!invalid.flags.requirements_valid);
    assert!(!invalid.flags.disabled && !invalid.flags.readonly && !invalid.flags.invalid);
    assert!(
        invalid
            .issues
            .iter()
            .any(|issue| issue.requirement.as_deref() == Some("accepted")
                && !issue.labels.is_empty())
    );
    assert!(owner.inspect(|_, _| ()).is_ok());
    assert_eq!(calls.get(), 1);
    assert!(owner.undo().unwrap());
    assert!(
        owner
            .views()
            .iter()
            .all(|view| view.flags.requirements_valid)
    );
    let (aspiration, effective, restored_direction) = owner
        .inspect(|p, _| {
            let limited = p.cell_names["limited"].0;
            (
                *p.source::<i32>(limited).unwrap(),
                *p.read::<i32>(limited).unwrap(),
                p.is_source(p.cell_names["right"].0),
            )
        })
        .unwrap();
    assert_eq!(aspiration, 20);
    assert_eq!(effective, 10);
    assert_eq!(restored_direction, direction);
    assert!(owner.redo().unwrap());
    assert!(
        !owner
            .views()
            .iter()
            .find(|view| view.key == "valid")
            .unwrap()
            .flags
            .requirements_valid
    );
}

/// Fatal propagation retires the instance and forbids further live access.
#[test]
fn propagation_failure_retires_model_without_rebuilding() {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let factory = Rc::new(move || {
        count.set(count.get() + 1);
        build_sheet(
            "sheet s { cell divisor: i32 = 1; out result: i32 := 10 / divisor; }",
            "fatal.adm2",
        )
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap();
    let before = calls.get();
    match owner.apply(&[edit("divisor", "0")], UpdateOrigin::User) {
        HostOutcome::Fatal(failure) => assert_eq!(failure.file_name, "fatal.adm2"),
        other => panic!("expected fatal: {other:?}"),
    }
    assert!(owner.inspect(|_, _| panic!("failed candidate")).is_err());
    assert!(owner.undo().is_err());
    assert!(owner.can_redo().is_err());
    assert!(matches!(
        owner.apply(&[edit("divisor", "2")], UpdateOrigin::Recovery),
        HostOutcome::Rejected(HostRejection::Binding(BindingError::RetiredInstance))
    ));
    assert_eq!(calls.get(), before);
}

/// Write errors remain distinct from conversion and propagation errors.
#[test]
fn write_error_discards_candidate() {
    let factory: ModelFactory = Rc::new(|| {
        let mut built = model()?;
        built
            .labels
            .cells
            .get_mut(&built.keys["left"])
            .unwrap()
            .prepare = Box::new(|_| Ok(PreparedWrite::new(1_u8)));
        Ok(built)
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap();
    assert!(matches!(
        owner.apply(&[edit("left", "1")], UpdateOrigin::User),
        HostOutcome::Rejected(HostRejection::Mutation(_))
    ));
    assert!(owner.inspect(|_, _| ()).is_err());
    assert!(owner.undo().is_err());
    assert!(owner.redo().is_err());
}

/// Two edits publish coherently without requiring any explicit outputs.
#[test]
fn two_edit_transaction_without_outputs() {
    let (mut owner, _) = owner();
    assert!(owner.views().iter().all(|v| !v.flags.disabled));
    assert!(matches!(
        owner.apply(
            &[edit("left", "9"), edit("right", "11")],
            UpdateOrigin::Playback
        ),
        HostOutcome::Accepted
    ));
    assert_eq!(
        owner
            .inspect(|p, _| *p.read::<i32>(p.cell_names["left"].0).unwrap())
            .unwrap(),
        11
    );
}

/// Invalid initial requirements remain editable and history is opt-in.
#[test]
fn invalid_initial_requirements_are_editable_without_history() {
    let mut owner = SheetOwner::new(
        build_sheet(
            "sheet s { cell valid: bool = false require { valid, accepted; }; }",
            "initial.adm2",
        )
        .unwrap(),
        SheetOptions::default(),
    )
    .unwrap();
    assert!(!owner.views()[0].flags.requirements_valid);
    assert!(!owner.undo().unwrap());
    assert!(!owner.redo().unwrap());
    assert!(matches!(
        owner.apply(&[edit("valid", "true")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert!(owner.views()[0].flags.requirements_valid);
    assert!(!owner.can_undo().unwrap());
}

/// Unknown keys and unsupported compounds report typed binding errors.
#[test]
fn unknown_and_unsupported_keys_are_explicit() {
    let mut owner = SheetOwner::new(
        build_sheet(
            "sheet s { cell pair: (i32, bool) = (1, true); }",
            "compound.adm2",
        )
        .unwrap(),
        SheetOptions::default(),
    )
    .unwrap();
    assert_eq!(owner.views().len(), 1);
    assert_eq!(owner.views()[0].text, "(1, true)");
    assert!(!owner.views()[0].codec_supported);
    assert!(owner.views()[0].issues.is_empty());
    assert!(matches!(
        owner.apply(&[edit("absent", "1")], UpdateOrigin::User),
        HostOutcome::Rejected(HostRejection::Binding(BindingError::UnknownKey(_)))
    ));
    assert!(owner.inspect(|_, _| ()).is_ok());
    assert!(matches!(
        owner.apply(&[edit("pair", "(2, false)")], UpdateOrigin::User),
        HostOutcome::Rejected(HostRejection::Binding(BindingError::UnsupportedCodec(_)))
    ));
}

/// Exact capture preserves primitive endpoints and unrounded floating-point values.
#[test]
fn all_primitive_codecs_round_trip_exactly() {
    /// Checks capture/prepare against an independently supplied canonical value.
    fn check<T>(value: T, canonical: &str)
    where
        T: std::any::Any
            + Clone
            + std::fmt::Display
            + std::str::FromStr
            + PartialEq
            + std::fmt::Debug,
        T::Err: std::fmt::Display + 'static,
    {
        let mut sheet = adam_rs::Sheet::new();
        let id = sheet.add_cell(value);
        let mut labels = crate::Labels::new();
        labels.add_cell::<T>(id, "value");
        let meta = &labels.cells[&id];
        assert_eq!((meta.capture)(&sheet).unwrap(), canonical);
        (meta.prepare)(canonical)
            .unwrap()
            .apply(&mut sheet, id)
            .unwrap();
        assert_eq!((meta.capture)(&sheet).unwrap(), canonical);
    }
    check(i8::MIN, "-128");
    check(i16::MIN, "-32768");
    check(i32::MIN, "-2147483648");
    check(i64::MAX, "9223372036854775807");
    check(i128::MIN, "-170141183460469231731687303715884105728");
    check(-123_isize, "-123");
    check(u8::MAX, "255");
    check(u16::MAX, "65535");
    check(u32::MAX, "4294967295");
    check(u64::MAX, "18446744073709551615");
    check(u128::MAX, "340282366920938463463374607431768211455");
    check(123_usize, "123");
    check(1.2345679_f32, "1.2345679");
    check(1.2345678901234567_f64, "1.2345678901234567");
    check(-0.0_f64, "-0");
    check(true, "true");
    check("raw\n\"text\"".to_string(), "raw\n\"text\"");
}

/// A custom codec supports scalar types without Display or FromStr.
#[test]
fn custom_scalar_codec_preserves_values() {
    /// Holds a custom application scalar.
    #[derive(Clone, Debug, PartialEq)]
    struct Token(u8);
    let mut sheet = adam_rs::Sheet::new();
    let id = sheet.add_cell(Token(7));
    let mut labels = crate::Labels::new();
    labels.add_cell_with_codec(
        id,
        "token",
        crate::ScalarCodec {
            encode: |v: &Token| format!("token:{}", v.0),
            decode: |s| {
                s.strip_prefix("token:")
                    .and_then(|v| v.parse().ok())
                    .map(Token)
                    .ok_or_else(|| crate::input::InputError::Lexical(s.into()))
            },
        },
    );
    let meta = &labels.cells[&id];
    assert_eq!((meta.capture)(&sheet).unwrap(), "token:7");
    (meta.prepare)("token:9")
        .unwrap()
        .apply(&mut sheet, id)
        .unwrap();
    assert_eq!(sheet.read::<Token>(id).unwrap(), &Token(9));
    assert!((meta.prepare)("wrong").is_err());
}

/// Range metadata never transports wide integers through binary64.
#[test]
fn exact_range_and_rounded_display_are_separate_from_capture() {
    let built = build_sheet("sheet s {
        cell wide: u64 = 18446744073709551615u64 filter 9007199254740993u64..=18446744073709551615u64;
        cell float: f64 = 1.2345678901234567;
    }", "exact.adm2").unwrap();
    let wide = &built.labels.cells[&built.keys["wide"]];
    let range = wide.exact_range.as_ref().unwrap()(&built.parsed).unwrap();
    assert_eq!(range.min, "9007199254740993");
    assert_eq!(range.max, "18446744073709551615");
    let float = &built.labels.cells[&built.keys["float"]];
    assert_eq!((float.display)(&built.parsed), "1.23");
    assert_eq!(
        (float.capture)(&built.parsed).unwrap(),
        "1.2345678901234567"
    );
}

/// Malformed syntax differs from concrete primitive overflow.
#[test]
fn scalar_conversion_errors_keep_their_classification() {
    let mut sheet = adam_rs::Sheet::new();
    let id = sheet.add_cell(1_i8);
    let mut labels = crate::Labels::new();
    labels.add_cell::<i8>(id, "small");
    let meta = &labels.cells[&id];
    assert!(matches!(
        (meta.prepare)("bad"),
        Err(crate::input::InputError::Lexical(_))
    ));
    assert!(matches!(
        (meta.prepare)("128"),
        Err(crate::input::InputError::TypeRange {
            kind: crate::input::NumberKind::Signed(8),
            ..
        })
    ));
    assert_eq!(*sheet.read::<i8>(id).unwrap(), 1);
}

/// Conversion of later edits prevents even the first prepared write from running.
#[test]
fn conversion_of_all_edits_precedes_the_first_write() {
    let factory: ModelFactory = Rc::new(|| {
        let mut built = model()?;
        built
            .labels
            .cells
            .get_mut(&built.keys["limited"])
            .unwrap()
            .prepare = Box::new(|_| Ok(PreparedWrite::new(1_u8)));
        Ok(built)
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    assert!(matches!(
        owner.apply(
            &[edit("limited", "7"), edit("left", "bad")],
            UpdateOrigin::User
        ),
        HostOutcome::Rejected(HostRejection::Input(_))
    ));
}

/// Public views distinguish derived editability, forced values, and disconnected cells.
#[test]
fn published_flags_follow_model_capabilities() {
    let factory: ModelFactory = Rc::new(|| {
        build_sheet(
            "sheet s {
        cell left: i32 = 1; cell right: i32 = 1; cell unused: bool = false;
        cell forced: i32 = 0;
        relationship { left := right; right := left; }
        relationship { forced := 3; }
        out result: i32 := left + forced;
    }",
            "flags.adm2",
        )
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    let derived = owner
        .views()
        .iter()
        .find(|view| (view.key == "left" || view.key == "right") && !view.is_source)
        .unwrap();
    assert!(!derived.flags.disabled);
    assert!(!derived.flags.readonly);
    assert!(derived.flags.relevant);
    let forced = owner.views().iter().find(|v| v.key == "forced").unwrap();
    assert!(forced.flags.disabled && forced.flags.forced);
    let unused = owner.views().iter().find(|v| v.key == "unused").unwrap();
    assert!(unused.flags.disabled && !unused.flags.relevant);
    let output = owner.views().iter().find(|v| v.key == "result").unwrap();
    assert!(output.flags.readonly);
    assert!(matches!(
        owner.apply(&[edit("result", "2")], UpdateOrigin::User),
        HostOutcome::Rejected(HostRejection::Binding(BindingError::IncompatibleEditor(_)))
    ));
}

/// Unknown scalar types stay in schema order as valid display-only views without a codec.
#[test]
fn unsupported_named_scalar_is_not_omitted() {
    /// Represents a host-defined scalar without a registered codec.
    #[derive(Clone, PartialEq)]
    struct Opaque;
    let factory: ModelFactory = Rc::new(|| {
        let mut built = model()?;
        let id = built.parsed.add_cell(Opaque);
        built.parsed.cell_names.insert(
            "opaque".into(),
            (
                id,
                adam_lang::type_registry::TypeShape::Named(std::any::TypeId::of::<Opaque>()),
            ),
        );
        built.keys.insert("opaque".into(), id);
        built.labels = crate::labels_from_cell_names(&built.parsed, &built.parsed.cell_names);
        built.parsed.propagate().unwrap();
        Ok(built)
    });
    let owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    let view = owner.views().last().unwrap();
    assert_eq!(view.key, "opaque");
    assert!(!view.codec_supported);
    assert!(!view.flags.invalid && view.issues.is_empty());
    assert!(
        owner
            .inspect(|p, labels| (labels.cells[&p.cell_names["opaque"].0].capture)(p).is_err())
            .unwrap()
    );
}

/// Publication errors reject rather than substituting display text.
#[test]
fn capture_errors_never_fall_back_to_display() {
    let captures = Rc::new(Cell::new(0));
    let counter = captures.clone();
    let factory: ModelFactory = Rc::new(move || {
        let mut built = model()?;
        let counter = counter.clone();
        built
            .labels
            .cells
            .get_mut(&built.keys["left"])
            .unwrap()
            .capture = Box::new(move |_| {
            counter.set(counter.get() + 1);
            if counter.get() == 1 {
                Ok("1".into())
            } else {
                Err(crate::input::InputError::UnsupportedEditor(
                    "encoder unavailable".into(),
                ))
            }
        });
        Ok(built)
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    assert!(matches!(
        owner.apply(&[edit("left", "2")], UpdateOrigin::User),
        HostOutcome::Rejected(HostRejection::Input(_))
    ));
    assert_eq!(
        owner.views().iter().find(|v| v.key == "left").unwrap().text,
        "1"
    );
    assert!(owner.inspect(|_, _| ()).is_err());
}

/// Invalid commits retain their authored diagnostics through history navigation.
#[test]
fn replay_validation_failure_preserves_history_and_provenance() {
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    let factory: ModelFactory = Rc::new(move || {
        calls.set(calls.get() + 1);
        let limit = if calls.get() == 1 { 100 } else { 5 };
        build_sheet(
            &format!("sheet s {{ cell x: i32 = 1 require {{ x < {limit}, limit; }}; }}"),
            "replay.adm2",
        )
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap();
    assert!(matches!(
        owner.apply(&[edit("x", "7")], UpdateOrigin::Recovery),
        HostOutcome::Accepted
    ));
    let before = owner.views()[0].clone();
    let _ = owner.apply(&[edit("x", "101")], UpdateOrigin::User);
    let issue = &owner.views()[0].issues[0];
    let rendered = crate::labels::format_source_labels(
        &issue.message,
        &issue.labels,
        None,
        &crate::Renderer::plain(),
    );
    assert!(rendered.contains("replay.adm2"), "{rendered}");
    assert!(rendered.contains(", limit;"), "{rendered}");
    assert!(owner.undo().unwrap());
    assert_eq!(before.text, owner.views()[0].text);
    assert!(owner.views()[0].flags.requirements_valid);
    assert!(owner.redo().unwrap());
    assert!(!owner.views()[0].flags.requirements_valid);
    assert_eq!(count.get(), 1);
}

/// Checkpoint navigation never calls a construction factory or graph callback.
#[test]
fn checkpoint_navigation_never_reinvokes_factory() {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let factory: ModelFactory = Rc::new(move || {
        count.set(count.get() + 1);
        let denominator = if count.get() == 1 { "x" } else { "2 - x" };
        build_sheet(
            &format!("sheet s {{ cell x: i32 = 1; out y: i32 := 10 / ({denominator}); }}"),
            "replay-fatal.adm2",
        )
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap();
    assert!(matches!(
        owner.apply(&[edit("x", "2")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert!(owner.undo().unwrap());
    assert!(owner.redo().unwrap());
    assert_eq!(calls.get(), 1);
    assert!(owner.inspect(|_, _| ()).is_ok());
}

/// Empty models and empty groups need no output or synthetic history entry.
#[test]
fn empty_model_and_transaction_are_valid() {
    let mut owner = SheetOwner::new(
        build_sheet("sheet s {}", "empty.adm2").unwrap(),
        SheetOptions { history: true },
    )
    .unwrap();
    assert!(owner.views().is_empty());
    assert!(matches!(
        owner.apply(&[], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert!(!owner.can_undo().unwrap());
    assert!(owner.inspect(|_, _| ()).is_ok());
}

/// Publications share unchanged cells while preserving old accepted snapshots.
#[test]
fn accepted_publication_reuses_unchanged_views() {
    let (mut owner, _) = owner();
    let valid = owner
        .views()
        .iter()
        .find(|view| view.key == "valid")
        .unwrap()
        .clone();
    let limited = owner
        .views()
        .iter()
        .find(|view| view.key == "limited")
        .unwrap()
        .clone();
    assert!(matches!(
        owner.apply(&[edit("limited", "8")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert!(Rc::ptr_eq(
        &valid,
        owner
            .views()
            .iter()
            .find(|view| view.key == "valid")
            .unwrap()
    ));
    assert_eq!(limited.text, "5");
    assert_eq!(
        owner
            .views()
            .iter()
            .find(|view| view.key == "limited")
            .unwrap()
            .text,
        "8"
    );
}

/// Accepted groups restore last-writer direction without replaying rejected writes.
#[test]
fn ordered_replay_preserves_write_strength_across_groups() {
    let (mut owner, _) = owner();
    for (key, value) in [("right", "7"), ("left", "9")] {
        assert!(matches!(
            owner.apply(&[edit(key, value)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
    }

    let _ = owner.apply(
        &[edit("right", "11"), edit("valid", "false")],
        UpdateOrigin::Playback,
    );
    assert!(owner.undo().unwrap());
    owner
        .inspect(|p, _| {
            assert!(p.is_source(p.cell_names["left"].0));
            assert!(!p.is_source(p.cell_names["right"].0));
            assert_eq!(*p.read::<i32>(p.cell_names["right"].0).unwrap(), 9);
        })
        .unwrap();
    assert!(owner.redo().unwrap());
}

/// Published diagnostics retain authored requirement spans without discarding the model.
#[test]
fn recovery_rendering_keeps_validation_source_labels() {
    let (mut owner, _) = owner();
    assert!(matches!(
        owner.apply(&[edit("valid", "false")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    let issue = &owner
        .views()
        .iter()
        .find(|view| view.key == "valid")
        .unwrap()
        .issues[0];
    let rendered = crate::labels::format_source_labels(
        &issue.message,
        &issue.labels,
        None,
        &crate::Renderer::plain(),
    );
    assert!(rendered.contains("valid, accepted;"), "{rendered}");
}

/// Replay write failure remains a mutation rejection, not a fatal propagation error.
#[test]
fn replay_write_failure_reports_typed_mutation() {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let factory: ModelFactory = Rc::new(move || {
        count.set(count.get() + 1);
        let mut built = model()?;
        if count.get() > 1 {
            built
                .labels
                .cells
                .get_mut(&built.keys["left"])
                .unwrap()
                .prepare = Box::new(|_| Ok(PreparedWrite::new(1_u8)));
        }
        Ok(built)
    });
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions::default()).unwrap();
    assert!(matches!(
        owner.apply(&[edit("left", "7")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    let recording = Recording {
        schema_key: "replay-write/v1".into(),
        values: vec![edit("left", "7")],
    };
    let Err(PlaybackError::Rejected(rejection)) = SheetOwner::playback(
        factory,
        "replay-write/v1".into(),
        &recording,
        SheetOptions::default(),
    ) else {
        panic!("expected typed replay rejection")
    };
    assert!(matches!(rejection, HostRejection::Mutation(failure)
            if matches!(failure.error, adam_rs::Error::TypeMismatch { .. })));
    assert!(owner.inspect(|_, _| ()).is_ok());
    assert_eq!(
        owner
            .views()
            .iter()
            .find(|view| view.key == "left")
            .unwrap()
            .text,
        "7"
    );
}

/// Builds a model whose mode 1 forces `a` from `input` and mode 2 activates a reversible `a`/`b`.
fn conditional_release_model() -> Result<BuiltSheet, BuildError> {
    let mut built = build_sheet(
        "sheet s { cell mode: i32 = 0; cell input: i32 = 30; cell a: i32 = 1; cell b: i32 = 2; }",
        "release.adm2",
    )?;
    let [mode, input, a, b] = ["mode", "input", "a", "b"].map(|key| built.keys[key]);
    let force = built
        .parsed
        .add_relationship(vec![Method::from_fn_1_1(input, a, |v: &i32| Ok(*v))])
        .unwrap();
    let reversible = built
        .parsed
        .add_relationship(vec![
            Method::from_fn_1_1(a, b, |v: &i32| Ok(*v)),
            Method::from_fn_1_1(b, a, |v: &i32| Ok(*v)),
        ])
        .unwrap();
    built
        .parsed
        .add_conditional(
            adam_rs::MatchExpr::cell(mode),
            vec![(vec![1_i32], vec![force]), (vec![2_i32], vec![reversible])],
            vec![],
        )
        .unwrap();
    let file_name = built.file_name;
    let mut initialized = crate::initialize_sheet(built.parsed)?;
    initialized.file_name = file_name;
    Ok(initialized)
}

/// Returns `a` and `b`'s effective values, `a`'s aspiration, and which of the two is a source.
fn release_state(owner: &SheetOwner) -> (i32, i32, i32, bool, bool) {
    owner
        .inspect(|p, _| {
            let a = p.cell_names["a"].0;
            let b = p.cell_names["b"].0;
            (
                *p.read::<i32>(a).unwrap(),
                *p.read::<i32>(b).unwrap(),
                *p.source::<i32>(a).unwrap(),
                p.is_source(a),
                p.is_source(b),
            )
        })
        .unwrap()
}

/// Applies edits in order and checks checkpoint navigation restores the release state.
///
/// - Complexity: Construction and transaction costs plus restore and publication per edit.
fn assert_release_recovers(edits: &[(&str, &str)], expected: (i32, i32, i32, bool, bool)) {
    let factory: ModelFactory = Rc::new(conditional_release_model);
    let mut owner = SheetOwner::new(factory().unwrap(), SheetOptions { history: true }).unwrap();
    for (key, value) in edits {
        assert!(matches!(
            owner.apply(&[edit(key, value)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
    }
    assert_eq!(release_state(&owner), expected);
    for _ in edits {
        assert!(owner.undo().unwrap());
    }
    for _ in edits {
        assert!(owner.redo().unwrap());
    }
    assert_eq!(release_state(&owner), expected);
    assert!(!owner.can_redo().unwrap());
}

/// Preserves conditional forcing and release across checkpoint navigation.
#[test]
fn checkpoints_preserve_conditional_release_priority() {
    // `a` is newer than `b`, so the released reversible relationship keeps `a`.
    assert_release_recovers(
        &[
            ("b", "22"),
            ("a", "11"),
            ("mode", "1"),
            ("input", "40"),
            ("mode", "2"),
        ],
        (11, 11, 11, true, false),
    );
    // A same-value write while forced is still a newer edit; `b`'s later write outranks it; ordinary derivation then publishes 22 into `a`.
    assert_release_recovers(
        &[
            ("b", "22"),
            ("a", "11"),
            ("mode", "1"),
            ("a", "11"),
            ("b", "22"),
            ("input", "40"),
            ("mode", "2"),
        ],
        (22, 22, 22, false, true),
    );
}
