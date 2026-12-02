//! Shared backend for the Atlas ecosystem (File Atlas + Slate).
//!
//! Everything here is UI-free application logic: the file taxonomy, the
//! parallel directory scanner, the SQLite index, the thumbnail worker pool
//! and cache tiers, the tidy-tree layout engine, the undo journal, and the
//! copy-only exporter. Both `apps/file-atlas` and `apps/slate` build on this
//! crate; app-specific state and chrome never live here.

pub mod adobe;
pub mod clipboard_image;
pub mod cloud;
pub mod crash_report;
pub mod dirmeta;
pub mod display;
pub mod export;
pub mod filter;
pub mod folder_heat;
/// Counts filesystem probes so frame-budget tests can assert the UI thread went quiet.
pub mod fs_probe;
pub mod fsops;
pub mod index;
pub mod journal;
pub mod metadata;
pub mod office;
pub mod owners;
pub mod pack_sheet;
pub mod pdf;
pub mod pdf_media;
pub mod preview;
pub mod rasterthumb;
pub mod scanner;
pub mod secrets;
pub mod session_log;
pub mod shell_drag;
pub mod skiplist;
pub mod svg;
pub mod table;
pub mod threedm;
pub mod thumbs;
pub mod timeline;
pub mod tree;
pub mod types;
pub mod video;
pub mod watcher;
pub mod workbook_assets;
