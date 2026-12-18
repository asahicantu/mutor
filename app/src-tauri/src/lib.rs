mod commands;
mod job;
mod library;
mod player;
mod worker;

use std::sync::atomic::Ordering;
use std::time::Duration;

use commands::AppState;
use serde_json::json;
use tauri::{Emitter, Manager, RunEvent};

#[tauri::command]
fn ping() -> &'static str {
    "pong"
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .setup(|app| {
            let handle = app.handle().clone();
            let stop = app.state::<AppState>().stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let p = &handle.state::<AppState>().player;
                    let state = format!("{:?}", p.state()).to_lowercase();
                    let _ = handle.emit(
                        "position",
                        json!({"frame": p.position(), "state": state, "sampleRate": p.sample_rate(), "error": p.last_error()}),
                    );
                    std::thread::sleep(Duration::from_millis(33));
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ping,
            commands::open_song,
            commands::start_analysis,
            commands::transport
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            let state = app.state::<AppState>();
            state.stop.store(true, Ordering::Relaxed);
            state.flush();
            state.player.shutdown(); // worker trees die through the Job handle at process exit
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_returns_pong() {
        assert_eq!(ping(), "pong");
    }
}
