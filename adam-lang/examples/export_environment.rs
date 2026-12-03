//! Exports application metadata explicitly and verifies the saved model's contract.
//!
//! From the repository root, choose the output file and run:
//!
//! ```text
//! cargo run -p adam-lang --example export_environment -- --export ARTIFACT_PATH
//! ```
//!
//! Replace `ARTIFACT_PATH` with your application's saved JSON path. This example
//! overwrites that file; production hosts own their atomic replacement policy.
//! Pin application `example.application` and revision `1` when importing it.
//! Regenerate the artifact and update the application-owned revision whenever
//! registrations change. An offline reader cannot detect unexported changes.
//! Editors consume the saved bytes; they must never launch this command or setup.

#[path = "support/application_environment.rs"]
mod application_environment;

use adam_lang::{
    AdamAstParser, check_sheet_with_environment,
    checking::metadata::{EnvironmentIdentity, export_checking_metadata, import_checking_metadata},
};
use application_environment::application_environment;
use cel_parser::checking::MetadataAvailability;

/// Returns the destination only for `--export PATH` with a nonempty path.
///
/// # Errors
/// Rejects absent, extra, or unrecognized arguments and empty destinations.
///
/// - Complexity: Three iterator advances and ownership transfer of the path.
fn export_path(
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<std::path::PathBuf, &'static str> {
    let (Some(flag), Some(path), None) = (args.next(), args.next(), args.next()) else {
        return Err("usage: export_environment --export ARTIFACT_PATH");
    };
    if flag != "--export" || path.is_empty() {
        return Err("usage: export_environment --export ARTIFACT_PATH");
    }
    Ok(path.into())
}

#[cfg(test)]
/// Verifies the example's explicit host-only command boundary.
mod tests {
    use super::*;

    /// Accepts only an explicit destination-bearing export request.
    #[test]
    fn export_requires_an_explicit_host_request() {
        assert_eq!(
            export_path(["--export", "application.json"].into_iter().map(Into::into)).unwrap(),
            std::path::PathBuf::from("application.json")
        );
        for args in [
            vec![],
            vec!["--export"],
            vec!["application.json"],
            vec!["--other", "application.json"],
            vec!["--export", "application.json", "extra"],
            vec!["--export", ""],
        ] {
            assert!(export_path(args.into_iter().map(Into::into)).is_err());
        }
    }
}

/// Exports only on an explicit host request, then verifies pinned import and model checking.
///
/// # Errors
/// Rejects arguments other than `--export PATH`, unavailable contracts, invalid
/// model sources, or an unwritable destination.
///
/// - Complexity: Registration, export, import, static-checking and file-writing costs.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = export_path(std::env::args_os().skip(1))?;
    let host = application_environment();
    let before = host.callback_count();
    let identity = EnvironmentIdentity {
        application: "example.application".into(),
        revision: "1".into(),
    };
    let text = export_checking_metadata(&host.types, &host.lookup, &identity)?;
    let environment = import_checking_metadata(&text, &identity)?;
    let model = AdamAstParser::new().parse_str(include_str!("application_metadata.adm2"))?;
    let report = check_sheet_with_environment(&model, &environment, MetadataAvailability::Complete);
    if !report.diagnostics.is_empty() || !report.incomplete.is_empty() {
        return Err(format!(
            "model checking failed: {:?}; incomplete: {:?}",
            report.diagnostics, report.incomplete
        )
        .into());
    }
    // Keep the shared acceptance matrix exercised by the source example as well.
    for &(source, accepted) in application_environment::CONTRACT_CASES {
        let sheet = AdamAstParser::new().parse_str(source)?;
        let report =
            check_sheet_with_environment(&sheet, &environment, MetadataAvailability::Complete);
        if !report.incomplete.is_empty() || report.diagnostics.is_empty() != accepted {
            return Err(format!(
                "application contract mismatch: {source}: {:?}; incomplete: {:?}",
                report.diagnostics, report.incomplete
            )
            .into());
        }
    }
    assert_eq!(host.callback_count(), before);
    std::fs::write(&path, text)?;
    eprintln!(
        "Exported and checked example.application revision 1: {}",
        path.display()
    );
    Ok(())
}
