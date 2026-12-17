//! Phase 01 theme/component spike library.
//!
//! Pure semantic-token resolution only: no GPUI types here, so the theme and
//! contrast logic runs headlessly under `cargo test`. The GPUI gallery binary
//! (`src/main.rs`) consumes these tokens.

pub mod theme;
