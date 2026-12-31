#![windows_subsystem = "windows"]
//! The window. All state lives on the UI thread; short-lived worker threads post messages back.
mod app;
mod clip;
mod raster;
mod theme;
#[cfg(test)]
mod tests;
mod window;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--helper") {
        std::process::exit(satchel_core::elevate::helper_main(&args[1..]) as i32);
    }
    window::run();
}
