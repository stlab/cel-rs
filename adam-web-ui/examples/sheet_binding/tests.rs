//! Exercises the calculator's real owner and mounted application controls.
use super::*;
use adam_web_ui::binding::{CellEdit, SheetOwner, UpdateOrigin};

#[path = "mounted.rs"]
mod mounted;

/// Reactivates invalid terms using the most recently edited amount, not a stale direction.
#[test]
fn repaired_terms_preserve_amount_recency() {
    let mut owner = SheetOwner::new(
        demo_factory().unwrap()().unwrap(),
        SheetOptions { history: true },
    )
    .unwrap();
    for (key, value) in [
        ("payment", "400"),
        ("annual_rate", "-1"),
        ("principal", "30000"),
        ("annual_rate", "0"),
    ] {
        assert!(matches!(
            owner.apply(&[edit(key, value)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
    }
    assert_eq!(text(&owner, "principal"), "30000");
    assert_eq!(text(&owner, "payment"), "500");
    for (key, value) in [("months", "0"), ("payment", "300"), ("months", "60")] {
        assert!(matches!(
            owner.apply(&[edit(key, value)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
    }
    assert_eq!(text(&owner, "principal"), "18000");
    assert_eq!(text(&owner, "payment"), "300");
    assert!(
        owner
            .views()
            .iter()
            .find(|view| view.key == "summary")
            .unwrap()
            .flags
            .requirements_valid
    );
}

/// Maps an inline syntax diagnostic to its exact Rust file line after formatting.
#[test]
fn inline_diagnostic_matches_raw_literal_file_line() {
    let rust_source = include_str!("../sheet_binding.rs");
    let first_line = rust_source
        .lines()
        .position(|line| line.starts_with("const SOURCE:"))
        .unwrap() as u32
        + 1;
    assert_eq!(SOURCE_ORIGIN.1, first_line);
    let invalid = SOURCE.replacen("cell principal:", "cell principal?:", 1);
    let path: ModulePath = "calculator".parse().unwrap();
    let mut modules = ModuleSet::new();
    let error = modules
        .insert_source_at(path, SOURCE_ORIGIN.0, &invalid, SOURCE_ORIGIN.1)
        .unwrap_err();
    let rendered = adam_web_ui::format_module_diagnostic(&error, &Renderer::plain());
    let principal_line = rust_source
        .lines()
        .position(|line| line.trim_start().starts_with("cell principal:"))
        .unwrap() as u32
        + 1;
    assert!(
        rendered.contains(&format!("{}:{}:", SOURCE_ORIGIN.0, principal_line)),
        "{rendered}"
    );
}

/// Preserves the annuity's precision and its inverse before presentation rounding.
#[test]
fn loan_initial_estimate_and_inverse() {
    let factor = loan::payment_factor(6.0, 60);
    let payment = 20_000.0 * factor;
    assert!((payment - 386.6560305885584).abs() < 1e-10);
    assert!((payment / factor - 20_000.0).abs() < 1e-9);
    assert_eq!(format!("{payment:.2}"), "386.66");
    assert_eq!(format!("{:.2}", payment * 60.0), "23199.36");
    assert_eq!(loan::payment_factor(0.0, 60), 1.0 / 60.0);
    assert!((loan::payment_factor(1e-14, 60) - 1.0 / 60.0).abs() < 1e-15);
}

/// Creates one canonical user aspiration.
///
/// - Complexity: O(key and value bytes) time and space.
fn edit(key: &str, value: &str) -> CellEdit {
    CellEdit {
        key: key.into(),
        canonical: value.into(),
    }
}

/// Reads a published scalar by its stable key.
///
/// - Complexity: O(named cells).
fn text<'a>(owner: &'a SheetOwner, key: &str) -> &'a str {
    &owner
        .views()
        .iter()
        .find(|view| view.key == key)
        .unwrap()
        .text
}

/// Builds the calculator root with full-precision initial values.
#[test]
fn loan_factory_initial_values() {
    let owner = SheetOwner::new(
        demo_factory().unwrap()().unwrap(),
        SheetOptions { history: true },
    )
    .unwrap();
    assert_eq!(text(&owner, "principal"), "20000");
    assert!((text(&owner, "payment").parse::<f64>().unwrap() - 386.6560305885584).abs() < 1e-10);
}

/// Publishes live slider bounds alongside the custom finite codec and clamps rate edits.
#[test]
fn rate_range_survives_custom_codec_and_bounds_edits() {
    let mut owner = SheetOwner::new(
        demo_factory().unwrap()().unwrap(),
        SheetOptions { history: true },
    )
    .unwrap();
    let rate = owner
        .views()
        .iter()
        .find(|view| view.key == "annual_rate")
        .unwrap();
    assert_eq!(
        rate.range,
        Some(adam_web_ui::input::NumericRange {
            min: "0".into(),
            max: "25".into()
        })
    );
    for (input, expected) in [("-1", "0"), ("30", "25"), ("6.25", "6.25")] {
        assert!(matches!(
            owner.apply(&[edit("annual_rate", input)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, "annual_rate"), expected);
    }
}

/// Rejects non-finite editor text without changing the generic numeric codec.
#[test]
fn calculator_codec_and_clipboard_status() {
    for text in ["NaN", "inf", "-inf", "Infinity", "1e999", "no"] {
        assert!(decode_finite(text).is_err(), "{text}");
    }
    assert_eq!(decode_finite("-2.5"), Ok(-2.5));
    assert_eq!(
        decode_finite(&encode_finite(&386.6560305885584)),
        Ok(386.6560305885584)
    );
    assert_eq!(copy_status(Ok(())), "Summary copied.");
    assert_eq!(
        copy_status(Err("permission denied".into())),
        "Could not copy summary: permission denied"
    );
}
/// Keeps the most recently edited amount when rate or term changes, including after navigation.
#[test]
fn priorities_requirements_and_history() {
    let mut owner = SheetOwner::new(
        demo_factory().unwrap()().unwrap(),
        SheetOptions { history: true },
    )
    .unwrap();
    for (key, value, preserved) in [
        ("principal", "30000", ("principal", "30000")),
        ("annual_rate", "0", ("principal", "30000")),
        ("payment", "400", ("payment", "400")),
        ("months", "120", ("payment", "400")),
    ] {
        assert!(matches!(
            owner.apply(&[edit(key, value)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert_eq!(text(&owner, preserved.0), preserved.1);
    }
    assert_eq!(text(&owner, "principal"), "48000");
    assert!(owner.undo().unwrap());
    assert_eq!(text(&owner, "principal"), "24000");
    assert!(owner.undo().unwrap());
    assert_eq!(text(&owner, "payment"), "500");
    assert!(owner.redo().unwrap());
    assert!(owner.redo().unwrap());
    assert_eq!(text(&owner, "principal"), "48000");
    assert!(matches!(
        owner.apply(&[edit("annual_rate", "6")], UpdateOrigin::User),
        HostOutcome::Accepted
    ));
    assert_eq!(text(&owner, "payment"), "400");
    for (key, value) in [("months", "0"), ("principal", "-1"), ("payment", "1e308")] {
        assert!(matches!(
            owner.apply(&[edit(key, value)], UpdateOrigin::User),
            HostOutcome::Accepted
        ));
        assert!(
            !owner
                .views()
                .iter()
                .find(|view| view.key == key)
                .unwrap()
                .flags
                .disabled
        );
        assert!(
            !owner
                .views()
                .iter()
                .find(|view| view.key == "summary")
                .unwrap()
                .flags
                .requirements_valid
        );
        assert!(text(&owner, "summary").contains("Unavailable"));
        assert!(owner.undo().unwrap());
        assert!(
            owner
                .views()
                .iter()
                .find(|view| view.key == "summary")
                .unwrap()
                .flags
                .requirements_valid
        );
    }
}
