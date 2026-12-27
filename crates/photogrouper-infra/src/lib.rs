//! File system access: scanning, metadata reading, app-data storage, and
//! organizing. Only `organize` moves photos and only `delete` removes them at
//! the user's request. Nothing here modifies or overwrites one.

pub mod delete;
pub mod duplicates;
pub mod fsops;
pub mod gazetteer;
pub mod journal;
pub mod library;
pub mod metadata;
pub mod organize;
pub mod plan;
pub mod recycle;
pub mod scan;
pub mod store;
pub mod sync;
pub mod thumbnails;
pub mod workspace;
