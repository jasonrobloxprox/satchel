//! Everything except the window: parsing, running commands, talking to package managers.
pub mod elevate;
pub mod engine;
pub mod json;
pub mod managers;
pub mod parse;
pub mod proc;
pub mod progress;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Mgr { Winget, Scoop, Choco }

impl Mgr {
    pub fn label(self) -> &'static str {
        match self { Mgr::Winget => "WinGet", Mgr::Scoop => "Scoop", Mgr::Choco => "Chocolatey" }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pkg {
    pub mgr: Mgr,
    pub name: String,
    pub id: String,
    pub version: String,
    /// Newer version on offer; empty when up to date.
    pub available: String,
    /// WinGet source or Scoop bucket; empty for apps not installed through a manager.
    pub source: String,
}

impl Pkg {
    pub fn key(&self) -> String { format!("{:?}|{}", self.mgr, self.id.to_lowercase()) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb { Install, Update, Uninstall }

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() }

#[link(name = "kernel32")] extern "C" {}
#[link(name = "user32")] extern "C" {}
#[link(name = "gdi32")] extern "C" {}
#[link(name = "advapi32")] extern "C" {}
#[link(name = "shell32")] extern "C" {}
#[link(name = "ole32")] extern "C" {}
#[link(name = "comctl32")] extern "C" {}

/// Finds a function in one of Windows' own DLLs, loading it only when first needed.
pub fn system_fn(dll: &str, name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::*;
    unsafe {
        let mut h = GetModuleHandleW(wide(dll).as_ptr());
        if h.is_null() { h = LoadLibraryExW(wide(dll).as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
        if h.is_null() { None } else { GetProcAddress(h, name.as_ptr() as *const u8) }
    }
}
