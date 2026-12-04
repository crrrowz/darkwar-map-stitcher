// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod events;
mod paths;

fn main() {
    tauri::Builder::default()
        .manage(commands::RecorderState::default())
        .invoke_handler(tauri::generate_handler![
            commands::list_windows,
            commands::find_game,
            commands::get_settings,
            commands::save_settings,
            commands::save_test_frame,
            commands::capture_preview,
            commands::save_calibration,
            commands::load_calibration,
            commands::fit_perspective,
            commands::load_perspective,
            commands::start_recording,
            commands::stop_recording,
            commands::start_capture,
            commands::stop_capture,
            commands::stitch,
            commands::open_output,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Map Stitcher");
}
