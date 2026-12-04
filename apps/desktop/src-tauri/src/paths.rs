use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

/// Returns the application configuration directory resolved by Tauri.
pub fn config_dir(app: &AppHandle) -> mapstitch_core::Result<PathBuf> {
    app.path()
        .app_config_dir()
        .map_err(|e| mapstitch_core::Error::Port(format!("resolve app config dir failed: {e}")))
}

/// Returns the root `output/` directory.
///
/// In dev builds this points to the repository/worktree `output/` folder (git-ignored);
/// in release builds it sits beside the executable.
pub fn output_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    {
        let raw = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("output");
        strip_verbatim_prefix(
            std::fs::canonicalize(raw.parent().unwrap_or(&raw))
                .map_or(raw, |repo_root| repo_root.join("output")),
        )
    }

    #[cfg(not(debug_assertions))]
    {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("output")))
            .unwrap_or_else(|| PathBuf::from("output"))
    }
}

#[cfg(debug_assertions)]
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    strip_verbatim_from_path(&path)
}

#[cfg(debug_assertions)]
fn strip_verbatim_from_path(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str()
        && let Some(rest) = s.strip_prefix(r"\\?\")
        && !rest.starts_with("UNC\\")
    {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}
