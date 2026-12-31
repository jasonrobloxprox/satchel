use satchel_core::proc::{self, End, Ev, Kind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn sys(f: &str) -> PathBuf { PathBuf::from(proc::system_dir()).join(f) }
fn go(exe: &str, args: &[&str], kind: Kind, limit: Option<Duration>) -> proc::Outcome {
    proc::run(&sys(exe), args, kind, &AtomicBool::new(false), limit, &mut |_| {}).map_err(|e| format!("error {e}")).unwrap()
}

#[test]
fn quoting() {
    let q = |s: &str| { let mut o = String::new(); proc::quote(s, &mut o); o };
    assert_eq!(q("plain"), "plain");
    assert_eq!(q(""), "\"\"");
    assert_eq!(q("a b"), "\"a b\"");
    assert_eq!(q(r"C:\dir x\"), r#""C:\dir x\\""#);
    assert_eq!(q(r#"a\"b"#), r#""a\\\"b""#);
}

#[test]
fn shell_symbols_stay_plain_text() {
    // whoami rejects unknown arguments; if anything interpreted '&' the echo would run.
    let o = go("whoami.exe", &["& echo INJECTED", "| calc"], Kind::Lookup, None);
    assert!(matches!(o.end, End::Exited(c) if c != 0));
    assert!(!o.text.lines().any(|l| l.trim() == "INJECTED"));
}

#[test]
fn exit_code_and_text() {
    let o = go("cmd.exe", &["/d", "/c", "echo hello& exit 7"], Kind::Change, None);
    assert_eq!(o.end, End::Exited(7));
    assert!(o.text.contains("hello"));
}

#[test]
fn missing_program_is_an_error() {
    assert!(proc::run(&sys("no-such-thing.exe"), &[], Kind::Lookup, &AtomicBool::new(false), None, &mut |_| {}).is_err());
}

#[test]
fn hang_is_stopped_at_the_limit() {
    let t = Instant::now();
    assert_eq!(go("ping.exe", &["-n", "30", "127.0.0.1"], Kind::Lookup, Some(Duration::from_secs(1))).end, End::TimedOut);
    assert!(t.elapsed() < Duration::from_secs(4));
}

#[test]
fn questions_get_no_answer_instead_of_waiting() {
    let t = Instant::now();
    go("cmd.exe", &["/d", "/c", "set /p x=Continue?"], Kind::Change, Some(Duration::from_secs(10)));
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn cancel_stops_the_whole_tree() {
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); c.store(true, Ordering::Relaxed) });
    // A child of a child, on an address nothing else uses, so it can be recognised afterwards.
    let o = proc::run(&sys("cmd.exe"), &["/d", "/c", "ping -n 40 127.77.13.9"], Kind::Change, &cancel, None, &mut |_| {}).ok().unwrap();
    assert_eq!(o.end, End::Cancelled);
    std::thread::sleep(Duration::from_millis(400));
    let ps = go(r"WindowsPowerShell\v1.0\powershell.exe", &["-NoProfile", "-Command",
        "(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\" | ? CommandLine -like '*127.77.13.9*' | Measure-Object).Count"], Kind::Lookup, None);
    assert_eq!(ps.text.trim(), "0");
}

#[test]
fn app_left_open_by_an_installer_does_not_block_or_die() {
    let t = Instant::now();
    let o = go("cmd.exe", &["/d", "/c", "start /b ping -n 8 127.77.13.10"], Kind::Change, None);
    assert!(matches!(o.end, End::Exited(_)));
    assert!(t.elapsed() < Duration::from_secs(5));
    let ps = go(r"WindowsPowerShell\v1.0\powershell.exe", &["-NoProfile", "-Command",
        "(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\" | ? CommandLine -like '*127.77.13.10*' | Measure-Object).Count"], Kind::Lookup, None);
    assert_eq!(ps.text.trim(), "1");
}

#[test]
fn reports_text_and_peak_memory() {
    let mut seen = String::new();
    let o = proc::run(&sys("cmd.exe"), &["/d", "/c", "echo one& echo two"], Kind::Lookup, &AtomicBool::new(false), None,
        &mut |e| if let Ev::Text(t) = e { seen.push_str(t) }).ok().unwrap();
    assert!(seen.contains("one") && seen.contains("two"));
    assert!(o.peak_bytes > 0);
}

#[test]
fn falls_back_to_the_system_code_page() {
    assert_eq!(proc::decode("naïve 微信\n".as_bytes()), "naïve 微信\n");
    let mixed = proc::decode(b"ok\ncaf\x82\n"); // 0x82 is é in the Western console code pages 437 and 850
    assert!(mixed.starts_with("ok\ncaf") && mixed.chars().count() == 8, "{mixed:?}");
}
