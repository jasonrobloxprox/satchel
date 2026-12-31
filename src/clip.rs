//! The Windows clipboard, text only.
use satchel_core::wide;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::{DataExchange::*, Memory::*};

const TEXT: u32 = 13; // CF_UNICODETEXT

pub fn copy(hwnd: *mut core::ffi::c_void, t: &str) {
    let w = wide(t);
    unsafe {
        if OpenClipboard(hwnd) == 0 { return }
        EmptyClipboard();
        let g = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        if !g.is_null() {
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() { GlobalFree(g); } else {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(g);
                if SetClipboardData(TEXT, g).is_null() { GlobalFree(g); }
            }
        }
        CloseClipboard();
    }
}

pub fn read(hwnd: *mut core::ffi::c_void) -> String {
    unsafe {
        if OpenClipboard(hwnd) == 0 { return String::new() }
        let mut out = String::new();
        let g = GetClipboardData(TEXT);
        let p = if g.is_null() { std::ptr::null() } else { GlobalLock(g) as *const u16 };
        if !p.is_null() {
            // Only ever pasted into a one-line box, so a long text is cut rather than copied whole.
            let max = (GlobalSize(g) / 2).min(1000);
            let s = std::slice::from_raw_parts(p, max);
            out = String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(max)]);
            GlobalUnlock(g);
        }
        CloseClipboard();
        out
    }
}
