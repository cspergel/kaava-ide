//! Capture (CM-A6).

use std::path::Path;

use anyhow::Result;

use crate::state::Db;

/// Capture's state.
#[derive(Default)]
pub struct State {}

/// Expiry of the captures.
pub fn expire(_db: &mut Db, _data: &Path) -> Result<usize> {
    Ok(0)
}
