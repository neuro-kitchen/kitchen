//! The Pipeline workspace every neuro-kitchen app shares (lucem's and dsp-kitchen's, made one):
//! a canvas of typed nodes over kitchen's [`kitchen_contract::Pipeline`], an inspector of the
//! selection, a floating tool bar, and the frame's Sources, Operations and Pipeline menus.
//!
//! The app gives only its part ([`PipelineHost`]): its operations (a [`kitchen_contract::Catalog`]:
//! their ports and parameters draw the nodes and the inspector), the sources it can feed in, how a
//! run is made (it reports each node's state and preview back), the colours of its types, and
//! where recipes go. The file the canvas edits is the one a headless run reads.
//!
//! - [`graph`]: the pipeline as items and typed ports, and every edit (plain data, tested).
//! - [`doc`]: the host trait and the document views share ([`PipelineDoc`]: undo, run states).
//! - [`canvas`]: the canvas ([`GraphCanvas`]).
//! - [`inspector`]: the inspector ([`Inspector`]): parameters, presets, the host's own editors,
//!   the op's help.
//! - [`panes`]: the Layers and Recipes pane ([`SidePane`]).
//! - [`params`]: a card's parameter rows and how a dragged number steps (plain data, tested).
//! - [`workspace`]: the workspace an app hands the frame ([`PipelineWorkspace`]).

#![warn(missing_docs)]

pub mod canvas;
pub mod doc;
pub mod graph;
pub mod inspector;
mod outputs;
pub mod panes;
pub mod params;
pub mod workspace;

pub use canvas::{CanvasEvent, GraphCanvas, OpDrag};
pub use doc::{
    CardStyle, DocEvent, HostAction, NodePreview, NodeState, OpHelp, OpLink, OutputKind, PipelineDoc, PipelineHost,
    Preset, RecipeEntry, RecipeOrigin, SourceOption,
};
pub use graph::{Graph, ItemId, Port};
pub use inspector::Inspector;
pub use panes::{PaneTab, SidePane};
pub use workspace::{PipelineWorkspace, ToolbarDock};
