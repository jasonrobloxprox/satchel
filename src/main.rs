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
    // DLLs loaded from here on come only from System32. The ones loaded earlier are pinned in satchel.manifest.
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::*;
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--helper") {
        std::process::exit(satchel_core::elevate::helper_main(&args[1..]) as i32);
    }
    window::run();
}
