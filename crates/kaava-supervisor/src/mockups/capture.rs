//! Capture (CM-A6).

use std::path::Path;

use anyhow::Result;

use crate::state::Db;

/// Capture's state.
#[derive(Default)]
pub struct State {}

impl super::Hub {
    /// A capture's bytes (placeholder until CM-A6).
    pub(crate) fn capture_read(&self, project: &str, path: &str, _id: &str) -> kaava_ipc::ServerMsg {
        kaava_ipc::ServerMsg::Image { project: project.to_owned(), path: path.to_owned(), mime: None, data: None, text: None, w: None, h: None, refused: Some(kaava_ipc::mockups::ImageRefusal::NotFound) }
    }
}

/// Expiry of the captures.
pub fn expire(_db: &mut Db, _data: &Path) -> Result<usize> {
    Ok(0)
}
