//! Turns package manager output into data. Nothing here depends on English words:
//! columns are found by position, and success is judged by exit codes elsewhere.
use crate::{Mgr, Pkg};

/// Terminal cells a character occupies. WinGet pads its tables by cell, not by character.
fn cells(c: char) -> usize {
    match c as u32 {
        0x300..=0x36F | 0x200B..=0x200F | 0xFE00..=0xFE0F | 0x20D0..=0x20FF => 0,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// What a terminal would leave visible on one line: handles `\r` redraws and colour codes.
pub fn clean_line(raw: &str) -> String {
    let raw = raw.trim_end_matches(['\r', '\n']);
    let seg = raw.rsplit('\r').find(|s| !s.trim().is_empty()).unwrap_or("");
    let mut out = String::with_capacity(seg.len());
    let mut it = seg.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                // Moving the cursor back to a column starts the line again, as `\r` does.
                for d in it.by_ref() { if ('@'..='~').contains(&d) { if matches!(d, 'G' | 'H') { out.clear() } break } }
            } else if it.peek() == Some(&']') {
                // A message to the terminal itself, such as its title, up to a bell or ESC \.
                while let Some(d) = it.next() { if d == '\u{7}' { break } if d == '\u{1b}' { it.next(); break } }
            }
        } else if c == '\u{8}' {
            out.pop();
        } else if c == '\t' || !c.is_control() && c != '\u{feff}' {
            out.push(c);
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Output as a person would want to read it: no spinners, progress bars or repeated blank lines.
pub fn readable(raw: &str) -> String {
    let mut out = String::new();
    let mut blank = true;
    for l in raw.split('\n') {
        let l = clean_line(l);
        let t = l.trim();
        if matches!(t, "-" | "\\" | "|" | "/") || t.contains(['█', '▒', '▏', '▌']) { continue }
        if t.is_empty() { if blank { continue } blank = true } else { blank = false }
        out.push_str(&l);
        out.push_str("\r\n");
    }
    out.truncate(out.trim_end().len());
    if !out.is_empty() { out.push_str("\r\n") }
    out
}

struct Line { chars: Vec<(usize, char)>, ascii: bool }

impl Line {
    fn new(s: &str) -> Line {
        let mut col = 0;
        let chars = s.chars().map(|c| { let at = col; col += cells(c); (at, c) }).collect();
        Line { chars, ascii: s.is_ascii() }
    }
    fn at(&self, col: isize) -> char {
        if col < 0 { return ' ' }
        // A wide character covers two columns, so look for the last one starting at or before col.
        let i = self.chars.partition_point(|&(c, _)| c as isize <= col);
        if i == 0 || (i == self.chars.len() && col > self.chars[i - 1].0 as isize + 1) { return ' ' }
        let (c, ch) = self.chars[i - 1];
        if c as isize + cells(ch).max(1) as isize > col { ch } else { ' ' }
    }
    fn starts(&self, col: isize) -> bool { self.at(col - 1) == ' ' && self.at(col) != ' ' }
    fn cut(&self, from: isize, to: isize) -> String {
        let s: String = self.chars.iter()
            .filter(|&&(c, _)| c as isize >= from && (c as isize) < to).map(|&(_, c)| c).collect();
        s.trim().to_string()
    }
}

fn row(l: &Line, cols: &[usize]) -> Option<Vec<String>> {
    // Rare characters may be a cell wider in WinGet's opinion than ours, so let such rows slide a little.
    let slides: &[isize] = if l.ascii { &[0] } else { &[0, 1, -1, 2, -2, 3, -3, 4, -4] };
    let end = |i: usize, d: isize| cols.get(i + 1).map_or(isize::MAX, |&c| c as isize + d);
    slides.iter().find_map(|&d| {
        let start = |i: usize| cols[i] as isize + if i == 0 { 0 } else { d };
        if !l.starts(start(1)) || !l.starts(start(2)) { return None }
        if (3..cols.len()).any(|i| l.at(start(i) - 1) != ' ') { return None }
        let cells: Vec<String> = (0..cols.len()).map(|i| l.cut(start(i), end(i, d))).collect();
        let id = &cells[1];
        // Only these two kinds of ID contain spaces; anything else is a sentence, not a row.
        let ok = !cells[0].is_empty() && (!id.contains(' ') || id.starts_with("ARP\\") || id.starts_with("MSIX\\"));
        ok.then_some(cells)
    })
}

fn table_rows(text: &str) -> Vec<(usize, Vec<String>)> {
    let lines: Vec<String> = text.split('\n').map(clean_line).collect();
    let is_rule = |s: &str| s.len() >= 10 && s.bytes().all(|b| b == b'-');
    let mut out = Vec::new();
    for r in 1..lines.len() {
        if !is_rule(&lines[r]) { continue }
        let head = Line::new(&lines[r - 1]);
        let stop = (r + 1..lines.len()).find(|&i| lines[i].is_empty() || is_rule(&lines[i])).unwrap_or(lines.len());
        let body: Vec<Line> = lines[r + 1..stop].iter().map(|s| Line::new(s)).collect();
        // Each header word may start a column. Translated headers can hold several words, so
        // keep only the starts that the rows underneath agree with.
        let cols: Vec<usize> = head.chars.iter().map(|&(c, _)| c)
            .filter(|&c| head.starts(c as isize))
            .filter(|&c| c == 0 || {
                let c = c as isize;
                let clear = body.iter().filter(|l| l.at(c - 1) == ' ').count();
                clear * 2 >= body.len() && body.iter().any(|l| l.starts(c))
            }).collect();
        if cols.len() < 3 { continue }
        out.extend(body.iter().filter_map(|l| row(l, &cols)).map(|c| (cols.len(), c)));
    }
    out
}

/// `winget list` (`listing` = true) or `winget search` output.
pub fn winget(text: &str, listing: bool) -> Vec<Pkg> {
    let rows = table_rows(text);
    // With four columns the last is either "Available" or "Source"; versions contain digits first.
    let versionish = |s: &str| s.trim_start_matches(['<', '>', '=', ' ', 'v']).starts_with(|c: char| c.is_ascii_digit());
    let fourth_is_version = rows.iter().filter(|(n, _)| *n == 4).map(|(_, c)| &c[3])
        .filter(|s| !s.is_empty()).all(|s| versionish(s));
    rows.into_iter().map(|(n, mut c)| {
        let (mut available, mut source) = (String::new(), String::new());
        if listing {
            if n >= 5 { source = c.swap_remove(4); available = c.swap_remove(3) }
            else if n == 4 {
                if fourth_is_version { available = c.swap_remove(3) } else { source = c.swap_remove(3) }
            }
        } else { source = "winget".into() }
        let version = c.swap_remove(2);
        let id = c.swap_remove(1);
        Pkg { mgr: Mgr::Winget, name: c.swap_remove(0), id, version, available, source }
    }).collect()
}

/// Chocolatey's `--limit-output` lines: `id|version` or `id|current|available|pinned`.
pub fn choco(text: &str) -> Vec<Pkg> {
    text.split('\n').filter_map(|l| {
        let l = clean_line(l);
        let mut f = l.split('|');
        let (id, version) = (f.next()?.trim(), f.next()?.trim());
        if !valid_id(Mgr::Choco, id) || !version.starts_with(|c: char| c.is_ascii_digit()) { return None }
        let next = f.next().unwrap_or("").trim();
        let pinned = f.next().is_some_and(|p| p.trim().eq_ignore_ascii_case("true"));
        Some(Pkg {
            mgr: Mgr::Choco, name: id.into(), id: id.into(), version: version.into(),
            available: if pinned || next == version { String::new() } else { next.into() },
            source: "chocolatey".into(),
        })
    }).collect()
}

/// Progress from the newest piece of output: the signal programs send a terminal for its taskbar button
/// (`ESC ] 9 ; 4 ; 1 ; 42`), `42%` or `1.5 MB / 3.0 MB`.
pub fn percent(text: &str) -> Option<u8> {
    const SIGNAL: &str = "\u{1b}]9;4;";
    if let Some(i) = text.rfind(SIGNAL) {
        // Any state but 1 means "busy", "stopped" or "nothing to show".
        let n = text[i + SIGNAL.len()..].strip_prefix("1;")?;
        let end = n.find(['\u{1b}', '\u{7}'])?;
        return n[..end].parse::<u8>().ok().map(|n| n.min(100));
    }
    let tail = text.rsplit(['\r', '\n']).find(|s| !s.trim().is_empty())?;
    if let Some(p) = tail.rfind('%') {
        let digits: String = tail[..p].trim_end().chars().rev()
            .take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
        if let Ok(n) = digits.parse::<u32>() { return Some(n.min(100) as u8) }
    }
    let (a, b) = tail.rsplit_once(" / ")?;
    let size = |num: &str, unit: &str| -> Option<f64> {
        let scale = match unit { "B" => 1.0, "KB" => 1e3, "MB" => 1e6, "GB" => 1e9, _ => return None };
        Some(num.replace(',', ".").parse::<f64>().ok()? * scale)
    };
    let mut bw = b.split_whitespace();
    let total = size(bw.next()?, bw.next()?)?;
    let mut aw = a.split_whitespace().rev();
    let unit = aw.next()?;
    let done = size(aw.next()?, unit)?;
    (total > 0.0).then(|| (done / total * 100.0).clamp(0.0, 100.0) as u8)
}

/// IDs come from other programs' output, so check them before they become an argument.
/// Nothing goes through a shell; this stops an ID from being read as an option.
pub fn valid_id(mgr: Mgr, id: &str) -> bool {
    if id.is_empty() || id.len() > 512 || id.starts_with(['-', '/']) { return false }
    match mgr {
        Mgr::Winget => !id.contains('…') && !id.chars().any(|c| c.is_control() || c == '"'),
        _ => id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b)),
    }
}

/// Search text typed by the user, made safe to pass as one argument.
pub fn clean_query(q: &str) -> String {
    let s: String = q.chars().filter(|c| !c.is_control() && *c != '"').take(100).collect();
    s.trim().trim_start_matches(['-', '/', ' ']).to_string()
}
