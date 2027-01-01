//! Progress of whole jobs. Plain `cargo test` also builds the stand-in for WinGet that this needs.
//! A real job, which changes this PC: `JOB="winget|install|Some.App" cargo test --test progress -- --ignored --nocapture`
//! (`winget`, `choco` or `scoop`; `install`, `upgrade` or `uninstall`). `STOP_AT=20` cancels it at 20%.
use satchel_core::{engine::{strip_text, Engine, State}, managers::Managers, progress::{Progress, Step}, Mgr, Pkg, Verb};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn feed(m: Mgr, v: Verb, lines: &[&str]) -> Vec<(Step, u8)> {
    let mut p = Progress::new(m, v);
    lines.iter().map(|l| { match l.strip_suffix('%').and_then(|n| n.parse().ok()) { Some(n) => p.percent(n), None => p.text(l) } (p.step, p.overall()) }).collect()
}

#[test]
fn winget_steps() {
    use Step::*;
    let real = ["7%", "Found Kubernetes CLI [Kubernetes.kubectl] Version 1.38.0", "Microsoft is not responsible for third-party packages.", "License: https://example.com/licence",
        "Downloading https://dl.k8s.io/kubectl.exe", "50%", "100%", "Successfully verified installer hash", "Starting package install...", "Successfully installed"];
    assert_eq!(feed(Mgr::Winget, Verb::Install, &real),
        [(Find, 0), (Find, 0), (Find, 0), (Find, 0), (Download, 25), (Download, 37), (Check, 50), (Change, 75), (Change, 75), (Change, 75)]);
    // Another language, and a download too quick to be measured.
    assert_eq!(feed(Mgr::Winget, Verb::Update, &["已找到 应用", "正在下载 https://example.com/a.exe", "已成功验证安装程序哈希"]), [(Find, 0), (Download, 25), (Change, 75)]);
    // Store apps report one percentage for everything.
    assert_eq!(feed(Mgr::Winget, Verb::Install, &["Found App", "Starting package install...", "50%", "100%"]), [(Find, 0), (Change, 75), (Change, 87), (Change, 99)]);
    // The file was still there from a cancelled try, so nothing is downloaded.
    assert_eq!(feed(Mgr::Winget, Verb::Install, &["Found App", "This application is licensed to you by its owner.", "Successfully verified installer hash", "Starting package install..."]), [(Find, 0), (Find, 0), (Find, 0), (Change, 75)]);
    // A needed app comes first: the step goes back, the total never does.
    assert_eq!(feed(Mgr::Winget, Verb::Install, &["Found", "Downloading https://a.test/1", "Verified", "Downloading https://a.test/2", "50%"]), [(Find, 0), (Download, 25), (Change, 75), (Download, 75), (Download, 75)]);
    assert_eq!(feed(Mgr::Winget, Verb::Uninstall, &["Found App", "Done"]), [(Change, 50), (Change, 50)]);
}

#[test]
fn scoop_and_chocolatey_steps() {
    use Step::*;
    // Lines as written in Scoop's own source.
    assert_eq!(feed(Mgr::Scoop, Verb::Install, &["Installing 'jq' (1.7.1) [64bit] from 'main' bucket", "Downloading https://a.test/jq.exe (1.0 MB)...", "Checking hash of jq.exe ... ok.", r"Linking ~\scoop\apps\jq\current => x", "'jq' (1.7.1) was installed successfully!"]),
        [(Find, 0), (Download, 25), (Check, 50), (Change, 75), (Change, 75)]);
    assert_eq!(feed(Mgr::Scoop, Verb::Install, &["Downloading https://a.test/jq.exe (1.0 MB)...", "Checking hash of jq.exe ... ERROR Hash check failed!", "First bytes: 4D 5A", "Expected: 00"]).last(), Some(&(Check, 50)));
    assert_eq!(feed(Mgr::Choco, Verb::Install, &["Installing the following packages:", "directx", "Downloading package from source 'https://community.chocolatey.org/api/v2/'", "Downloading directx", "from 'https://a.test/d.exe'", "Progress: 50% - Saving 1 MB of 2 MB", "50%", "Download of d.exe (2 MB) completed.", "Hashes match.", "Installing directx..."]),
        [(Find, 0), (Find, 0), (Find, 0), (Find, 0), (Download, 25), (Download, 25), (Download, 37), (Check, 50), (Change, 75), (Change, 75)]);
}

#[test]
fn exit_codes_name_the_step() {
    for (code, step) in [(0x8A15_0011, Step::Check), (0x8007_2EE7, Step::Download), (0x8019_0194, Step::Download), (0x8A15_010C, Step::Change), (0x8A15_0014, Step::Find)] {
        let mut p = Progress::new(Mgr::Winget, Verb::Install);
        p.text("Found");
        p.failed(code);
        assert_eq!(p.step, step, "{code:X}");
    }
}

struct Seen { state: State, note: String, log: String, strip: String, marks: Vec<(u8, String)> }

/// Runs one job through the real engine and notes every change a person would see.
fn job(mg: Managers, m: Mgr, v: Verb, id: &str, stop: impl Fn(&Progress) -> bool) -> Seen {
    let mut e = Engine::start(Managers::default(), Arc::new(|| {}));
    e.managers = mg;
    e.enqueue(v, vec![Pkg { mgr: m, name: id.into(), id: id.into(), version: "1".into(), available: String::new(), source: if m == Mgr::Winget { "winget".into() } else { String::new() } }]);
    let (t, mut marks) = (Instant::now(), vec![]);
    while matches!(e.m.ops[0].state, State::Waiting | State::Running) {
        assert!(t.elapsed() < Duration::from_secs(300));
        let p = &e.m.ops[0].progress;
        let now = (p.overall(), p.words());
        if marks.last() != Some(&now) { println!("{:6.2}s {:3}%  {}", t.elapsed().as_secs_f32(), now.0, now.1); marks.push(now) }
        if stop(p) { e.cancel(false) }
        std::thread::sleep(Duration::from_millis(5));
        e.poll();
    }
    let o = &e.m.ops[0];
    let end = o.progress.overall();
    println!("{:6.2}s {end:3}%  {:?}: {}\n--- log\n{}---", t.elapsed().as_secs_f32(), o.state, strip_text(&e.m, &e.managers), o.log);
    assert!(marks.windows(2).all(|w| w[0].0 <= w[1].0), "went backwards: {marks:?}");
    assert!(marks.iter().all(|m| m.0 < 100), "100% before the end: {marks:?}");
    assert_eq!(end == 100, o.state == State::Done);
    let seen = Seen { state: o.state, note: o.note.clone(), log: o.log.clone(), strip: strip_text(&e.m, &e.managers), marks };
    e.stop();
    seen
}

/// The stand-in must be called winget.exe to be run the way WinGet is.
fn stand_in() -> Managers {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap();
    let dir = std::env::temp_dir().join(format!("satchel-progress-{}", std::process::id()));
    let exe = dir.join("winget.exe");
    if !exe.exists() {
        let me = std::env::current_exe().unwrap();
        let built = me.ancestors().map(|d| d.join("examples").join("fake_winget.exe")).find(|p| p.is_file()).expect("run plain `cargo test`, which builds examples/fake_winget.rs");
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("LOCALAPPDATA", &dir); // keeps failures.log out of the real folder
        std::fs::copy(built, &exe).unwrap();
    }
    Managers { winget: Some(exe), ..Default::default() }
}

#[test]
fn a_job_that_works() {
    let s = job(stand_in(), Mgr::Winget, Verb::Install, "Test.Ok", |_| false);
    assert_eq!(s.state, State::Done);
    assert_eq!(s.strip, "Installed Test.Ok successfully");
    assert!(s.marks.iter().any(|m| m.1.contains("Step 2 of 4: Downloading, 50%")), "{:?}", s.marks);
    assert!(s.log.contains("== Step 4 of 4: Installing") && s.log.ends_with("== 100%: Installed successfully.\r\n"), "{}", s.log);
    assert!(!s.log.contains(['\u{1b}', '█']), "{}", s.log);
}

#[test]
fn a_job_that_fails_says_where_and_why() {
    let s = job(stand_in(), Mgr::Winget, Verb::Install, "Test.Hash", |_| false);
    assert_eq!(s.state, State::Failed);
    assert!(s.note.starts_with("Stopped while checking the download (step 3 of 4). "), "{}", s.note);
    let s = job(stand_in(), Mgr::Winget, Verb::Install, "Test.Denied", |_| false);
    assert!(s.note.starts_with("Stopped while installing (step 4 of 4). "), "{}", s.note);
}

#[test]
fn a_cancelled_job_says_where() {
    let s = job(stand_in(), Mgr::Winget, Verb::Install, "Test.Hang", |p| p.step == Step::Change);
    assert_eq!(s.state, State::Cancelled);
    assert!(s.note.starts_with("Cancelled while installing (step 4 of 4)."), "{}", s.note);
}

#[test]
#[ignore]
fn real_job() {
    let job_ = std::env::var("JOB").unwrap();
    let [m, v, id] = job_.split('|').collect::<Vec<_>>()[..] else { panic!("JOB=manager|verb|id") };
    let mut mg = Managers::detect();
    if let Some(c) = std::env::var_os("CHOCO") { mg.choco = Some(PathBuf::from(c)) }
    let dir = std::env::temp_dir().join("satchel-real-job");
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("LOCALAPPDATA", &dir);
    let stop: u8 = std::env::var("STOP_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(255);
    let m = match m { "winget" => Mgr::Winget, "choco" => Mgr::Choco, _ => Mgr::Scoop };
    let v = match v { "install" => Verb::Install, "upgrade" => Verb::Update, _ => Verb::Uninstall };
    job(mg, m, v, id, |p| p.overall() >= stop);
}
