//! Draws the real screens without a window, and presses things by the names a screen reader hears.
use crate::{app::App, raster::Raster, theme, window::{Ask, Look}};
use egui::*;
use satchel_core::engine::{Engine, Op, State, ACTIVITY, FIND, INSTALLED, UPDATES};
use satchel_core::{managers::Managers, Mgr, Pkg, Verb};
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
        self.app.eng.m.ops.push(Op { id, verb, pkg: p, state, note: note.into(), log: log.into(), pct: (state == State::Running).then_some(42),
            started: Some(std::time::Instant::now()), quiet: false, cancel: Default::default() });
        self.app.eng.m.build_view();
    }
    fn save(&mut self, name: &str) {
        self.settle();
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
