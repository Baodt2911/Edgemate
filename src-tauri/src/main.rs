// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(unix)]
    if std::env::args().nth(1).as_deref() == Some("--guard") {
        edgemate_lib::agent::guard::run()
    }
    edgemate_lib::run()
}
