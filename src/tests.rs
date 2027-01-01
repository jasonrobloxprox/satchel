//! Draws the real screens without a window, and presses things by the names a screen reader hears.
use crate::{app::App, raster::Raster, theme, window::{Ask, Look}};
use egui::*;
use satchel_core::engine::{Engine, Op, State, ACTIVITY, FIND, INSTALLED, UPDATES};
use satchel_core::{managers::Managers, progress::Progress, Mgr, Pkg, Verb};
use std::sync::Arc;

struct Shown { app: App, ctx: Context, raster: Raster, size: Vec2, time: f64, names: Vec<(String, Rect)>, scale: f32 }

fn pkg(name: &str, id: &str, version: &str, available: &str, source: &str) -> Pkg {
    Pkg { mgr: Mgr::Winget, name: name.into(), id: id.into(), version: version.into(), available: available.into(), source: source.into() }
}

fn samples() -> Vec<Pkg> {
    let mut l = vec![
        pkg("7-Zip 24.09 (x64)", "7zip.7zip", "24.09", "25.01", "winget"),
        pkg("Epic Games Launcher", "EpicGames.EpicGamesLauncher", "1.3.139.0", "1.3.210.0", "winget"),
        pkg("Mozilla Firefox (x64 en-GB)", "Mozilla.Firefox", "145.0.1", "146.0", "winget"),
        pkg("Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.44.35211", "Microsoft.VCRedist.2015+.x64", "14.44.35211.0", "14.50.35719.0", "winget"),
        pkg("VLC media player", "VideoLAN.VLC", "3.0.20", "3.0.21", "winget"),
        pkg("微信 WeChat", "Tencent.WeChat", "3.9.12", "4.0.1", "winget"),
        pkg("Télécharger Été Ünïcode", "Exemple.Ete", "2.0", "", "winget"),
        pkg("Realtek Audio Driver", "ARP\\Machine\\X64\\{F132AF7F-7BCA-4EDE-8A7C-958108FE7DBC}", "6.0.9373.1", "", ""),
    ];
    for i in 0..40 { l.push(pkg(&format!("Sample app {i:02}"), &format!("Sample.App{i:02}"), "1.0.0", "", "winget")) }
    l
}

impl Shown {
    fn new(w: f32, h: f32, dark: bool) -> Shown {
        // An empty folder, so no real saved list or setting is touched.
        let empty = std::env::temp_dir().join("satchel-ui-tests");
        std::fs::create_dir_all(&empty).unwrap();
        std::env::set_var("LOCALAPPDATA", &empty);
        let _ = std::fs::remove_file(empty.join("Satchel").join("apps.txt"));
        let ctx = Context::default();
        theme::pal::set(dark);
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut app = App::new(Engine::start(Managers::default(), Arc::new(|| {})), if dark { Look::Dark } else { Look::Light });
        // Present for the screens, but nothing that could run.
        app.eng.managers.winget = Some("Z:\\missing\\winget.exe".into());
        app.eng.m.installed = samples();
        app.eng.m.loaded = true;
        app.eng.m.build_view();
        let mut s = Shown { app, ctx, raster: Raster::default(), size: vec2(w, h), time: 0.0, names: vec![], scale: 1.0 };
        s.settle();
        s
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), events, focused: true, ..Default::default() };
        raw.viewports.get_mut(&ViewportId::ROOT).unwrap().native_pixels_per_point = Some(self.scale);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.ui(ui));
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.raster.resize((self.size.x * self.scale) as usize, (self.size.y * self.scale) as usize);
        let c = theme::pal::deep();
        self.raster.paint(&prims, &out.textures_delta, out.pixels_per_point, 0xFF00_0000 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32);
        out.textures_delta.clear(); // taken by the rasteriser
        if let Some(t) = out.platform_output.accesskit_update {
            self.names = t.nodes.iter().filter_map(|(_, n)| {
                let b = n.bounds()?;
                Some((n.label().or(n.value())?.to_string(), Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))))
            }).collect();
        }
    }
    fn settle(&mut self) { for _ in 0..4 { self.frame(vec![]) } }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] { self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]) }
        self.settle();
    }
    fn press(&mut self, key: Key) { self.key(key, Modifiers::NONE) }
    fn typed(&mut self, t: &str) { self.frame(vec![Event::Text(t.into())]); self.settle() }
    fn at(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
        for pressed in [true, false] { self.frame(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]) }
        self.settle();
    }
    fn has(&self, name: &str) -> bool { self.names.iter().any(|n| n.0 == name) }
    fn click(&mut self, name: &str) {
        let r = self.names.iter().find(|n| n.0 == name).unwrap_or_else(|| panic!("no \"{name}\" in {:?}", self.names)).1;
        self.at(r.center() / self.scale);
    }
    fn chosen(&self) -> String { self.app.eng.m.chosen().map(|p| p.name).unwrap_or_default() }
    fn op(&mut self, verb: Verb, p: Pkg, state: State, note: &str, log: &str) {
        let id = 1000 + self.app.eng.m.ops.len() as u32;
        let mut progress = Progress::new(p.mgr, verb);
        if state != State::Waiting { progress.text("Found it\nDownloading https://example.com/setup.exe"); progress.percent(42) }
        if state == State::Done { progress.finish() }
        self.app.eng.m.ops.push(Op { id, verb, pkg: p, state, note: note.into(), log: log.into(), progress,
            started: Some(std::time::Instant::now()), quiet: false, cancel: Default::default() });
        self.app.eng.m.build_view();
    }
    /// Where the first scroll handle right of `from` is, found by its colour as a person would.
    fn handle(&self, from: f32) -> Option<Rect> {
        let c = theme::pal::thumb();
        let want = 0xFF00_0000 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32;
        let is = |x: usize, y: usize| self.raster.px[y * self.raster.w + x] == want;
        for x in from as usize..self.raster.w - 5 {
            for y in 0..self.raster.h - 20 {
                if (0..20).all(|d| is(x, y + d)) && is(x + 5, y + 10) {
                    let end = (y..self.raster.h).find(|&q| !is(x, q)).unwrap_or(self.raster.h);
                    let wide = (x..self.raster.w).take_while(|&q| is(q, y + 10)).count();
                    return Some(Rect::from_min_size(pos2(x as f32, y as f32), vec2(wide as f32, (end - y) as f32)));
                }
            }
        }
        None
    }
    fn save(&mut self, name: &str) {
        self.settle();
        let green = self.raster.px.iter().filter(|&&p| { let [b, g, r, _] = p.to_le_bytes(); g > r.saturating_add(8) && g > b.saturating_add(8) }).count();
        assert_eq!(green, 0, "green left in {name}");
        let Some(dir) = std::env::var_os("SHOTS") else { return };
        let (w, h) = (self.raster.w as u32, self.raster.h as u32);
        let mut b = b"BM".to_vec();
        for v in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, 0, 0, 0, 0, 0] { b.extend(v.to_le_bytes()) }
        b.extend(self.raster.px.iter().flat_map(|p| p.to_le_bytes()));
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.bmp")), b).unwrap();
    }
}

const LOG: &str = "Found 7-Zip [7zip.7zip] Version 25.01\nThis application is licensed to you by its owner.\nDownloading https://www.7-zip.org/a/7z2501-x64.exe\nInstaller hash does not match; this cannot be overridden when running as admin";

/// Every screen at every size, for looking at. Set SHOTS to a folder to keep the pictures.
#[test]
fn pictures() {
    for (w, h) in [(600.0, 400.0), (980.0, 640.0), (1800.0, 1000.0)] {
        for dark in [false, true] {
            let mut s = Shown::new(w, h, dark);
            let tag = format!("{w}x{h}_{}", if dark { "dark" } else { "light" });
            s.save(&format!("1updates_{tag}"));
            s.press(Key::ArrowDown);
            s.press(Key::Space);
            s.press(Key::ArrowDown);
            s.op(Verb::Update, samples()[4].clone(), State::Running, "", "Downloading");
            s.op(Verb::Update, samples()[0].clone(), State::Waiting, "", "");
            s.save(&format!("2chosen_{tag}"));
            s.app.eng.m.ops.clear();
            s.op(Verb::Update, samples()[0].clone(), State::Failed, "The download didn't match what was expected, so it wasn't installed. Try again later.", LOG);
            s.op(Verb::Install, samples()[1].clone(), State::Done, "", "ok");
            s.key(Key::Num2, Modifiers::CTRL);
            for _ in 0..12 { s.press(Key::ArrowDown) }
            s.save(&format!("3installed_{tag}"));
            s.app.eng.m.found = vec![samples()[4].clone(), pkg("VLC (Microsoft Store)", "XPDM1ZW6815MQM", "Unknown", "", "msstore"), pkg("VLC media player nightly", "VideoLAN.VLC.Nightly", "4.0.0", "", "winget")];
            s.app.eng.m.searched = "vlc".into();
            s.app.eng.m.texts[FIND] = "vlc".into();
            s.key(Key::Num3, Modifiers::CTRL);
            s.app.eng.select(Some(2));
            let k = s.app.eng.m.chosen().unwrap().key();
            s.app.eng.m.details.insert(k, "Publisher: VideoLAN\nVLC is a free and open source player that plays most files, discs and streams.\n\nWebsite: https://www.videolan.org/vlc/\nLicence: GPL-2.0".into());
            s.save(&format!("4find_{tag}"));
            s.key(Key::Num4, Modifiers::CTRL);
            s.app.eng.select(Some(1));
            s.save(&format!("5activity_{tag}"));
            s.click("Settings");
            s.save(&format!("6settings_{tag}"));
            s.key(Key::Num1, Modifiers::CTRL);
            s.click("Update all");
            s.save(&format!("7dialog_{tag}"));
        }
    }
    let mut s = Shown::new(600.0, 400.0, false);
    s.app.eng.managers.winget = None;
    s.app.eng.m.installed.clear();
    s.app.eng.m.build_view();
    s.save("8nothing_600x400_light");
    let mut s = Shown::new(640.0, 420.0, false);
    s.scale = 1.5;
    s.press(Key::ArrowDown);
    s.save("9scaled_150");
}

/// A job from start to end, in the strip and in Activity.
#[test]
fn progress_is_shown_and_ends_clearly() {
    for (w, h) in [(600.0, 400.0), (980.0, 640.0)] {
        for dark in [false, true] {
            let mut s = Shown::new(w, h, dark);
            let tag = format!("{w}x{h}_{}", if dark { "dark" } else { "light" });
            s.op(Verb::Install, samples()[4].clone(), State::Running, "", "Downloading\n");
            s.key(Key::Num4, Modifiers::CTRL);
            s.app.eng.select(Some(0));
            s.settle();
            assert!(s.names.iter().any(|n| n.0.starts_with("Installing VLC media player. Step 2 of 4: Downloading, 42% (") && n.0.ends_with("35% overall")), "{:?}", s.names);
            s.save(&format!("15measured_{tag}"));
            s.app.eng.m.ops[0].progress.text("Verified");
            s.save(&format!("16busy_{tag}"));
            assert!(s.names.iter().any(|n| n.0.contains("Step 4 of 4: Installing (") && n.0.ends_with("75% overall")), "{:?}", s.names);
            s.app.eng.m.ops[0].state = State::Done;
            s.app.eng.m.ops[0].progress.finish();
            s.save(&format!("17done_{tag}"));
            assert!(s.has("Installed VLC media player successfully"));
        }
    }
}

#[test]
fn keyboard_moves_ticks_and_jumps() {
    let mut s = Shown::new(980.0, 640.0, false);
    s.press(Key::ArrowDown);
    assert_eq!(s.chosen(), "7-Zip 24.09 (x64)");
    s.press(Key::ArrowDown);
    s.press(Key::Space);
    assert_eq!((s.chosen().as_str(), s.app.eng.m.ticked()), ("Epic Games Launcher", 1));
    assert!(s.has("Update selected (1)"));
    s.typed("v");
    assert_eq!(s.chosen(), "VLC media player");
    s.press(Key::End);
    let last = s.app.eng.m.view.len() - 1;
    assert_eq!(s.app.eng.m.selected_row(), Some(last));
    s.press(Key::Home);
    assert_eq!(s.app.eng.m.selected_row(), Some(0));
    for (k, tab) in [(Key::Num2, INSTALLED), (Key::Num3, FIND), (Key::Num4, ACTIVITY), (Key::Num1, UPDATES)] {
        s.key(k, Modifiers::CTRL);
        assert_eq!(s.app.eng.m.tab, tab);
    }
}

#[test]
fn search_box_filters_and_ctrl_f_selects() {
    let mut s = Shown::new(980.0, 640.0, false);
    s.key(Key::F, Modifiers::CTRL);
    s.typed("firefox");
    assert_eq!((s.app.eng.m.texts[UPDATES].as_str(), s.app.eng.m.view.len()), ("firefox", 1));
    s.press(Key::Enter);
    s.press(Key::ArrowDown);
    assert!(s.chosen().contains("Firefox"));
    s.key(Key::F, Modifiers::CTRL);
    s.typed("vlc"); // replaces what was selected
    assert_eq!(s.app.eng.m.texts[UPDATES], "vlc");
}

#[test]
fn dialogs_default_to_the_safe_answer() {
    let mut s = Shown::new(980.0, 640.0, false);
    for safe in [Key::Enter, Key::Escape] {
        s.click("Update all");
        assert!(s.has("Not now"));
        s.press(safe);
        assert!(!s.has("Not now"));
        assert_eq!(s.app.eng.m.ops.len(), 0);
    }
    s.key(Key::Num2, Modifiers::CTRL);
    s.typed("e");
    s.press(Key::Delete);
    assert!(s.has("Uninstall Epic Games Launcher?") && s.has("Keep it"));
    // Nothing behind the question reacts while it's open.
    s.key(Key::Num1, Modifiers::CTRL);
    assert_eq!(s.app.eng.m.tab, INSTALLED);
    s.click("Keep it");
    assert_eq!(s.app.eng.m.ops.len(), 0);
}

#[test]
fn a_saved_list_cannot_be_acted_on() {
    let mut s = Shown::new(980.0, 640.0, false);
    s.app.eng.m.stale = vec![Mgr::Winget];
    s.press(Key::ArrowDown);
    s.press(Key::Space);
    for b in ["Update all", "Update selected (1)", "Update", "Uninstall"] { s.click(b); assert!(s.app.eng.m.ops.is_empty() && !s.has("Not now") && !s.has("Keep it"), "{b}") }
    s.press(Key::Delete);
    assert!(!s.has("Keep it"));
}

#[test]
fn closing_during_an_install_asks_first() {
    let mut s = Shown::new(980.0, 640.0, false);
    s.click("Close");
    assert!(matches!(s.app.asks.pop(), Some(Ask::Close)));
    s.op(Verb::Install, samples()[0].clone(), State::Running, "", "");
    s.click("Close");
    assert!(s.app.asks.is_empty() && s.has("Keep going"));
    s.press(Key::Enter);
    assert!(s.app.asks.is_empty());
    s.click("Close");
    s.click("Stop and close");
    assert!(matches!(s.app.asks.pop(), Some(Ask::Close)));
}

#[test]
fn rows_and_ticks_answer_every_click() {
    let mut s = Shown::new(980.0, 640.0, false);
    s.press(Key::ArrowDown);
    let list = s.names.iter().find(|n| n.0.starts_with("7-Zip")).unwrap().1;
    for i in 0..40 {
        let row = i % 4;
        let y = list.top() + 22.0 + row as f32 * 44.0;
        s.at(pos2(list.left() + 200.0, y));
        assert_eq!(s.app.eng.m.selected_row(), Some(row), "click {i}");
        let n = s.app.eng.m.ticked();
        s.at(pos2(list.left() + 15.0, y));
        assert_ne!(s.app.eng.m.ticked(), n, "tick {i}");
    }
}

/// The bar can be seen, dragged, wheeled and swiped, and the last row can be reached.
#[test]
fn lists_scroll_to_the_end_small_dark() { scrolls(600.0, 400.0, true) }
#[test]
fn lists_scroll_to_the_end_small_light() { scrolls(600.0, 400.0, false) }
#[test]
fn lists_scroll_to_the_end_large_dark() { scrolls(1800.0, 1000.0, true) }
#[test]
fn lists_scroll_to_the_end_large_light() { scrolls(1800.0, 1000.0, false) }

fn scrolls(w: f32, h: f32, dark: bool) {
    for tab in [UPDATES, INSTALLED, FIND, ACTIVITY] {
        for how in ["drag", "wheel", "trackpad"] {
            let at = format!("{w}x{h} dark {dark} tab {tab} {how}");
            let mut s = Shown::new(w, h, dark);
            let many: Vec<Pkg> = (0..60).map(|i| pkg(&format!("Many {i:02}"), &format!("Many.App{i:02}"), "1.0", "2.0", "winget")).collect();
            s.app.eng.m.installed = many.clone();
            s.app.eng.m.found = many.clone();
            s.app.eng.m.searched = "many".into();
            for p in many { s.op(Verb::Install, p, State::Done, "", "ok") }
            s.key([Key::Num1, Key::Num2, Key::Num3, Key::Num4][tab], Modifiers::CTRL);
            s.app.eng.m.build_view();
            s.app.eng.select(None);
            s.settle();
            let bar = s.handle(w / 2.0).unwrap_or_else(|| panic!("no bar: {at}"));
            assert!(bar.width() >= 8.0, "{bar:?} {at}");
            let row = pos2(bar.left() - 200.0, h - 44.0 - 12.0); // just above the sheet's bottom edge
            if how == "drag" {
                let (from, to) = (bar.center(), pos2(bar.center().x, h + 50.0));
                let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                s.frame(vec![Event::PointerMoved(from)]);
                s.frame(vec![button(from, true)]);
                for i in 1..=4 { s.frame(vec![Event::PointerMoved(from.lerp(to, i as f32 / 4.0))]) }
                s.frame(vec![button(to, false)]);
            } else {
                s.frame(vec![Event::PointerMoved(row)]);
                let (unit, step, source) = if how == "wheel" { (MouseWheelUnit::Line, -3.0, MouseWheelSource::Unknown) } else { (MouseWheelUnit::Point, -60.0, MouseWheelSource::Trackpad) };
                for _ in 0..60 { s.frame(vec![Event::MouseWheel { unit, delta: vec2(0.0, step), phase: TouchPhase::Move, source, modifiers: Modifiers::NONE }]) }
            }
            for _ in 0..10 { s.frame(vec![]) }
            s.at(row);
            assert_eq!(s.app.eng.m.selected_row(), Some(s.app.eng.m.view.len() - 1), "{at}");
        }
    }
}

/// With details open in the smallest window, the list and the text both end inside what can be seen.
#[test]
fn short_views_are_not_cut_off() {
    let mut s = Shown::new(600.0, 400.0, true);
    s.op(Verb::Update, samples()[0].clone(), State::Failed, "It didn't finish.", &"A line of the log\n".repeat(80));
    for _ in 0..9 { s.op(Verb::Install, samples()[1].clone(), State::Done, "", "ok") }
    s.key(Key::Num4, Modifiers::CTRL);
    s.press(Key::End);
    for _ in 0..10 { s.frame(vec![]) }
    s.save("14short_list");
    let whole = |s: &Shown, from: f32| {
        let bar = s.handle(from).unwrap();
        let px = |x: f32, y: f32| s.raster.px[y as usize * s.raster.w + x as usize];
        // A handle at the end of its track has a round end; one that is cut off stops flat.
        assert_eq!(px(bar.center().x, bar.bottom() + 2.0), px(bar.center().x, bar.center().y), "cut off at {bar:?}");
        bar
    };
    let list = whole(&s, 575.0 - 14.0);
    assert!(list.bottom() < 220.0, "{list:?}");
    s.click("Close details");
    s.press(Key::End);
    for _ in 0..10 { s.frame(vec![]) }
    assert_eq!(s.app.eng.m.selected_row(), Some(9));
}

/// Logs, Settings and long questions use the same bar.
#[test]
fn other_long_views_show_the_bar() {
    for dark in [false, true] {
        let mut s = Shown::new(600.0, 400.0, dark);
        s.click("Settings");
        s.save(&format!("10settings_bar_{dark}"));
        assert!(s.handle(300.0).is_some(), "settings");
        s.op(Verb::Update, samples()[0].clone(), State::Failed, "It didn't finish.", &"A line of the log\n".repeat(80));
        s.key(Key::Num4, Modifiers::CTRL);
        s.app.eng.select(Some(0));
        s.save(&format!("11log_bar_{dark}"));
        assert!(s.handle(300.0).is_some(), "log");
        s.app.eng.m.ops.clear();
        s.app.eng.m.installed = (0..60).map(|i| pkg(&format!("Many {i:02}"), &format!("Many.App{i:02}"), "1.0", "2.0", "winget")).collect();
        s.key(Key::Num1, Modifiers::CTRL);
        s.save(&format!("12updates_bar_{dark}"));
        s.click("Update all");
        s.save(&format!("13dialog_{dark}"));
    }
}
