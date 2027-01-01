//! How far a job has really got, worked out from what the package manager prints. Nothing here runs on a timer.
//! WinGet is translated, so its lines are told apart by shape; Scoop and Chocolatey only speak English.
use crate::{parse, Mgr, Verb};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step { Find, Download, Check, Change }

#[derive(Clone, Debug)]
pub struct Progress {
    mgr: Mgr, verb: Verb, pub step: Step,
    /// How much of this step is done, when the package manager says so.
    pub part: Option<u8>,
    found: bool, best: u8, done: bool,
}

impl Progress {
    pub fn new(mgr: Mgr, verb: Verb) -> Progress { Progress { mgr, verb, step: Step::Find, part: None, found: false, best: 0, done: false } }

    fn steps(&self) -> &'static [Step] {
        if self.verb == Verb::Uninstall { &[Step::Find, Step::Change] } else { &[Step::Find, Step::Download, Step::Check, Step::Change] }
    }
    /// This step and how many there are, counted from 1.
    pub fn place(&self) -> (usize, usize) {
        let all = self.steps();
        (all.iter().position(|s| *s == self.step).map_or(all.len(), |i| i + 1), all.len())
    }
    pub fn name(&self) -> &'static str {
        match self.step {
            Step::Find => "Finding the app", Step::Download => "Downloading", Step::Check => "Checking the download",
            Step::Change => crate::engine::doing(self.verb),
        }
    }
    /// Finished steps plus the measured part of this one. Only `finish` makes it 100.
    pub fn overall(&self) -> u8 { if self.done { 100 } else { self.best } }
    pub fn finish(&mut self) { self.done = true; self.part = None }

    fn to(&mut self, s: Step) { if self.steps().contains(&s) { self.step = s } self.part = None; self.count() }
    /// Never goes back: an app that needs another one first downloads and installs more than once.
    fn count(&mut self) {
        let (at, of) = self.place();
        self.best = self.best.max((((at - 1) * 100 + self.part.unwrap_or(0) as usize) / of).min(99) as u8);
    }

    pub fn percent(&mut self, n: u8) {
        // A percentage before the app is even found belongs to WinGet refreshing its own list.
        if self.step == Step::Find { if !self.found { return } self.to(Step::Change) } // Store apps download and install in one go.
        if self.step == Step::Download && n >= 100 { return self.to(Step::Check) }
        if self.step == Step::Check { return }
        self.part = Some(n.min(100));
        self.count();
    }

    /// Whole lines, already cleaned for reading.
    pub fn text(&mut self, t: &str) {
        for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) { self.line(l) }
    }
    fn line(&mut self, l: &str) {
        if parse::percent(l).is_some() && self.mgr != Mgr::Winget { return }
        self.part = None;
        let first = !std::mem::replace(&mut self.found, true);
        // "Downloading https://…" in any language, but not "Licence: https://…".
        let fetching = l.find("http").filter(|&i| l[i..].starts_with("http://") || l[i..].starts_with("https://")).is_some_and(|i| !l[..i].contains([':', '：']));
        let begins = |words: &[&str]| words.iter().any(|w| l.starts_with(w));
        match (self.verb, self.mgr) {
            (Verb::Uninstall, _) => if first { self.to(Step::Change) },
            (_, Mgr::Winget) => if fetching { self.to(Step::Download) }
                // "Starting package install..." comes without a download when WinGet still has the file from last time.
                else if matches!(self.step, Step::Download | Step::Check) || l.ends_with("...") || l.ends_with('…') { self.to(Step::Change) },
            (_, Mgr::Scoop) => {
                if begins(&["Downloading http"]) { self.to(Step::Download) }
                else if begins(&["Checking hash of "]) { self.to(Step::Check) }
                else if begins(&["Extracting ", "Running ", "Linking ", "Creating ", "Uninstalling "]) { self.to(Step::Change) }
            }
            (_, Mgr::Choco) => {
                if fetching && begins(&["Downloading http", "from '"]) { self.to(Step::Download) }
                else if begins(&["Download of "]) { self.to(Step::Check) }
                else if begins(&["Installing ", "Extracting ", "Hashes match"]) && !l.ends_with(':') { self.to(Step::Change) }
            }
        }
    }

    /// Some exit codes say more exactly than the output which step went wrong.
    pub fn failed(&mut self, code: u32) {
        if self.mgr != Mgr::Winget || self.verb == Verb::Uninstall { return }
        self.step = match code {
            0x8A15_0011 => Step::Check,
            // Its own download error, and Windows' web, HTTP and delivery errors.
            0x8A15_0008 | 0x8007_2EE0..=0x8007_2FFF | 0x8019_0000..=0x8019_FFFF | 0x80D0_0000..=0x80D0_FFFF => Step::Download,
            0x8A15_0006 | 0x8A15_0101..=0x8A15_010F => Step::Change,
            _ => self.step,
        };
    }

    /// "Step 2 of 4: Downloading, 42%"
    pub fn words(&self) -> String {
        let (at, of) = self.place();
        format!("Step {at} of {of}: {}{}", self.name(), self.part.map_or(String::new(), |p| format!(", {p}%")))
    }
    /// "while downloading (step 2 of 4)"
    pub fn at(&self) -> String {
        let (at, of) = self.place();
        format!("while {} (step {at} of {of})", self.name().to_lowercase())
    }
}
