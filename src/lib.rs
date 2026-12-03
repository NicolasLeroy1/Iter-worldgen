//! Replay iterative material and terrain processes on a recipe or a caller's substrate.
pub mod ecology;
pub mod environment;
#[cfg(feature = "gpu")]
mod gpu;
pub mod grid;
mod growth;
pub mod influence;
mod minerals;
mod plates;
pub mod process;
pub mod project;
pub mod protocol;
pub mod rain;
pub mod recipe;
pub mod rock;
pub mod settlement;
pub mod surge;
pub mod tree;
pub mod voxel;
mod water;

pub use project::World;
