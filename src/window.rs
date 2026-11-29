//! Window-scoped state shared across workspaces: per-bundle placement memory,
//! cross-workspace most-recently-used ordering, and the held-chord window overlay.

pub mod memory;
pub mod mru;
pub mod overlay;
