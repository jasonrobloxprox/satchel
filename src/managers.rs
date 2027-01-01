//! What each package manager needs: where it lives, what to ask it, what its answers mean.
use crate::json::{self, J};
use crate::proc::{self, End, Ev, Kind};
use crate::{elevate, parse, wide, Mgr, Pkg, Verb};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::Win32::System::Registry::*;

const LOOKUP_LIMIT: Option<Duration> = Some(Duration::from_secs(120));

#[derive(Clone, Default)]
pub struct Managers { pub winget: Option<PathBuf>, pub scoop: Option<PathBuf>, pub choco: Option<PathBuf> }

fn env_dir(k: &str) -> Option<PathBuf> { std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from) }

/// Machine-wide setting first, because the elevated helper must not trust the user's environment.
pub fn find_choco() -> Option<PathBuf> {
    let mut b = [0u16; 512];
    let mut size = size_of_val(&b) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment").as_ptr(),
            wide("ChocolateyInstall").as_ptr(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, null_mut(), b.as_mut_ptr() as _, &mut size)
    } == 0;
    let set = ok.then(|| PathBuf::from(String::from_utf16_lossy(&b[..(size as usize / 2).saturating_sub(1)])));
    let windows = PathBuf::from(proc::system_dir());
    let default = windows.ancestors().last()?.join(r"ProgramData\chocolatey");
    set.into_iter().chain(Some(default)).map(|d| d.join("choco.exe")).find(|p| p.is_file())
}

fn find_scoop() -> Option<PathBuf> {
    let home = env_dir("USERPROFILE")?;
    let configured = fs::read_to_string(home.join(r".config\scoop\config.json")).ok()
        .and_then(|t| json::parse(&t)).and_then(|j| j.str("root_path").map(PathBuf::from));
    [env_dir("SCOOP"), configured, Some(home.join("scoop"))].into_iter().flatten()
        .find(|r| r.join(r"apps\scoop\current\bin\scoop.ps1").is_file())
}

impl Managers {
    /// Only looks for files, so it costs nothing at startup.
    pub fn detect() -> Managers {
        let winget = env_dir("LOCALAPPDATA").map(|d| d.join(r"Microsoft\WindowsApps\winget.exe"))
            // The WinGet command is a special link that ordinary "does it exist" checks can't follow.
            .filter(|p| fs::symlink_metadata(p).is_ok());
        Managers { winget, scoop: find_scoop(), choco: find_choco() }
    }
    pub fn all(&self) -> Vec<Mgr> {
        [(Mgr::Winget, self.winget.is_some()), (Mgr::Scoop, self.scoop.is_some()), (Mgr::Choco, self.choco.is_some())]
            .into_iter().filter(|m| m.1).map(|m| m.0).collect()
    }

    pub fn installed(&self, m: Mgr, refresh: bool, cancel: &AtomicBool) -> Result<Vec<Pkg>, String> {
        match m {
            Mgr::Winget => {
                let (code, text) = ask(m, self.winget.as_deref(), &["list", "--accept-source-agreements", "--disable-interactivity"], cancel)?;
                table(code, parse::winget(&text, true))
            }
            Mgr::Choco => {
                let exe = self.choco.as_deref();
                let (_, v) = ask(m, exe, &["--version"], cancel)?;
                let old = v.trim().starts_with("0.") || v.trim().starts_with("1.");
                let args: &[&str] = if old { &["list", "--local-only", "--limit-output"] } else { &["list", "--limit-output"] };
                let (code, text) = ask(m, exe, args, cancel)?;
                let mut list = parse::choco(&text);
                if code != 0 && list.is_empty() { return Err(no_answer(m, code)) }
                // Being offline shouldn't hide what is installed, so a failure here only means no updates shown.
                if let Ok((_, text)) = ask(m, exe, &["outdated", "--limit-output", "--ignore-unfound"], cancel) {
                    for up in parse::choco(&text) {
                        if let Some(p) = list.iter_mut().find(|p| p.id.eq_ignore_ascii_case(&up.id)) { p.available = up.available }
                    }
                }
                Ok(list)
            }
            Mgr::Scoop => {
                let root = self.scoop.as_deref().ok_or("Scoop isn't installed.")?;
                if refresh { let _ = self.scoop_cmd(&["update"], Kind::Lookup, cancel, &mut |_| {}); }
                Ok(scoop_installed(root))
            }
        }
    }

    pub fn search(&self, m: Mgr, q: &str, cancel: &AtomicBool) -> Result<Vec<Pkg>, String> {
        let q = parse::clean_query(q);
        if q.is_empty() { return Ok(vec![]) }
        match m {
            Mgr::Winget => {
                let (code, text) = ask(m, self.winget.as_deref(),
                    &["search", "--query", &q, "--source", "winget", "--count", "200", "--accept-source-agreements", "--disable-interactivity"], cancel)?;
                table(code, parse::winget(&text, false))
            }
            Mgr::Choco => {
                let (code, text) = ask(m, self.choco.as_deref(), &["search", &q, "--limit-output", "--order-by-popularity", "--page", "0", "--page-size", "50"], cancel)?;
                let list = parse::choco(&text);
                if code != 0 && list.is_empty() { Err(no_answer(m, code)) } else { Ok(list) }
            }
            Mgr::Scoop => Ok(scoop_search(self.scoop.as_deref().ok_or("Scoop isn't installed.")?, &q)),
        }
    }

    pub fn details(&self, p: &Pkg, cancel: &AtomicBool) -> Result<String, String> {
        if !parse::valid_id(p.mgr, &p.id) { return Err("This app has a name Satchel can't look up safely.".into()) }
        let (code, text) = match p.mgr {
            Mgr::Winget if p.source.is_empty() => return Ok("This app wasn't installed from a store Satchel knows, so there's no description or updates for it. You can still uninstall it.".into()),
            Mgr::Winget => ask(p.mgr, self.winget.as_deref(), &["show", "--id", &p.id, "--exact", "--source", &p.source, "--accept-source-agreements", "--disable-interactivity"], cancel)?,
            Mgr::Choco => ask(p.mgr, self.choco.as_deref(), &["info", &p.id], cancel)?,
            Mgr::Scoop => {
                let root = self.scoop.as_deref().ok_or("Scoop isn't installed.")?;
                let j = scoop_manifest(root, &p.source, &p.id).ok_or("Scoop has no description for this app.")?;
                let lic = j.str("license").or_else(|| j.get("license").and_then(|l| l.str("identifier"))).unwrap_or("not stated");
                return Ok(format!("{}\r\n\r\nWebsite: {}\r\nLicense: {lic}", j.str("description").unwrap_or("No description."), j.str("homepage").unwrap_or("not stated")));
            }
        };
        if code != 0 { return Err(no_answer(p.mgr, code)) }
        // The first line only repeats the name or the tool's own version.
        let t = parse::readable(&text);
        Ok(t.split_once("\r\n").map_or(t.as_str(), |x| x.1).to_string())
    }

    /// Installs, updates or removes one app. `Ok` holds a short success note.
    pub fn change(&self, verb: Verb, p: &Pkg, helper: &Path, cancel: &AtomicBool, on: &mut dyn FnMut(Ev)) -> Result<String, Failure> {
        if !parse::valid_id(p.mgr, &p.id) { return Err(Failure::Error("Satchel stopped because this app's ID isn't safe to use.".into(), None)) }
        let fail = |e: u32| if e == 1223 { Failure::Error("Windows asked for permission and the answer was No. Choose Try again, then Yes.".into(), None) }
            else { Failure::Error(format!("{} couldn't start (Windows error {e}). Restart the laptop and try again.", p.mgr.label()), None) };
        let end = match p.mgr {
            Mgr::Winget => {
                let exe = self.winget.as_deref().ok_or_else(|| fail(2))?;
                run_steady(exe, &winget_args(verb, p), Kind::Change, cancel, None, on).map_err(fail)?.end
            }
            Mgr::Choco if elevate::is_admin() => {
                let exe = self.choco.as_deref().ok_or_else(|| fail(2))?;
                proc::run(exe, &choco_args(verb, &p.id), Kind::Change, cancel, None, on).map_err(fail)?.end
            }
            Mgr::Choco => elevate::run(helper, verb, &p.id, cancel, on).map_err(fail)?.0,
            Mgr::Scoop => {
                let root = self.scoop.as_deref().ok_or_else(|| fail(2))?;
                let full = if p.source.is_empty() { p.id.clone() } else { format!("{}/{}", p.source, p.id) };
                let args = match verb { Verb::Install => ["install", full.as_str()], Verb::Update => ["update", p.id.as_str()], Verb::Uninstall => ["uninstall", p.id.as_str()] };
                let end = self.scoop_cmd(&args, Kind::Change, cancel, on).map_err(fail)?;
                // Scoop reports success even when it fails, so look at the result on disk.
                if let End::Exited(_) = end {
                    let now = scoop_installed(root).into_iter().find(|a| a.id.eq_ignore_ascii_case(&p.id));
                    let done = match verb { Verb::Install => now.is_some(), Verb::Uninstall => now.is_none(), Verb::Update => now.is_some_and(|a| a.available.is_empty()) };
                    if !done { return Err(Failure::Error("Scoop finished, but the change didn't happen. The log below says why.".into(), None)) }
                    return Ok(String::new());
                }
                end
            }
        };
        match end {
            End::Exited(c) => match success(p.mgr, c) { Some(n) => Ok(n.into()), None => Err(Failure::Error(explain(p.mgr, c), Some(c))) },
            _ => Err(Failure::Cancelled),
        }
    }

    fn scoop_cmd(&self, args: &[&str], kind: Kind, cancel: &AtomicBool, on: &mut dyn FnMut(Ev)) -> Result<End, u32> {
        let script = self.scoop.as_ref().ok_or(2u32)?.join(r"apps\scoop\current\bin\scoop.ps1");
        let ps = PathBuf::from(proc::system_dir()).join(r"WindowsPowerShell\v1.0\powershell.exe");
        let script = script.to_string_lossy();
        // -File passes the rest as plain text; -Command would treat it as code.
        let mut a = vec!["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", &script];
        a.extend(args);
        let limit = if kind == Kind::Lookup { LOOKUP_LIMIT } else { None };
        Ok(proc::run(&ps, &a, kind, cancel, limit, on)?.end)
    }
}

/// What went wrong in words, with the package manager's exit code when it got that far.
pub enum Failure { Cancelled, Error(String, Option<u32>) }

pub fn winget_args(verb: Verb, p: &Pkg) -> Vec<&str> {
    let word = match verb { Verb::Install => "install", Verb::Update => "upgrade", Verb::Uninstall => "uninstall" };
    let mut a = vec![word, "--id", &p.id, "--exact", "--silent", "--accept-source-agreements", "--disable-interactivity"];
    if verb != Verb::Uninstall {
        a.push("--accept-package-agreements");
        if !p.source.is_empty() { a.extend(["--source", p.source.as_str()]) }
    }
    a
}

pub fn choco_args(verb: Verb, id: &str) -> Vec<&str> {
    let word = match verb { Verb::Install => "install", Verb::Update => "upgrade", Verb::Uninstall => "uninstall" };
    vec![word, id, "--yes", "--limit-output"]
}

/// When several WinGets start at the same instant, some quit at once with "internal error" and no
/// output. Having printed nothing they have done nothing, so trying again is safe.
fn run_steady(exe: &Path, args: &[&str], kind: Kind, cancel: &AtomicBool, limit: Option<Duration>, on: &mut dyn FnMut(Ev)) -> Result<proc::Outcome, u32> {
    let mut tries = 0;
    loop {
        let o = proc::run(exe, args, kind, cancel, limit, on)?;
        tries += 1;
        if o.end != End::Exited(0x8A15_0001) || !parse::readable(&o.text).trim().is_empty() || tries == 4 || cancelled(cancel) { return Ok(o) }
        std::thread::sleep(Duration::from_millis(300 * tries));
    }
}

fn ask(m: Mgr, exe: Option<&Path>, args: &[&str], cancel: &AtomicBool) -> Result<(u32, String), String> {
    let exe = exe.ok_or_else(|| format!("{} isn't installed.", m.label()))?;
    let o = run_steady(exe, args, Kind::Lookup, cancel, LOOKUP_LIMIT, &mut |_| {})
        .map_err(|e| format!("{} couldn't start (Windows error {e}).", m.label()))?;
    match o.end {
        End::Exited(c) => Ok((c, o.text)),
        End::TimedOut => Err(format!("{} took longer than 2 minutes, so Satchel stopped it. Check the internet connection and try again.", m.label())),
        End::Cancelled => Err("Stopped.".into()),
    }
}

const NOTHING_FOUND: u32 = 0x8A15_0014;
pub const MISMATCH: &str = "The downloaded file didn't match what its publisher listed, so it wasn't installed. Try again in a day or two.";

fn table(code: u32, rows: Vec<Pkg>) -> Result<Vec<Pkg>, String> {
    if !rows.is_empty() || code == NOTHING_FOUND { Ok(rows) }
    else if code == 0 { Err("WinGet answered in a way Satchel couldn't read. Updating \"App Installer\" in the Microsoft Store usually fixes this.".into()) }
    else { Err(no_answer(Mgr::Winget, code)) }
}

/// `Some(note)` when the exit code means the change worked.
pub fn success(m: Mgr, code: u32) -> Option<&'static str> {
    match (m, code) {
        (_, 0) => Some(""),
        (Mgr::Winget, 0x8A15_002B) => Some("Already up to date"),
        (Mgr::Winget, 0x8A15_010D) => Some("Already installed"),
        (Mgr::Winget, 0x8A15_0109) | (Mgr::Choco, 3010 | 1641) => Some("Restart the laptop to finish"),
        _ => None,
    }
}

pub fn online() -> bool {
    let Some(f) = crate::system_fn("wininet.dll", c"InternetGetConnectedState") else { return true };
    let mut flags = 0u32;
    unsafe { std::mem::transmute::<_, unsafe extern "system" fn(*mut u32, u32) -> i32>(f)(&mut flags, 0) != 0 }
}

/// Says what went wrong and what to do, from the exit code, so it works in any Windows language.
pub fn explain(m: Mgr, code: u32) -> String {
    let known = match (m, code) {
        (Mgr::Winget, 0x8A15_0008) => "The download failed. Check the internet connection and try again.",
        (Mgr::Winget, 0x8A15_0010) => "There's no version of this app for this laptop.",
        (Mgr::Winget, 0x8A15_0011) => MISMATCH,
        (Mgr::Winget, NOTHING_FOUND) => "WinGet couldn't find this app any more. Choose Check again to refresh the list.",
        (Mgr::Winget, 0x8A15_0016) => "More than one installed app matches. Uninstall it from Windows Settings, under Apps.",
        (Mgr::Winget, 0x8A15_0019) => "This app needs administrator permission. Close Satchel, right-click it, choose Run as administrator, and try again.",
        (Mgr::Winget, 0x8A15_0056) => "This app can't be installed as administrator. Open Satchel normally and try again.",
        (Mgr::Winget, 0x8A15_003A | 0x8A15_010F) => "A rule set by this computer's administrator blocks this app.",
        (Mgr::Winget, 0x8A15_0101 | 0x8A15_0103) => "The app is open. Close it and try again.",
        (Mgr::Winget, 0x8A15_0102) => "Another installer is running. Wait for it to finish and try again.",
        (Mgr::Winget, 0x8A15_0105) => "The disk is full. Free some space and try again.",
        (Mgr::Winget, 0x8A15_0106) => "There isn't enough free memory. Close other apps and try again.",
        (Mgr::Winget, 0x8A15_0107) => "The installer needs the internet. Check the connection and try again.",
        (Mgr::Winget, 0x8A15_010A) => "Restart the laptop, then try again.",
        (Mgr::Winget, 0x8A15_010C) | (Mgr::Choco, 1602 | 1223) => "The installer was closed, or permission was refused, before it finished.",
        (Mgr::Choco, elevate::HELPER_BAD_ARGS | elevate::HELPER_NO_START) => "Chocolatey couldn't be started with administrator permission.",
        _ => "",
    };
    if !online() { return "This laptop is offline. Connect to the internet and try again.".into() }
    if known.is_empty() { format!("{} stopped with error {}. The log has more detail.", m.label(), if code > 0xFFFF { format!("0x{code:08X}") } else { code.to_string() }) }
    else { known.into() }
}

/// For searches and lists, which have no log to point to.
fn no_answer(m: Mgr, code: u32) -> String {
    let e = explain(m, code);
    if e.contains("The log has") { format!("{} didn't answer properly (error {code:X}). Check the internet connection and try again.", m.label()) } else { e }
}

// Scoop keeps everything in small text files. Reading them directly avoids starting PowerShell.

fn read_json(p: &Path) -> Option<J> { json::parse(&fs::read_to_string(p).ok()?) }

fn scoop_manifest(root: &Path, bucket: &str, id: &str) -> Option<J> {
    if bucket.is_empty() || bucket.contains(['/', '\\', ':']) || bucket.contains("..") { return None }
    let b = root.join("buckets").join(bucket);
    [b.join("bucket"), b].iter().find_map(|d| read_json(&d.join(format!("{id}.json"))))
}

pub fn scoop_installed(root: &Path) -> Vec<Pkg> {
    let Ok(dir) = fs::read_dir(root.join("apps")) else { return vec![] };
    dir.flatten().filter_map(|e| {
        let id = e.file_name().into_string().ok().filter(|n| n != "scoop" && parse::valid_id(Mgr::Scoop, n))?;
        let cur = e.path().join("current");
        let version = read_json(&cur.join("manifest.json"))?.str("version")?.to_string();
        let info = read_json(&cur.join("install.json"));
        let source = info.as_ref().and_then(|i| i.str("bucket")).unwrap_or("").to_string();
        let held = info.as_ref().and_then(|i| i.get("hold")) == Some(&J::Bool(true));
        let latest = scoop_manifest(root, &source, &id).and_then(|j| j.str("version").map(String::from)).unwrap_or_default();
        let available = if held || latest == version { String::new() } else { latest };
        Some(Pkg { mgr: Mgr::Scoop, name: id.clone(), id, version, available, source })
    }).collect()
}

pub fn scoop_search(root: &Path, q: &str) -> Vec<Pkg> {
    let q = q.to_lowercase();
    let mut out = Vec::new();
    for b in fs::read_dir(root.join("buckets")).into_iter().flatten().flatten() {
        let Ok(bucket) = b.file_name().into_string() else { continue };
        let inner = b.path().join("bucket");
        let dir = if inner.is_dir() { inner } else { b.path() };
        for f in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(name) = f.file_name().into_string() else { continue };
            let Some(id) = name.strip_suffix(".json") else { continue };
            if !id.to_lowercase().contains(&q) || !parse::valid_id(Mgr::Scoop, id) { continue }
            if let Some(v) = read_json(&f.path()).and_then(|j| j.str("version").map(String::from)) {
                out.push(Pkg { mgr: Mgr::Scoop, name: id.into(), id: id.into(), version: v, available: String::new(), source: bucket.clone() });
            }
            if out.len() >= 200 { return out }
        }
    }
    out
}

pub fn cancelled(c: &AtomicBool) -> bool { c.load(Ordering::Relaxed) }
