use std::path::PathBuf;
use std::process::exit;

use iced::{window, Settings, Size};
use log_entries::LogEntries;
use ui::main_window::MainWindow;

mod dirs;
mod disk_tool;
mod fus_delete;
mod fus_upgrade;
mod log_entries;
mod open_ocd_task;
mod operator_tool;
mod stackfile_config;
mod utils;

mod ui;

#[derive(Debug, Clone)]
struct ProcessResult {
    pub code: Option<i32>,
    pub log: LogEntries,
}

fn main() -> iced::Result {
    // Prefer CARGO_MANIFEST_DIR when running under `cargo run` so configs/
    // and wireless_stack/ resolve from the repo root without manual symlinks.
    // Falls back to the executable's parent dir for shipped builds.
    let exe_dir = match std::env::var_os("CARGO_MANIFEST_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => match std::env::current_exe() {
            Ok(mut path) => {
                path.pop();
                path
            }
            Err(e) => {
                eprintln!("Failed to determine executable directory ({e})");
                exit(100);
            }
        },
    };
    dirs::set_exe_dir(exe_dir);

    iced::application(MainWindow::default, MainWindow::update, MainWindow::view)
        .title(MainWindow::title)
        .settings(Settings::default())
        // After .settings(), which replaces the font list: iced_aw draws the
        // number_input arrows with glyphs from its own font.
        .font(iced_aw::ICED_AW_FONT_BYTES)
        .window(window::Settings {
            size: Size {
                width: 550.0,
                height: 700.0,
            },
            min_size: Some(Size {
                width: 480.0,
                height: 460.0,
            }),
            ..Default::default()
        })
        .subscription(MainWindow::application_subscription)
        .exit_on_close_request(false)
        .run()
}
