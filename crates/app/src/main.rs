// Release builds on Windows use the GUI subsystem: no console window opens beside the app, so closing
// one cannot take the app down with it. Debug builds keep the console for logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    std::process::exit(reframe_app::run());
}
