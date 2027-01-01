//! Chocolatey needs administrator rights. The window itself never runs as administrator: a second,
//! short-lived copy of this program asks through the normal Windows prompt, runs one checked
//! command, streams its output back over a pipe, and exits.
use crate::proc::{self, End, Ev, Handle, Kind};
use crate::{managers, parse, wide, Mgr, Verb};
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;

/// Exit codes of the helper itself, outside the range Chocolatey uses.
pub const HELPER_BAD_ARGS: u32 = 0xE000_0001;
pub const HELPER_NO_START: u32 = 0xE000_0002;

pub fn is_admin() -> bool { unsafe { IsUserAnAdmin() != 0 } }

fn verb_word(v: Verb) -> &'static str { match v { Verb::Install => "install", Verb::Update => "upgrade", Verb::Uninstall => "uninstall" } }

pub fn run(helper: &Path, verb: Verb, id: &str, cancel: &AtomicBool, on: &mut dyn FnMut(Ev)) -> Result<(End, String), u32> {
    if !parse::valid_id(Mgr::Choco, id) { return Err(ERROR_INVALID_PARAMETER) }
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut perf = 0i64;
        windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime(&mut perf as *mut _ as *mut _);
        let tag = format!("{:x}-{:x}", GetCurrentProcessId(), perf);
        let pipe = Handle(CreateNamedPipeW(wide(&format!(r"\\.\pipe\satchel-{tag}")).as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, 1 << 16, 1 << 12, 0, null()));
        if pipe.0 == INVALID_HANDLE_VALUE { return Err(GetLastError()) }
        let (file, params) = (wide(&helper.to_string_lossy()), wide(&format!("--helper {tag} {} {id}", verb_word(verb))));
        let runas = wide("runas");
        let mut s: SHELLEXECUTEINFOW = zeroed();
        s.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        s.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        s.lpVerb = runas.as_ptr();
        s.lpFile = file.as_ptr();
        s.lpParameters = params.as_ptr();
        if ShellExecuteExW(&mut s) == 0 { return Err(GetLastError()) }
        let process = Handle(s.hProcess);
        loop {
            if ConnectNamedPipe(pipe.0, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED { break }
            if cancel.load(Ordering::Relaxed) || WaitForSingleObject(process.0, 50) == WAIT_OBJECT_0 { break }
        }
        let (end, bytes) = proc::pump(pipe.0, process.0, None, cancel, None, on);
        drop(pipe); // On cancel this is what tells the helper to stop everything it started.
        if end == End::Cancelled { WaitForSingleObject(process.0, 5000); }
        Ok((end, proc::decode(&bytes)))
    }
}

/// Entry point of the elevated copy. Trusts nothing it is given: fixed verbs, checked ID,
/// and Chocolatey's location from machine-wide settings only.
pub fn helper_main(args: &[String]) -> u32 {
    let [tag, verb, id] = args else { return HELPER_BAD_ARGS };
    let verb = match verb.as_str() { "install" => Verb::Install, "upgrade" => Verb::Update, "uninstall" => Verb::Uninstall, _ => return HELPER_BAD_ARGS };
    if !parse::valid_id(Mgr::Choco, id) || !tag.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') { return HELPER_BAD_ARGS }
    let Some(choco) = managers::find_choco() else { return HELPER_NO_START };
    let pipe = unsafe {
        CreateFileW(wide(&format!(r"\\.\pipe\satchel-{tag}")).as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut())
    };
    if pipe == INVALID_HANDLE_VALUE { return HELPER_BAD_ARGS }
    let pipe = Handle(pipe);
    let stop = Arc::new(AtomicBool::new(false));
    let args = managers::choco_args(verb, id);
    let res = proc::run(&choco, &args, Kind::Change, &stop, None, &mut |ev| unsafe {
        let mut n = 0;
        let text = match ev { Ev::Text(t) => t.to_string(), Ev::Percent(p) => format!("{p}%\r"), Ev::Quiet(_) => String::new() };
        let alive = if text.is_empty() { PeekNamedPipe(pipe.0, null_mut(), 0, null_mut(), null_mut(), null_mut()) }
            else { WriteFile(pipe.0, text.as_ptr(), text.len() as u32, &mut n, null_mut()) };
        if alive == 0 { stop.store(true, Ordering::Relaxed) }
    });
    match res { Ok(o) => match o.end { End::Exited(c) => c, _ => ERROR_CANCELLED }, Err(_) => HELPER_NO_START }
}
