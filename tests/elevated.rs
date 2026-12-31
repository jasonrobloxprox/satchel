//! Needs the release build and Chocolatey: `SATCHEL_EXE=... cargo test --test elevated -- --ignored`
//! Asks for a package that doesn't exist, so nothing on the machine changes.
use satchel_core::{elevate, managers, proc::{End, Ev}, Verb};
use std::sync::atomic::AtomicBool;

#[test]
#[ignore]
fn helper_streams_output_and_exit_code() {
    let exe = std::path::PathBuf::from(std::env::var("SATCHEL_EXE").unwrap());
    assert!(managers::find_choco().is_some());
    let mut seen = String::new();
    let (end, _) = elevate::run(&exe, Verb::Install, "satchel-test-no-such-package", &AtomicBool::new(false),
        &mut |e| if let Ev::Text(t) = e { seen.push_str(t) }).map_err(|e| format!("error {e}")).unwrap();
    assert!(matches!(end, End::Exited(c) if c != 0 && c < 0xE000_0000), "{end:?}");
    assert!(seen.contains("satchel-test-no-such-package"), "{seen}");
}

#[test]
#[ignore]
fn helper_rejects_bad_input() {
    let exe = std::env::var("SATCHEL_EXE").unwrap();
    for args in [vec!["--helper"], vec!["--helper", "1-1", "install", "a b"], vec!["--helper", "1-1", "format", "x"], vec!["--helper", r"..\x", "install", "x"]] {
        let s = std::process::Command::new(&exe).args(&args).status().unwrap();
        assert_eq!(s.code().unwrap() as u32, elevate::HELPER_BAD_ARGS, "{args:?}");
    }
}
