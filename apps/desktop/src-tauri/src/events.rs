//! `EventSink` adapter: forwards core events to the webview under their names
//! (`capture-progress`, `capture-finished`, `stitch-progress`).

use mapstitch_core::{CoreEvent, EventSink};
use tauri::{AppHandle, Emitter};

#[expect(dead_code, reason = "wired into capture runs in phase 3")]
pub struct TauriEventSink(pub AppHandle);

impl EventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        if let Err(e) = self.0.emit(event.name(), &event) {
            eprintln!("failed to emit {}: {e}", event.name());
        }
    }
}
