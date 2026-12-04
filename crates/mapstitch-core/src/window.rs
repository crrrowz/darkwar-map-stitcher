use serde::{Deserialize, Serialize};

use crate::geometry::Size;

/// A top-level window the user can pick as the game window.
/// Mirrored by `WindowInfo` in `apps/desktop/src/lib/ipc.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    /// Opaque handle as text (an HWND on Windows).
    pub id: String,
    pub title: String,
    pub process_name: String,
    /// Client area size in physical pixels.
    pub client_size: Size,
}
