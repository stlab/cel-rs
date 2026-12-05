//! Owns event-loop-confined models and publishes accepted cell views.
//!
//! Construct a [`SheetOwner`] from a built model and [`SheetOptions`], then submit
//! canonical [`CellEdit`] groups. Conversion rejection leaves the model usable;
//! mutating errors retire it. Hosts retain committed groups from [`SheetEvent`].
//! Enable action capture with [`SheetOwner::start_recording`], persist shared
//! [`Recording`] values with serde, and replay them on fresh compatible models.
//! [`HostOutcome::RecordingFailed`] accepts the model transaction but stops the
//! recorder; do not roll accepted state back in response to that outcome.

mod action;
mod dioxus;
mod history;
mod owner;
mod recording;
mod types;
mod widgets;

pub use action::{Button, ButtonProps};
pub use dioxus::{CellBinding, SheetEvent, SheetHandle, TypedCellBinding, use_sheet};
pub use owner::SheetOwner;
pub use recording::{CaptureError, PlaybackError, Recording};
pub use types::*;
pub use widgets::{CheckBox, EditNumber, EditSlider, EditText};

#[cfg(test)]
mod dioxus_tests;
#[cfg(test)]
mod tests;
