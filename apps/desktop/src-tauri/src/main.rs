#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

fn main() {
    if let Err(error) = cccc_desktop_lib::run() {
        eprintln!("error while running 4C desktop shell: {error}");
        std::process::exit(1);
    }
}
