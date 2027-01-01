//! Runs one command with no shell and no window, and can stop everything it started.
//!
//! Most commands run inside a job object. WinGet must not: it is a packaged app, Windows keeps all
//! its processes in one job of its own, and putting that inside ours ties every WinGet on the
//! computer together. A second one then can't start, or dies when the first one's job closes.
use crate::{parse, wide};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, COORD, HPCON};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows_sys::Win32::System::Threading::*;

pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE { unsafe { CloseHandle(self.0); } }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum End { Exited(u32), Cancelled, TimedOut }

/// `peak_bytes` is 0 for WinGet, which runs outside a job.
pub struct Outcome { pub end: End, pub text: String, pub peak_bytes: usize }

/// Commands running right now, so closing the window can wait until they have been stopped.
pub static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Active;
impl Active { fn new() -> Active { ACTIVE.fetch_add(1, Ordering::SeqCst); Active } }
impl Drop for Active { fn drop(&mut self) { ACTIVE.fetch_sub(1, Ordering::SeqCst); } }

pub enum Ev<'a> { Text(&'a str), Percent(u8), Quiet(Duration) }

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Reads information: everything it started is stopped when it ends.
    Lookup,
    /// Changes something: an app the installer opened may stay open afterwards.
    Change,
}

const MAX_OUTPUT: usize = 8 << 20;

/// Quotes one argument the way Windows programs split their command line.
pub fn quote(arg: &str, out: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) { out.push_str(arg); return }
    out.push('"');
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => { out.extend(std::iter::repeat_n('\\', slashes * 2 + 1)); slashes = 0; out.push('"'); continue }
            _ => { out.extend(std::iter::repeat_n('\\', slashes)); slashes = 0 }
        }
        if c != '\\' { out.push(c) }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
}

/// UTF-8 when it is valid, otherwise the system's console code page.
pub fn decode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        match std::str::from_utf8(line) {
            Ok(s) => out.push_str(s),
            Err(_) => unsafe {
                let n = MultiByteToWideChar(CP_OEMCP, 0, line.as_ptr(), line.len() as i32, null_mut(), 0);
                let mut w = vec![0u16; n as usize];
                MultiByteToWideChar(CP_OEMCP, 0, line.as_ptr(), line.len() as i32, w.as_mut_ptr(), n);
                out.push_str(&String::from_utf16_lossy(&w));
            },
        }
    }
    out
}

/// Reads a pipe until `process` ends, reporting as it goes. Waiting on the process and not on the
/// pipe matters: an app started by an installer can hold the pipe open for hours.
pub fn pump(pipe: HANDLE, process: HANDLE, console: Option<&Terminal>, cancel: &AtomicBool, limit: Option<Duration>, on: &mut dyn FnMut(Ev)) -> (End, Vec<u8>) {
    let (mut all, mut pending) = (Vec::new(), Vec::new());
    let (started, mut last) = (Instant::now(), Instant::now());
    let mut buf = [0u8; 8192];
    loop {
        let ended = unsafe { WaitForSingleObject(process, 80) } == WAIT_OBJECT_0;
        let mut got = false;
        if let (true, Some(c)) = (ended, console) { let rest = c.close(pipe); got = !rest.is_empty(); all.extend_from_slice(&rest); pending.extend(rest) }
        // Bounded, so endless output can't keep us from noticing a cancel.
        for _ in 0..256 {
            let (mut avail, mut n) = (0u32, 0u32);
            unsafe {
                if PeekNamedPipe(pipe, null_mut(), 0, null_mut(), &mut avail, null_mut()) == 0 || avail == 0 { break }
                if ReadFile(pipe, buf.as_mut_ptr(), avail.min(buf.len() as u32), &mut n, null_mut()) == 0 || n == 0 { break }
            }
            got = true;
            let chunk = &buf[..n as usize];
            if all.len() < MAX_OUTPUT { all.extend_from_slice(chunk) }
            pending.extend_from_slice(chunk);
        }
        if got {
            last = Instant::now();
            let percent = parse::percent(&String::from_utf8_lossy(&pending));
            if let Some(cut) = pending.iter().rposition(|&b| b == b'\n') {
                let text = parse::readable(&decode(&pending[..=cut]));
                pending.drain(..=cut);
                if !text.trim().is_empty() { on(Ev::Text(&text)) }
            }
            if let Some(p) = percent { on(Ev::Percent(p)) } // after the line that says what it measures
            if pending.len() > 1 << 16 { pending.clear() }
        } else { on(Ev::Quiet(last.elapsed())) }
        if ended {
            if !pending.is_empty() {
                let text = parse::readable(&decode(&pending));
                if !text.trim().is_empty() { on(Ev::Text(&text)) }
            }
            let mut code = 0;
            unsafe { GetExitCodeProcess(process, &mut code) };
            return (End::Exited(code), all);
        }
        if cancel.load(Ordering::Relaxed) { return (End::Cancelled, all) }
        if limit.is_some_and(|l| started.elapsed() > l) { return (End::TimedOut, all) }
    }
}

/// A console without a window. WinGet reports progress only to a terminal, never to a plain pipe.
pub struct Terminal { id: HPCON, closed: std::cell::Cell<bool>, _input: Handle }
impl Terminal {
    fn open() -> Option<(Terminal, Handle)> {
        unsafe {
            let (mut ir, mut iw, mut or, mut ow) = (null_mut(), null_mut(), null_mut(), null_mut());
            if CreatePipe(&mut ir, &mut iw, null(), 0) == 0 { return None }
            let (ir, iw) = (Handle(ir), Handle(iw));
            if CreatePipe(&mut or, &mut ow, null(), 1 << 16) == 0 { return None }
            let (or, ow) = (Handle(or), Handle(ow));
            let mut id = 0;
            // Wide, so long lines aren't broken in the log.
            if CreatePseudoConsole(COORD { X: 500, Y: 50 }, ir.0, ow.0, 0, &mut id) < 0 { return None }
            Some((Terminal { id, closed: Default::default(), _input: iw }, or))
        }
    }
    /// Closes it and returns what was still on its way. Older Windows waits in the close call until
    /// that has been read, so closing happens on another thread; the limit is for one that never ends.
    fn close(&self, pipe: HANDLE) -> Vec<u8> {
        let mut rest = Vec::new();
        if self.closed.replace(true) { return rest }
        let id = self.id;
        std::thread::spawn(move || unsafe { ClosePseudoConsole(id) });
        let (t, mut buf) = (Instant::now(), [0u8; 8192]);
        while t.elapsed() < Duration::from_secs(3) {
            let (mut avail, mut n) = (0u32, 0u32);
            unsafe {
                if PeekNamedPipe(pipe, null_mut(), 0, null_mut(), &mut avail, null_mut()) == 0 { break }
                if avail == 0 { std::thread::sleep(Duration::from_millis(5)); continue }
                if ReadFile(pipe, buf.as_mut_ptr(), buf.len() as u32, &mut n, null_mut()) == 0 { break }
            }
            rest.extend_from_slice(&buf[..n as usize]);
        }
        rest
    }
}

impl Drop for Terminal {
    fn drop(&mut self) { if !self.closed.get() { let id = self.id; std::thread::spawn(move || unsafe { ClosePseudoConsole(id) }); } }
}

struct Attrs(Vec<usize>);
impl Attrs {
    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST { self.0.as_mut_ptr() as _ }
}
impl Drop for Attrs {
    fn drop(&mut self) { let p = self.ptr(); unsafe { DeleteProcThreadAttributeList(p) } }
}

fn job_limits(job: HANDLE, flags: u32) {
    unsafe {
        let mut l: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        l.BasicLimitInformation.LimitFlags = flags;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &l as *const _ as *const c_void, size_of_val(&l) as u32);
    }
}

fn born(process: HANDLE) -> u64 {
    unsafe {
        let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        GetProcessTimes(process, &mut c, &mut e, &mut k, &mut u);
        (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64
    }
}

/// Stops a process and its descendants. A child must be younger than its parent, because Windows
/// reuses process numbers and an unrelated program may carry an old parent's number.
fn stop_tree(root: HANDLE, pid: u32) {
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        let mut all = Vec::new();
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap.0, &mut e);
        while more != 0 { all.push((e.th32ProcessID, e.th32ParentProcessID)); more = Process32NextW(snap.0, &mut e) }
        let mut found = vec![(pid, born(root), None)];
        let mut i = 0;
        while i < found.len() {
            let (parent, age) = (found[i].0, found[i].1);
            for &(p, _) in all.iter().filter(|x| x.1 == parent && x.0 != 0) {
                if found.iter().any(|f| f.0 == p) { continue }
                let h = Handle(OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, p));
                if h.0.is_null() { continue }
                let b = born(h.0);
                if b >= age { found.push((p, b, Some(h))) }
            }
            i += 1;
        }
        TerminateProcess(root, 1);
        for f in &found { if let Some(h) = &f.2 { TerminateProcess(h.0, 1); } }
    }
}

/// Runs `exe` with `args`. `Err` carries the Windows error code when it could not start.
pub fn run(exe: &Path, args: &[&str], kind: Kind, cancel: &AtomicBool, limit: Option<Duration>, on: &mut dyn FnMut(Ev)) -> Result<Outcome, u32> {
    let _active = Active::new();
    let grouped = !exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("winget.exe"));
    let mut cmd = String::new();
    quote(&exe.to_string_lossy(), &mut cmd);
    for a in args { cmd.push(' '); quote(a, &mut cmd) }
    let mut cmd = wide(&cmd);
    let app = wide(&exe.to_string_lossy());
    let dir = wide(&system_dir());
    let terminal = if !grouped && kind == Kind::Change { Terminal::open() } else { None };
    unsafe {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
        let (mut r, mut w) = (null_mut(), null_mut());
        if CreatePipe(&mut r, &mut w, &sa, 1 << 16) == 0 { return Err(GetLastError()) }
        let (r, w) = (Handle(r), Handle(w));
        SetHandleInformation(r.0, HANDLE_FLAG_INHERIT, 0);
        // Empty input, so anything that asks a question gets "no answer" and can't wait forever.
        let nul = Handle(CreateFileW(wide("NUL").as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, &sa, OPEN_EXISTING, 0, null_mut()));
        let job = Handle(CreateJobObjectW(null(), null()));
        if job.0.is_null() { return Err(GetLastError()) }
        job_limits(job.0, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE);

        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
        let mut attrs = Attrs(vec![0; size.div_ceil(size_of::<usize>())]);
        if InitializeProcThreadAttributeList(attrs.ptr(), 2, 0, &mut size) == 0 { return Err(GetLastError()) }
        let inherit = [w.0, nul.0];
        let jobs = [job.0];
        if let Some((t, _)) = &terminal {
            if UpdateProcThreadAttribute(attrs.ptr(), 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, t.id as _, size_of::<HPCON>(), null_mut(), null()) == 0 { return Err(GetLastError()) }
        } else if UpdateProcThreadAttribute(attrs.ptr(), 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, inherit.as_ptr() as _, size_of_val(&inherit), null_mut(), null()) == 0
            || grouped && UpdateProcThreadAttribute(attrs.ptr(), 0, PROC_THREAD_ATTRIBUTE_JOB_LIST as usize, jobs.as_ptr() as _, size_of_val(&jobs), null_mut(), null()) == 0
        { return Err(GetLastError()) }

        let mut si: STARTUPINFOEXW = zeroed();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        // With a terminal these stay empty, which makes Windows connect the program to it.
        if terminal.is_none() {
            si.StartupInfo.hStdInput = nul.0;
            si.StartupInfo.hStdOutput = w.0;
            si.StartupInfo.hStdError = w.0;
        }
        si.lpAttributeList = attrs.ptr();
        let mut pi: PROCESS_INFORMATION = zeroed();
        let prio = if kind == Kind::Change { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS };
        let (inherits, window) = if terminal.is_some() { (0, 0) } else { (1, CREATE_NO_WINDOW) };
        if CreateProcessW(app.as_ptr(), cmd.as_mut_ptr(), null(), null(), inherits, window | EXTENDED_STARTUPINFO_PRESENT | prio,
            null(), dir.as_ptr(), &si.StartupInfo, &mut pi) == 0 { return Err(GetLastError()) }
        let process = Handle(pi.hProcess);
        CloseHandle(pi.hThread);
        drop(w);
        let (console, from) = match &terminal { Some((t, out)) => (Some(t), out.0), None => (None, r.0) };
        let (end, bytes) = pump(from, process.0, console, cancel, limit, on);

        if !grouped {
            if !matches!(end, End::Exited(_)) { stop_tree(process.0, pi.dwProcessId) }
            if let Some(c) = console { c.close(from); }
            return Ok(Outcome { end, text: decode(&bytes), peak_bytes: 0 });
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        QueryInformationJobObject(job.0, JobObjectExtendedLimitInformation, &mut info as *mut _ as *mut c_void, size_of_val(&info) as u32, null_mut());
        if kind == Kind::Change && matches!(end, End::Exited(_)) { job_limits(job.0, 0) }
        else { TerminateJobObject(job.0, 1); }
        Ok(Outcome { end, text: decode(&bytes), peak_bytes: info.PeakJobMemoryUsed })
    }
}

pub fn system_dir() -> String {
    let mut b = [0u16; 260];
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(b.as_mut_ptr(), 260) };
    String::from_utf16_lossy(&b[..n as usize])
}
