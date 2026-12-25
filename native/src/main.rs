// the desktop program; everything lives in the library so the android build can start the same app from android_main

// a release build on windows opens no console window behind the app
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--monochrome-check")) {
        if let Some(path) = args.next() {
            std::process::exit(mochy_native::run_monochrome_check(std::path::Path::new(&path)));
        }
        std::process::exit(1);
    }
    mochy_native::run();
}
