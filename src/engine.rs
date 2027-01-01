//! Everything the window decides but doesn't draw: the job queue, lookups, the saved list and the
//! rules about what may be done when. The window reads `Engine::m` and calls the methods here.
use crate::managers::{Failure, Managers, MISMATCH};
use crate::proc::{self, Ev};
use crate::progress::{Progress, Step};
use crate::{parse, Mgr, Pkg, Verb};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub const UPDATES: usize = 0;
pub const INSTALLED: usize = 1;
pub const FIND: usize = 2;
pub const ACTIVITY: usize = 3;

const LOG_CAP: usize = 64 << 10;
/// Below this much free memory, looking things up waits until the current install is done.
const LOW_MEMORY: u64 = 400 << 20;
const QUIET_AFTER: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Waiting, Running, Done, Failed, Cancelled }

pub struct Op {
    pub id: u32, pub verb: Verb, pub pkg: Pkg, pub state: State, pub note: String, pub log: String,
    pub progress: Progress, pub started: Option<Instant>, pub quiet: bool, pub cancel: Arc<AtomicBool>,
}

enum Look { Refresh(bool), Search(String), Details(Pkg) }

enum Msg {
    Installed(Mgr, Result<Vec<Pkg>, String>), RefreshDone,
    Found(String, Result<Vec<Pkg>, String>), SearchDone(String),
    Details(String, Result<String, String>), LookDone,
    OpText(u32, String), OpPct(u32, u8), OpQuiet(u32, bool), OpDone(u32, Result<String, Failure>),
}

#[derive(Default)]
pub struct Model {
    pub tab: usize,
    pub installed: Vec<Pkg>, pub loaded: bool,
    /// Managers whose saved list hasn't been checked yet this session; acting on it could be wrong.
    pub stale: Vec<Mgr>,
    pub refreshing: bool, pub problems: Vec<String>,
    pub found: Vec<Pkg>, pub searched: String, pub searching: bool, pub search_problems: Vec<String>,
    pub texts: [String; 4],
    pub view: Vec<usize>, pub checked: HashSet<String>, pub selected: [Option<String>; 4],
    pub ops: Vec<Op>, next_op: u32, changed: bool,
    pub details: HashMap<String, String>, pub asking: Option<String>,
    pub sort: (usize, bool),
}

#[derive(Default)]
struct Lane { running: Option<(char, Arc<AtomicBool>)>, waiting: VecDeque<Look> }

/// A question to put to the person before `jobs` are queued. The safe answer is the default.
pub struct Confirm { pub title: String, pub body: String, pub yes: &'static str, pub no: &'static str, pub verb: Verb, pub jobs: Vec<Pkg> }

/// Which buttons apply to the chosen app right now.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Allowed { pub update: bool, pub install: bool, pub uninstall: bool, pub enabled: bool }

impl Model {
    pub fn active_op(&self, key: &str) -> Option<&Op> {
        self.ops.iter().find(|o| matches!(o.state, State::Waiting | State::Running) && o.pkg.key() == key)
    }
    pub fn row_pkg(&self, row: usize) -> Option<&Pkg> {
        let i = *self.view.get(row)?;
        match self.tab { FIND => self.found.get(i), ACTIVITY => self.ops.get(i).map(|o| &o.pkg), _ => self.installed.get(i) }
    }
    pub fn row_key(&self, row: usize) -> Option<String> {
        if self.tab == ACTIVITY { self.ops.get(*self.view.get(row)?).map(|o| o.id.to_string()) } else { self.row_pkg(row).map(Pkg::key) }
    }
    pub fn selected_row(&self) -> Option<usize> {
        let k = self.selected[self.tab].as_ref()?;
        (0..self.view.len()).find(|&r| self.row_key(r).as_ref() == Some(k))
    }
    pub fn chosen(&self) -> Option<Pkg> { self.row_pkg(self.selected_row()?).cloned() }
    pub fn chosen_op(&self) -> Option<&Op> { if self.tab == ACTIVITY { self.ops.get(*self.view.get(self.selected_row()?)?) } else { None } }
    pub fn have(&self, key: &str) -> Option<&Pkg> { self.installed.iter().find(|p| p.key() == key) }
    pub fn updates(&self) -> impl Iterator<Item = &Pkg> { self.installed.iter().filter(|p| !p.available.is_empty()) }
    pub fn waiting(&self) -> usize { self.ops.iter().filter(|o| o.state == State::Waiting).count() }
    pub fn running(&self) -> Option<&Op> { self.ops.iter().find(|o| o.state == State::Running) }

    pub fn cell(&self, row: usize, col: usize) -> String {
        let Some(p) = self.row_pkg(row) else { return String::new() };
        if self.tab == ACTIVITY {
            let o = &self.ops[self.view[row]];
            return match col { 0 => p.name.clone(), 1 => verb(o.verb).into(), 2 => if o.state == State::Running { format!("{} {}%", doing(o.verb), o.progress.overall()) } else { state_word(o) }, _ => p.mgr.label().into() };
        }
        let busy = || self.active_op(&p.key()).map(|o| if o.state == State::Waiting { "Waiting".to_string() } else { doing(o.verb).to_string() });
        match col {
            0 => p.name.clone(),
            1 => p.version.clone(),
            2 => busy().unwrap_or_else(|| if self.tab == FIND { if self.have(&p.key()).is_some() { "Installed".into() } else { String::new() } } else { p.available.clone() }),
            _ => if p.mgr == Mgr::Winget && p.source.is_empty() { "This laptop".into() } else if p.source == "msstore" { "Store".into() } else { p.mgr.label().into() },
        }
    }

    pub fn build_view(&mut self) {
        let base: Vec<usize> = match self.tab {
            FIND => (0..self.found.len()).collect(),
            ACTIVITY => (0..self.ops.len()).rev().collect(),
            t => {
                let q = self.texts[t].to_lowercase();
                self.installed.iter().enumerate()
                    .filter(|(_, p)| (t == INSTALLED || !p.available.is_empty()) && (q.is_empty() || p.name.to_lowercase().contains(&q) || p.id.to_lowercase().contains(&q)))
                    .map(|(i, _)| i).collect()
            }
        };
        self.view = base;
        let (col, down) = self.sort;
        // Search results keep the package manager's own order, best match first, until a heading is clicked.
        if self.tab != ACTIVITY && !(self.tab == FIND && self.sort == (0, false)) {
            let mut keyed: Vec<(String, usize)> = (0..self.view.len()).map(|r| (self.cell(r, col).to_lowercase(), self.view[r])).collect();
            keyed.sort();
            if down { keyed.reverse() }
            self.view = keyed.into_iter().map(|k| k.1).collect();
        }
    }

    pub fn status(&self, m: &Managers) -> String {
        if m.all().is_empty() { return "Satchel needs WinGet, a free tool from Microsoft, to find and install apps.".into() }
        let n = |c: usize, one: &str, many: &str| format!("{c} {}", if c == 1 { one } else { many });
        let trouble = self.problems.join("  ");
        match self.tab {
            UPDATES | INSTALLED if self.refreshing && self.installed.is_empty() => "Looking at what's installed. The first time can take a minute.".into(),
            UPDATES | INSTALLED => {
                let c = if self.tab == UPDATES { n(self.updates().count(), "update ready", "updates ready") } else { n(self.installed.len(), "app installed", "apps installed") };
                if !trouble.is_empty() { format!("{trouble}  Showing the last list, with {c}.") }
                else if self.refreshing { format!("{c}. Checking for changes.") } else { c }
            }
            FIND if self.searching => format!("Searching for {}", self.searched),
            FIND if !self.search_problems.is_empty() => self.search_problems.join("  "),
            FIND if self.searched.is_empty() => String::new(),
            FIND => format!("{}. Installing an app accepts its licence.", n(self.found.len(), "result", "results")),
            _ => { let f = self.ops.iter().filter(|o| o.state == State::Failed).count(); let t = n(self.ops.len(), "job", "jobs"); if f > 0 { format!("{t}, {f} failed") } else { t } }
        }
    }

    pub fn empty_text(&self, m: &Managers) -> &'static str {
        if m.all().is_empty() { return "Choose Get WinGet, install it from the Microsoft Store, then choose Check again." }
        match self.tab {
            UPDATES | INSTALLED if !self.loaded && self.problems.is_empty() => "Looking at what's installed",
            UPDATES | INSTALLED if !self.texts[self.tab].is_empty() => "Nothing matches what you typed.",
            UPDATES | INSTALLED if !self.loaded => "Satchel couldn't read the list. Choose Check again.",
            UPDATES => "Everything is up to date.",
            INSTALLED => "No apps found.",
            FIND if self.searching => "Searching",
            FIND if self.searched.is_empty() => "Type an app's name at the top, then press Enter.",
            FIND if !self.search_problems.is_empty() => "The search didn't finish.",
            FIND => "No apps found. Check the spelling, or try a shorter word.",
            _ => "Installs, updates and uninstalls show up here, with their logs.",
        }
    }
}

pub fn verb(v: Verb) -> &'static str { match v { Verb::Install => "Install", Verb::Update => "Update", Verb::Uninstall => "Uninstall" } }
pub fn doing(v: Verb) -> &'static str { match v { Verb::Install => "Installing", Verb::Update => "Updating", Verb::Uninstall => "Uninstalling" } }
pub fn did(v: Verb) -> &'static str { match v { Verb::Install => "Installed", Verb::Update => "Updated", Verb::Uninstall => "Uninstalled" } }
pub fn state_word(o: &Op) -> String {
    match o.state { State::Waiting => "Waiting", State::Running => doing(o.verb), State::Done => did(o.verb), State::Failed => "Failed", State::Cancelled => "Cancelled" }.into()
}

/// While something runs there is a second line, with the step it is on.
pub fn strip_text(m: &Model, mg: &Managers) -> String {
    if let Some(o) = m.running() {
        let more = match m.waiting() { 0 => String::new(), n => format!("  ({n} more waiting)") };
        if o.cancel.load(Ordering::Relaxed) { return format!("Stopping {}", o.pkg.name) }
        let t = o.started.map_or(0, |t| t.elapsed().as_secs());
        let head = if o.quiet { format!("{} has gone quiet. Its installer may have a window open behind this one.", o.pkg.name) } else { format!("{} {}", doing(o.verb), o.pkg.name) };
        return format!("{head}{more}\n{} ({}:{:02})", o.progress.words(), t / 60, t % 60);
    }
    if let Some(o) = m.ops.iter().rev().find(|o| o.state != State::Waiting) {
        let failed = m.ops.iter().filter(|o| o.state == State::Failed).count();
        if failed > 1 { return format!("{failed} jobs failed. Open Activity to see why.") }
        return match o.state {
            State::Failed => format!("Couldn't {} {}. {}", verb(o.verb).to_lowercase(), o.pkg.name, o.note),
            State::Cancelled => format!("{}: {}", o.pkg.name, o.note),
            _ if !o.note.is_empty() => format!("{} {} successfully. {}", did(o.verb), o.pkg.name, o.note),
            _ => format!("{} {} successfully", did(o.verb), o.pkg.name),
        };
    }
    let names: Vec<_> = mg.all().iter().map(|m| m.label()).collect();
    if names.is_empty() { "No package manager found".into() } else { format!("Ready. Using {}", names.join(" and ")) }
}

impl Model {
    pub fn allowed(&self) -> Allowed {
        let Some(p) = self.chosen().filter(|_| self.tab != ACTIVITY) else { return Allowed::default() };
        let have = self.have(&p.key());
        Allowed {
            update: have.is_some_and(|h| !h.available.is_empty()),
            install: self.tab == FIND && have.is_none(),
            uninstall: have.is_some(),
            enabled: self.active_op(&p.key()).is_none() && !self.stale.contains(&p.mgr),
        }
    }
    pub fn ticked(&self) -> usize { self.updates().filter(|p| self.checked.contains(&p.key())).count() }
    pub fn can_update_ticked(&self) -> bool { self.ticked() > 0 && self.stale.is_empty() }
    pub fn can_update_all(&self) -> bool { self.stale.is_empty() && self.updates().any(|p| self.active_op(&p.key()).is_none()) }
}

pub struct Engine {
    pub m: Model, pub managers: Managers, lane: Lane,
    tx: mpsc::Sender<Msg>, rx: mpsc::Receiver<Msg>, wake: Arc<dyn Fn() + Send + Sync>,
    /// Set when an installer has gone quiet and the person should be told; the window clears it.
    pub attention: bool,
}

/// How worker threads reach the engine: leave a message, then ask for a look.
#[derive(Clone)]
struct Post { tx: mpsc::Sender<Msg>, wake: Arc<dyn Fn() + Send + Sync> }
impl Post { fn send(&self, m: Msg) { if self.tx.send(m).is_ok() { (self.wake)() } } }

fn spawn(f: impl FnOnce() + Send + 'static) { let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(f); }

fn free_memory() -> u64 {
    unsafe { let mut m: MEMORYSTATUSEX = zeroed(); m.dwLength = size_of::<MEMORYSTATUSEX>() as u32; GlobalMemoryStatusEx(&mut m); m.ullAvailPhys }
}

impl Engine {
    /// `wake` is called from worker threads whenever there is something for `poll` to collect.
    pub fn start(managers: Managers, wake: Arc<dyn Fn() + Send + Sync>) -> Engine {
        let (tx, rx) = mpsc::channel();
        let mut e = Engine { m: Model::default(), managers, lane: Lane::default(), tx, rx, wake, attention: false };
        e.load_cache();
        e.m.build_view();
        if !e.managers.all().is_empty() { e.request(Look::Refresh(false)) }
        e
    }

    fn post(&self) -> Post { Post { tx: self.tx.clone(), wake: self.wake.clone() } }

    /// Collects what the workers have sent. Must run even while the window is minimised, or a queue would stall.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok(m) = self.rx.try_recv() { self.on_work(m); any = true }
        if any { self.m.build_view() }
        any
    }

    fn request(&mut self, l: Look) {
        let kind = |l: &Look| match l { Look::Refresh(_) => 'r', Look::Search(_) => 's', Look::Details(_) => 'd' };
        let k = kind(&l);
        let lane = &mut self.lane;
        lane.waiting.retain(|w| kind(w) != k);
        // What the person just asked for goes first; an interrupted refresh starts over afterwards.
        if let Some((running, c)) = &lane.running {
            if (k != 'r' || *running == 'r') && !(*running == 'r' && k == 'd') {
                c.store(true, Ordering::Relaxed);
                if *running == 'r' && k != 'r' { lane.waiting.retain(|w| kind(w) != 'r'); lane.waiting.push_back(Look::Refresh(false)) }
            }
        }
        if k == 'r' { lane.waiting.push_back(l) } else { lane.waiting.push_front(l) }
        self.next_look();
    }

    fn next_look(&mut self) {
        if self.lane.running.is_some() || self.m.running().is_some() && free_memory() < LOW_MEMORY { return }
        let Some(look) = self.lane.waiting.pop_front() else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        self.lane.running = Some((match look { Look::Refresh(_) => 'r', Look::Search(_) => 's', Look::Details(_) => 'd' }, cancel.clone()));
        if let Look::Refresh(_) = look { self.m.refreshing = true; self.m.problems.clear() }
        let (mg, post) = (self.managers.clone(), self.post());
        spawn(move || {
            let stopped = || cancel.load(Ordering::Relaxed);
            match look {
                Look::Refresh(deep) => {
                    for m in mg.all() { let r = mg.installed(m, deep, &cancel); if stopped() { break } post.send(Msg::Installed(m, r)) }
                    if !stopped() { post.send(Msg::RefreshDone) }
                }
                Look::Search(q) => {
                    for m in mg.all() { let r = mg.search(m, &q, &cancel); if stopped() { break } post.send(Msg::Found(q.clone(), r)) }
                    if !stopped() { post.send(Msg::SearchDone(q)) }
                }
                Look::Details(p) => { let r = mg.details(&p, &cancel); if !stopped() { post.send(Msg::Details(p.key(), r)) } }
            }
            post.send(Msg::LookDone);
        });
    }

    pub fn enqueue(&mut self, v: Verb, list: Vec<Pkg>) {
        let m = &mut self.m;
        for p in list {
            if m.active_op(&p.key()).is_some() { continue }
            m.checked.remove(&p.key());
            m.next_op += 1;
            let id = m.next_op;
            let progress = Progress::new(p.mgr, v);
            m.ops.push(Op { id, verb: v, pkg: p, state: State::Waiting, note: String::new(), log: String::new(), progress, started: None, quiet: false, cancel: Default::default() });
        }
        self.next_op();
        self.m.build_view();
    }

    /// Installs run strictly one at a time.
    fn next_op(&mut self) {
        if self.m.running().is_some() { return }
        let Some(o) = self.m.ops.iter_mut().find(|o| o.state == State::Waiting) else { return };
        o.state = State::Running;
        o.started = Some(Instant::now());
        o.log = format!("== {}\r\n", o.progress.words());
        let (id, v, p, cancel) = (o.id, o.verb, o.pkg.clone(), o.cancel.clone());
        let (mg, post) = (self.managers.clone(), self.post());
        spawn(move || {
            let me = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Satchel.exe"));
            let (mut last, mut quiet) = (255u8, false);
            let r = mg.change(v, &p, &me, &cancel, &mut |e| {
                let hush = matches!(e, Ev::Quiet(d) if d > QUIET_AFTER);
                if hush != quiet { quiet = hush; post.send(Msg::OpQuiet(id, hush)) }
                match e {
                    Ev::Text(t) => post.send(Msg::OpText(id, t.to_string())),
                    Ev::Percent(n) if n != last => { last = n; post.send(Msg::OpPct(id, n)) }
                    _ => {}
                }
            });
            post.send(Msg::OpDone(id, r));
        });
    }

    fn on_work(&mut self, msg: Msg) {
        let m = &mut self.m;
        match msg {
            Msg::Installed(mg, Ok(list)) => {
                m.stale.retain(|s| *s != mg);
                m.installed.retain(|p| p.mgr != mg);
                m.installed.extend(list);
                m.loaded = true;
                // WinGet also notices Chocolatey itself; list it once.
                if self.managers.choco.is_some() { m.installed.retain(|p| p.id != "Chocolatey.Chocolatey") }
            }
            Msg::Installed(mg, Err(e)) => { m.stale.retain(|s| *s != mg); if !m.problems.contains(&e) { m.problems.push(e) } }
            Msg::RefreshDone => {
                m.refreshing = false;
                let live: HashSet<_> = m.updates().map(Pkg::key).collect();
                m.checked.retain(|k| live.contains(k));
                self.save_cache();
            }
            Msg::Found(q, r) => if m.searched == q { match r { Ok(l) => m.found.extend(l), Err(e) => if !m.search_problems.contains(&e) { m.search_problems.push(e) } } },
            Msg::SearchDone(q) => if m.searched == q { m.searching = false },
            Msg::Details(k, r) => {
                if m.asking.as_ref() == Some(&k) { m.asking = None }
                if m.details.len() > 20 { m.details.clear() }
                m.details.insert(k, r.unwrap_or_else(|e| e));
            }
            Msg::LookDone => { self.lane.running = None; self.next_look() }
            Msg::OpText(id, t) => if let Some(o) = m.ops.iter_mut().find(|o| o.id == id) {
                if o.log.len() > LOG_CAP { let mut cut = LOG_CAP / 2; while !o.log.is_char_boundary(cut) { cut += 1 } o.log.replace_range(..cut, "(older lines left out)\r\n") }
                // Line by line, so each step is announced in the log where it begins.
                for l in t.lines() { step(o, |p| p.text(l)); o.log.push_str(l); o.log.push_str("\r\n") }
            },
            Msg::OpPct(id, n) => if let Some(o) = m.ops.iter_mut().find(|o| o.id == id) { step(o, |p| p.percent(n)) },
            Msg::OpQuiet(id, q) => { if let Some(o) = m.ops.iter_mut().find(|o| o.id == id) { o.quiet = q } self.attention |= q }
            Msg::OpDone(id, r) => {
                self.finish_op(id, r);
                self.next_op();
                let recheck = self.m.running().is_none() && std::mem::take(&mut self.m.changed);
                if recheck { self.request(Look::Refresh(false)) } else { self.next_look() }
            }
        }
    }

    fn finish_op(&mut self, id: u32, r: Result<String, Failure>) {
        let m = &mut self.m;
        let Some(i) = m.ops.iter().position(|o| o.id == id) else { return };
        let (v, p) = (m.ops[i].verb, m.ops[i].pkg.clone());
        let o = &mut m.ops[i];
        match r {
            Ok(note) => { o.state = State::Done; o.note = note; o.progress.finish() }
            Err(Failure::Cancelled) => { o.state = State::Cancelled; o.note = format!("Cancelled {}. If its installer is still open, close it too.", o.progress.at()) }
            Err(Failure::Error(e, code)) => {
                o.state = State::Failed;
                if let Some(c) = code { o.progress.failed(c) }
                // Scoop and Chocolatey have no exit code for this, but they do say it, always in English.
                let said = ["Hash check failed", "hashes do not match"].iter().any(|w| o.log.contains(w));
                let e = if o.progress.step == Step::Check && o.pkg.mgr != Mgr::Winget && said { MISMATCH.to_string() } else { e };
                o.note = format!("Stopped {}. {e}", o.progress.at());
            }
        }
        o.log.push_str(&match o.state { State::Done => format!("== 100%: {} successfully. {}", did(v), o.note).trim_end().to_string() + "\r\n", _ => format!("== {}\r\n", o.note) });
        if o.state == State::Failed { save_failure(o) }
        m.changed = true; // Even a failed installer can leave something behind, so look again.
        if m.ops[i].state == State::Done {
            let k = p.key();
            match v {
                Verb::Uninstall => m.installed.retain(|x| x.key() != k),
                Verb::Update => if let Some(x) = m.installed.iter_mut().find(|x| x.key() == k) { if !x.available.is_empty() { x.version = std::mem::take(&mut x.available) } },
                Verb::Install => if m.have(&k).is_none() { m.installed.push(Pkg { available: String::new(), ..p }) },
            }
        }
    }

    // ---- What the buttons do ----

    pub fn switch(&mut self, tab: usize) {
        if self.m.tab == tab { return }
        self.m.tab = tab;
        self.m.sort = (0, false);
        self.m.build_view();
    }

    pub fn sort_by(&mut self, col: usize) {
        self.m.sort = (col, self.m.sort.0 == col && !self.m.sort.1);
        self.m.build_view();
    }

    pub fn select(&mut self, row: Option<usize>) { let t = self.m.tab; self.m.selected[t] = row.and_then(|r| self.m.row_key(r)) }

    pub fn toggle(&mut self, row: usize) {
        let m = &mut self.m;
        if m.tab != UPDATES { return }
        let Some(k) = m.row_key(row) else { return };
        if m.active_op(&k).is_some() { return }
        if !m.checked.remove(&k) { m.checked.insert(k); }
    }

    pub fn search(&mut self) {
        let q = parse::clean_query(&self.m.texts[FIND]);
        if q.is_empty() || self.managers.all().is_empty() { return }
        let m = &mut self.m;
        m.found.clear(); m.search_problems.clear(); m.searched = q.clone(); m.searching = true; m.sort = (0, false); m.selected[FIND] = None;
        m.build_view();
        self.request(Look::Search(q));
    }

    pub fn about(&mut self) {
        if self.m.tab == ACTIVITY { return }
        let Some(p) = self.m.chosen() else { return };
        self.m.asking = Some(p.key());
        self.request(Look::Details(p));
    }

    pub fn check_again(&mut self) {
        self.managers = Managers::detect();
        if !self.managers.all().is_empty() { self.request(Look::Refresh(true)) }
    }

    /// Install or update the chosen app, whichever applies. Neither needs a question first.
    pub fn main_action(&mut self) {
        let a = self.m.allowed();
        if !a.enabled || !(a.update || a.install) { return }
        let Some(p) = self.m.chosen() else { return };
        let (v, p) = match self.m.have(&p.key()) { Some(h) => (Verb::Update, h.clone()), None => (Verb::Install, p) };
        self.enqueue(v, vec![p]);
    }

    pub fn ask_uninstall(&self) -> Option<Confirm> {
        let a = self.m.allowed();
        if !a.enabled || !a.uninstall { return None }
        let p = self.m.have(&self.m.chosen()?.key())?.clone();
        let id = p.id.to_lowercase();
        let shared = ["msix\\microsoft", "microsoft.appinstaller", "microsoft.vcredist", "microsoft.dotnet", "microsoft.ui.xaml", "microsoft.edge", "vcredist", "kb", "chocolatey"]
            .iter().any(|s| id.starts_with(s)) || id.contains("driver") || p.name.to_lowercase().contains("driver");
        let body = if shared { "Windows or other apps may need this to work. Only uninstall it if you're sure." } else { "Its settings and files may be removed too. You can install it again later if it's listed in Find apps." };
        Some(Confirm { title: format!("Uninstall {}?", p.name), body: body.into(), yes: "Uninstall", no: "Keep it", verb: Verb::Uninstall, jobs: vec![p] })
    }

    pub fn update_ticked(&mut self) {
        if !self.m.can_update_ticked() { return }
        let l: Vec<Pkg> = self.m.updates().filter(|p| self.m.checked.contains(&p.key())).cloned().collect();
        self.enqueue(Verb::Update, l);
    }

    pub fn ask_update_all(&self) -> Option<Confirm> {
        if !self.m.can_update_all() { return None }
        let list: Vec<Pkg> = self.m.updates().filter(|p| self.m.active_op(&p.key()).is_none()).cloned().collect();
        let mut names: Vec<&str> = list.iter().take(8).map(|p| p.name.as_str()).collect();
        let more = format!("and {} more", list.len().saturating_sub(8));
        if list.len() > 8 { names.push(&more) }
        let body = format!("{}\n\nThey update one at a time. Save your work first, because an app may close while it updates.", names.join("\n"));
        let title = if list.len() == 1 { "Update 1 app?".to_string() } else { format!("Update {} apps?", list.len()) };
        Some(Confirm { title, body, yes: "Update all", no: "Not now", verb: Verb::Update, jobs: list })
    }

    pub fn retry(&mut self) {
        let job = self.m.chosen_op().filter(|o| matches!(o.state, State::Failed | State::Cancelled)).map(|o| (o.verb, o.pkg.clone()));
        if let Some((v, p)) = job { self.enqueue(v, vec![p]) }
    }

    pub fn skip(&mut self) {
        let id = self.m.chosen_op().map(|o| o.id);
        if let Some(o) = self.m.ops.iter_mut().find(|o| Some(o.id) == id && o.state == State::Waiting) { take_off(o) }
    }

    pub fn cancel(&mut self, all: bool) {
        for o in &mut self.m.ops {
            if o.state == State::Running { o.cancel.store(true, Ordering::Relaxed) }
            else if o.state == State::Waiting && all { take_off(o) }
        }
    }

    pub fn clear_finished(&mut self) {
        self.m.ops.retain(|o| matches!(o.state, State::Waiting | State::Running));
        self.m.build_view();
    }

    pub fn log_text(&self) -> Option<String> {
        self.m.chosen_op().map(|o| format!("{} {} ({})\r\n{}\r\n\r\n{}", verb(o.verb), o.pkg.name, o.pkg.id, o.note, o.log))
    }

    /// Every worker sees its flag and stops what it started; wait for that before leaving.
    pub fn stop(&mut self) {
        for o in &self.m.ops { o.cancel.store(true, Ordering::Relaxed) }
        if let Some((_, c)) = &self.lane.running { c.store(true, Ordering::Relaxed) }
        let t = Instant::now();
        while proc::ACTIVE.load(Ordering::SeqCst) > 0 && t.elapsed() < Duration::from_secs(5) { std::thread::sleep(Duration::from_millis(20)) }
    }

    /// The last list is shown at once on the next start, while the real check runs.
    fn save_cache(&self) {
        let mut t = String::new();
        for p in &self.m.installed {
            t.push_str(&[p.mgr.label(), &p.name, &p.id, &p.version, &p.available, &p.source].map(|f| f.replace(['\t', '\n'], " ")).join("\t"));
            t.push('\n');
        }
        if let Some(f) = data_file("apps.txt") { let _ = std::fs::write(f, t); }
    }

    fn load_cache(&mut self) {
        let Some(t) = data_file("apps.txt").and_then(|f| std::fs::read_to_string(f).ok()) else { return };
        let here = self.managers.all();
        let list: Vec<Pkg> = t.lines().filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let [mgr, name, id, version, available, source] = f[..] else { return None };
            let mgr = here.iter().copied().find(|m| m.label() == mgr)?;
            Some(Pkg { mgr, name: name.into(), id: id.into(), version: version.into(), available: available.into(), source: source.into() })
        }).collect();
        self.m.loaded = !list.is_empty();
        self.m.stale = here;
        self.m.installed = list;
    }
}

/// Moves the progress on, and writes a line in the log when that starts another step.
fn step(o: &mut Op, f: impl FnOnce(&mut Progress)) {
    let before = o.progress.step;
    f(&mut o.progress);
    if o.progress.step != before { o.log.push_str(&format!("== {} ({}% overall)\r\n", o.progress.words(), o.progress.overall())) }
}

fn take_off(o: &mut Op) { o.state = State::Cancelled; o.note = "Taken off the list before it started.".into() }

pub fn data_file(name: &str) -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Satchel");
    std::fs::create_dir_all(&d).ok()?;
    Some(d.join(name))
}

fn save_failure(o: &Op) {
    use std::io::Write;
    let Some(f) = data_file("failures.log") else { return };
    let big = std::fs::metadata(&f).is_ok_and(|m| m.len() > 256 << 10);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(f) {
        let _ = write!(f, "== {} {} ({}, {})\r\n{}\r\n{}\r\n", verb(o.verb), o.pkg.name, o.pkg.id, o.pkg.mgr.label(), o.note, o.log);
    }
}
