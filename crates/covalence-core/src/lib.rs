//! The Covalence IO engine: state tree, runtime journal, output gate, host supervision and flows.

use std::sync::Arc;

pub mod binding;
pub mod clock;
pub mod component;
pub mod compose;
pub mod core_conn;
pub mod custom_connection;
pub mod dataflow;
pub mod engine;
pub mod expr;
pub mod flow;
pub mod gate;
pub mod host;
pub mod io;
pub mod journal;
pub mod param;
pub mod project_transform;
pub mod schema;
pub mod select;
pub mod source;
pub mod state;
pub mod surface;
pub mod text_path;
pub mod transform;
pub mod variable;

pub use covalence_protocol::PROTOCOL_VERSION;
pub use engine::{ActionOutcome, ActionRequest, Core, CoreError};

/// The journal and state tree, shared by every subsystem.
#[derive(Clone)]
pub struct Shared {
    pub journal: Arc<journal::Journal>,
    pub state: Arc<state::LiveState>,
}

impl Shared {
    pub fn new(journal: journal::Journal) -> Self {
        Shared {
            journal: Arc::new(journal),
            state: Arc::new(state::LiveState::new()),
        }
    }
}
