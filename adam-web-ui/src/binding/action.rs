//! Delivers live typed arguments through the shared styled button.
//!
//! Create a binding with [`super::SheetHandle::typed_cell`]. Rendering uses published
//! requirements; activation rechecks the core model before calling application code.
use super::{BindingError, TypedCellBinding};
use ::dioxus::prelude::*;
use std::any::Any;

/// Configures a typed action without comparing argument values.
///
/// # Examples
/// See [`Button`].
#[derive(Props, Clone)]
pub struct ButtonProps<T: Any + Clone + 'static> {
    /// Identifies the argument cell and its originating installation.
    pub bind: TypedCellBinding<T>,
    /// Receives the current cloned argument after model ownership is released.
    pub onaction: EventHandler<T>,
    /// Supplies the button's visible content.
    pub children: Element,
}

impl<T: Any + Clone + 'static> PartialEq for ButtonProps<T> {
    /// Compares binding and handler identity and rendered children.
    ///
    /// - Complexity: O(key bytes) plus children equality cost.
    fn eq(&self, other: &Self) -> bool {
        self.bind == other.bind
            && self.onaction == other.onaction
            && self.children == other.children
    }
}

/// Renders and reports an explicit binding failure instead of a disabled action.
///
/// - Complexity: Diagnostic formatting, rendering, and host callback cost.
#[component]
fn ActionError<T: Any + Clone + 'static>(
    bind: TypedCellBinding<T>,
    error: BindingError,
) -> Element {
    let message = error.to_string();
    use_effect(move || bind.report(error.clone()));
    rsx! { div { role: "alert", class: "adam-binding-error", "{message}" } }
}

/// Renders a styled action enabled by its argument's contributing requirements.
///
/// Queued clicks recheck validity and clone the latest argument before invoking
/// `onaction`. Binding failures render an alert and reach the host outcome callback.
/// Output, forced, and derived cells can supply valid arguments.
///
/// - Complexity: Published cell lookup per render; core validity and argument
///   cloning per activation, plus callback work.
///
/// # Examples
/// ```
/// use adam_web_ui::binding::{Button, SheetHandle};
/// use dioxus::prelude::*;
/// fn action(sheet: SheetHandle) -> Element {
///     let bind = sheet.typed_cell::<String>("message").unwrap();
///     rsx! { Button { bind, onaction: move |message| println!("{message}"), "Send" } }
/// }
/// ```
#[allow(non_snake_case)]
pub fn Button<T: Any + Clone + 'static>(props: ButtonProps<T>) -> Element {
    let valid = match props.bind.is_valid() {
        Ok(valid) => valid,
        Err(error) => {
            return rsx! { ActionError { bind: props.bind, error } };
        }
    };
    rsx! {
        crate::components::Button {
            disabled: !valid,
            onclick: move |_| match props.bind.clone_argument() {
                Ok(Some(argument)) => props.onaction.call(argument),
                Ok(None) => {}
                Err(error) => props.bind.report(error),
            },
            {props.children}
        }
    }
}
