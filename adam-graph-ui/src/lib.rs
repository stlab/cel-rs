//! The property-model constraint graph: D3-ready serialization ([`GraphData`] and friends) and
//! the Dioxus component that renders it, and a pure Adam-backed view model.
//!
//! The caller selects the renderer and loads [`D3_SCRIPT`], [`GRAPH_SCRIPT`],
//! and [`GRAPH_STYLES`] before mounting [`GraphView`]. Each mounted view owns
//! its cancellable channel; ordinary snapshots preserve the user's layout.
//!
//! ```
//! use adam_graph_ui::to_graph_data;
//! let graph = to_graph_data(&adam_rs::Sheet::new(), &adam_web_ui::Labels::new());
//! assert!(graph.nodes.is_empty());
//! ```

use dioxus::prelude::*;

/// The graph renderer script loaded after [`D3_SCRIPT`].
///
/// # Examples
/// Use `document::Script { src: adam_graph_ui::GRAPH_SCRIPT }` in a Dioxus root.
pub const GRAPH_SCRIPT: Asset = asset!("/assets/graph.js");

/// The graph stylesheet shared by desktop and browser consumers.
///
/// # Examples
/// Use `document::Stylesheet { href: adam_graph_ui::GRAPH_STYLES }` in a Dioxus root.
pub const GRAPH_STYLES: Asset = asset!("/assets/graph.css");

/// The pinned D3 runtime required by [`GRAPH_SCRIPT`].
///
/// # Examples
/// Use `document::Script { src: adam_graph_ui::D3_SCRIPT }` before the graph script.
pub const D3_SCRIPT: Asset = asset!("/assets/d3.v7.min.js");

mod bridge;
mod constraints;
mod data;
mod view;

pub use bridge::{BridgeState, ViewMessage, ViewReply, ViewRequest};
pub use constraints::{ViewAction, ViewConstraints, ViewInput, ViewOutput, ViewTransform};
pub use data::{GraphData, LinkData, LinkKind, NodeData, NodeKind, to_graph_data};
pub use view::{GraphDrive, GraphView, graph_drive_script};
mod failure;
pub use failure::GraphFailure;
