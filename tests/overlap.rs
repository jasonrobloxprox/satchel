//! Real WinGet, read-only: `cargo test --test overlap -- --ignored --nocapture`
use satchel_core::{managers::Managers, proc::{self, End, Kind}};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::Duration;

/// Starts one WinGet, then a second inside its lifetime, ends the first in the given way,
/// and returns how the second one finished.
fn second_survives(cancel_first: bool) -> Vec<(End, End)> {
    let w = Managers::detect().winget.expect("needs WinGet");
    (0..6u64).map(|i| {
        let (w1, w2) = (w.clone(), w.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let a = std::thread::spawn(move || proc::run(&w1, &["list", "--disable-interactivity"], Kind::Lookup, &s, None, &mut |_| {}).map_or_else(|e| panic!("could not start: {e}"), |o| { if !matches!(o.end, End::Exited(0) | End::Cancelled) { println!("ODD {:?} {:?}", o.end, o.text) } o.end }));
        std::thread::sleep(Duration::from_millis(60 + 60 * i));
        let b = std::thread::spawn(move || proc::run(&w2, &["list", "--disable-interactivity"], Kind::Change, &AtomicBool::new(false), None, &mut |_| {}).map_or_else(|e| panic!("could not start: {e}"), |o| { if !matches!(o.end, End::Exited(0) | End::Cancelled) { println!("ODD {:?} {:?}", o.end, o.text) } o.end }));
        if cancel_first { std::thread::sleep(Duration::from_millis(150)); stop.store(true, Ordering::Relaxed) }
        (a.join().unwrap(), b.join().unwrap())
    }).collect()
}

#[test]
#[ignore]
fn finishing_a_lookup_leaves_an_install_alone() {
    let r = second_survives(false);
    println!("finish: {r:?}");
    assert!(r.iter().all(|x| x.1 == End::Exited(0)));
}

#[test]
#[ignore]
fn cancelling_a_lookup_leaves_an_install_alone() {
    let r = second_survives(true);
    println!("cancel: {r:?}");
    assert!(r.iter().all(|x| x.1 == End::Exited(0)));
}

#[test]
#[ignore]
fn lookups_recover_when_winget_is_crowded() {
    // Four at once is more than Satchel ever starts; it stands in for other programs using WinGet.
    let all: Vec<_> = (0..4).map(|_| std::thread::spawn(|| (0..4).map(|_|
        Managers::detect().installed(satchel_core::Mgr::Winget, false, &AtomicBool::new(false)).map(|l| l.len())).collect::<Vec<_>>())).collect();
    for t in all { for r in t.join().unwrap() { assert!(matches!(r, Ok(n) if n > 0), "{r:?}") } }
}
