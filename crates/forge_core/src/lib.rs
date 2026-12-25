//! Сердце Forge: всё, что редактируется, это документы JSON с одной общей дорогой правок.
//! Окна редактора, плагины и нейросети по MCP пользуются одними и теми же операциями, поэтому отмена работает для всех.
pub mod disk;
pub mod doc;
pub mod git;
pub mod lang;
pub mod packages;
pub mod project;
pub mod scene;
pub mod schema;
pub mod search;
pub mod workspace;

pub use doc::Doc;
pub use project::Project;
pub use schema::{Field, Type};
pub use search::{Hit, Query};
pub use workspace::{Op, Problem, Workspace};
