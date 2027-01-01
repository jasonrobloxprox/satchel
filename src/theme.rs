//! The design kit: every colour, size, icon and shared control lives here, and nowhere else.
use egui::{epaint::CornerRadius, *};

/// Colours by role. Read at runtime, so the theme can change while the app is open.
pub mod pal {
    use egui::Color32;
    use std::cell::Cell;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST};

    const ROLES: usize = 13;
    // deep, bg, surface, raised, line, ink, muted, accent, fill, on_fill, bad, pick, on_pick
    const LIGHT: [u32; ROLES] = [0xECECED, 0xFFFFFF, 0xF5F5F6, 0xE5E5E7, 0xCDCDD1, 0x1C1C1E, 0x5A5A60, 0x0F0F10, 0x242426, 0xFFFFFF, 0xA3262A, 0xDCDCE0, 0x1C1C1E];
    /// Matte black: near-black behind, charcoal on top, and off-white for what can be acted on.
    const DARK: [u32; ROLES] = [0x0E0E0F, 0x161617, 0x202022, 0x2A2A2C, 0x3D3D40, 0xF0F0F1, 0xA0A0A5, 0xE4E4E7, 0xDCDCDF, 0x161617, 0xEB7480, 0x38383B, 0xF0F0F1];
    // Only the thread that draws uses these.
    thread_local! { static NOW: Cell<[u32; ROLES]> = const { Cell::new([0; ROLES]) } }

    /// The person's own high-contrast colours win over either theme. Returns whether anything changed.
    pub fn set(dark: bool) -> bool {
        let mut c = if dark { DARK } else { LIGHT };
        unsafe {
            let mut hc: HIGHCONTRASTW = std::mem::zeroed();
            hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, &mut hc as *mut _ as _, 0);
            if hc.dwFlags & HCF_HIGHCONTRASTON != 0 {
                let sys = |i| { let c = GetSysColor(i); (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF };
                let (bg, fg, hi, on) = (sys(COLOR_WINDOW), sys(COLOR_WINDOWTEXT), sys(COLOR_HIGHLIGHT), sys(COLOR_HIGHLIGHTTEXT));
                c = [bg, bg, bg, bg, fg, fg, fg, hi, hi, on, fg, hi, on];
            }
        }
        NOW.replace(c) != c
    }
    fn at(i: usize) -> Color32 { let c = NOW.get()[i]; Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8) }
    /// Behind everything: title bar, navigation and the job strip.
    pub fn deep() -> Color32 { at(0) }
    pub fn bg() -> Color32 { at(1) }
    /// Panels, and rows pointed at.
    pub fn surface() -> Color32 { at(2) }
    /// Controls, hover, tracks.
    pub fn raised() -> Color32 { at(3) }
    pub fn line() -> Color32 { at(4) }
    pub fn ink() -> Color32 { at(5) }
    pub fn muted() -> Color32 { at(6) }
    /// Only for what is chosen or can be acted on now.
    pub fn accent() -> Color32 { at(7) }
    /// The main button and ticks, with the words on them.
    pub fn fill() -> Color32 { at(8) }
    pub fn on_fill() -> Color32 { at(9) }
    pub fn bad() -> Color32 { at(10) }
    /// The chosen row, and the words on it.
    pub fn pick() -> Color32 { at(11) }
    pub fn on_pick() -> Color32 { at(12) }
    /// The scroll bar's handle. Its track is `raised`, so the two must stay well apart.
    pub fn thumb() -> Color32 { super::mix(line(), muted(), 0.6) }
    /// The faint line between things.
    pub fn hair() -> Color32 { super::mix(bg(), line(), 0.6) }
    pub fn dark() -> bool { let c = bg(); c.r() as u32 + c.g() as u32 + (c.b() as u32) < 384 }
}

/// Icons from Lucide.
pub mod ic {
    pub const WINDOW: &str = "\u{e426}";
    pub const SEARCH: &str = "\u{e151}";
    pub const CLOCK: &str = "\u{e087}";
    pub const GEAR: &str = "\u{e154}";
    pub const CLOSE: &str = "\u{e1b2}";
    pub const MINUS: &str = "\u{e11c}";
    pub const SQUARE: &str = "\u{e167}";
    pub const CHECK: &str = "\u{e06c}";
}

pub const GAP: f32 = 8.0;
pub const PAD: f32 = 16.0;
pub const EDGE: f32 = 24.0;
pub const SMALL: f32 = 12.0;
pub const BODY: f32 = 13.0;
pub const LARGE: f32 = 14.0;
pub const TITLE: f32 = 17.0;
pub const DISPLAY: f32 = 25.0;
/// Controls have small corners, the things that hold them larger ones.
pub const ROUND: f32 = 6.0;
pub const ROUND_CARD: f32 = 8.0;
/// Every ordinary button and field.
pub const TALL: f32 = 32.0;
pub const MOTION: f32 = 0.14;
/// The scroll bar, and the room it takes beside what it scrolls.
pub const SCROLL: f32 = 10.0;
pub const SCROLL_LANE: f32 = SCROLL + 4.0;

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Windows' own fonts, for names in scripts ours don't cover. The files are
/// mapped, not read, so only the few pages with the glyphs in use take up memory.
fn system_font(file: &str) -> Option<&'static [u8]> {
    let path = std::path::Path::new(&std::env::var_os("WINDIR")?).join("Fonts").join(file);
    let map = unsafe { memmap2::Mmap::map(&std::fs::File::open(path).ok()?).ok()? };
    Some(Box::leak(Box::new(map)))
}

/// Segoe UI is read from Windows, so it adds nothing to the file and is shared with every other program.
pub fn install(ctx: &Context) {
    let mut f = FontDefinitions::empty();
    f.font_data.insert("icons".into(), std::sync::Arc::new(FontData::from_static(include_bytes!("../assets/fonts/icons.ttf"))));
    let mut have = vec![];
    // The last four are only for names in scripts Segoe UI doesn't cover.
    for file in ["segoeui.ttf", "seguisb.ttf", "tahoma.ttf", "malgun.ttf", "msyh.ttc", "seguisym.ttf"] {
        if let Some(b) = system_font(file) {
            f.font_data.insert(file.into(), std::sync::Arc::new(FontData::from_static(b)));
            have.push(file.to_string());
        }
    }
    let list = |first: &str| {
        let mut l: Vec<String> = have.iter().filter(|h| *h == first).cloned().collect();
        l.extend(have.iter().filter(|h| *h != first && *h != "seguisb.ttf").cloned());
        l.push("icons".into());
        l
    };
    for (family, first) in [(FontFamily::Proportional, "segoeui.ttf"), (FontFamily::Monospace, "segoeui.ttf"),
        (FontFamily::Name("strong".into()), "seguisb.ttf"), (FontFamily::Name("title".into()), "seguisb.ttf")] {
        f.families.insert(family, list(first));
    }
    f.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    ctx.set_fonts(f);
    // Small circles come from a texture otherwise, and turn square without smoothing.
    ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
    apply(ctx);
}

/// Put the current theme's colours and our sizes into egui.
pub fn apply(ctx: &Context) {
    ctx.set_theme(if pal::dark() { Theme::Dark } else { Theme::Light });
    ctx.all_styles_mut(|s| {
        s.animation_time = MOTION;
        s.spacing.item_spacing = vec2(GAP, GAP);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.scroll = style::ScrollStyle { bar_width: SCROLL, bar_inner_margin: SCROLL_LANE - SCROLL, handle_min_length: 36.0, ..style::ScrollStyle::solid() };
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.25;
        s.text_styles = [
            (TextStyle::Small, body(SMALL)), (TextStyle::Body, body(BODY)), (TextStyle::Button, strong(BODY)),
            (TextStyle::Heading, title(TITLE)), (TextStyle::Monospace, body(BODY)),
        ].into();
        let v = &mut s.visuals;
        v.panel_fill = pal::bg();
        v.window_fill = pal::raised();
        v.window_stroke = Stroke::new(1.0, pal::line());
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(if pal::dark() { 120 } else { 40 }) };
        v.extreme_bg_color = pal::raised();
        v.override_text_color = None;
        v.selection.bg_fill = mix(pal::raised(), pal::accent(), 0.25);
        v.selection.stroke = Stroke::new(1.5, pal::accent());
        v.hyperlink_color = pal::accent();
        v.text_cursor.stroke = Stroke::new(2.0, pal::ink());
        // egui paints scroll handles with `bg_fill` over a track of `extreme_bg_color`; the same colour for both hides the bar.
        for (w, fill, solid, text) in [
            (&mut v.widgets.noninteractive, pal::surface(), pal::surface(), pal::ink()), (&mut v.widgets.inactive, pal::raised(), pal::thumb(), pal::ink()),
            (&mut v.widgets.hovered, pal::line(), pal::muted(), pal::ink()), (&mut v.widgets.active, pal::line(), pal::ink(), pal::accent()),
            (&mut v.widgets.open, pal::line(), pal::line(), pal::ink()),
        ] {
            w.bg_fill = solid;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, if text == pal::ink() { mix(pal::raised(), pal::ink(), 0.07) } else { pal::line() });
            w.fg_stroke = Stroke::new(1.5, text);
            w.corner_radius = CornerRadius::same(ROUND as u8);
            w.expansion = 0.0;
        }
    });
}

pub fn text(s: impl Into<String>) -> RichText {
    RichText::new(s).font(body(BODY)).color(pal::ink())
}
pub fn quiet(s: impl Into<String>) -> RichText {
    RichText::new(s).font(body(SMALL)).color(pal::muted())
}
pub fn label(s: impl Into<String>) -> RichText {
    RichText::new(s).font(title(LARGE)).color(pal::ink())
}

fn press(ui: &mut Ui, fills: [Color32; 3], edge: Color32, ink: Color32, icon: &str, words: &str, size: Vec2) -> Response {
    let g = ui.painter().layout_no_wrap(words.into(), strong(BODY), ink);
    let i = ui.painter().layout_no_wrap(icon.into(), icons(15.0), ink);
    let gap = if icon.is_empty() || words.is_empty() { 0.0 } else { 7.0 };
    let need = i.size().x + gap + g.size().x;
    let (r, resp) = ui.allocate_exact_size(vec2(size.x.max(need + 24.0), size.y), Sense::click());
    let on = ui.ctx().animate_bool(resp.id, resp.hovered());
    let fill = if resp.is_pointer_button_down_on() { fills[2] } else { mix(fills[0], fills[1], on) };
    ui.painter().rect(r, ROUND, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let x = r.center().x - need / 2.0;
    ui.painter().galley(pos2(x, r.center().y - i.size().y / 2.0), i.clone(), ink);
    ui.painter().galley(pos2(x + i.size().x + gap, r.center().y - g.size().y / 2.0), g, ink);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, words));
    focus_ring(resp)
}

/// The main action on a screen: at most one per view.
pub fn primary(ui: &mut Ui, words: &str) -> Response {
    primary_icon(ui, "", words, vec2(0.0, TALL))
}
pub fn primary_icon(ui: &mut Ui, icon: &str, words: &str, size: Vec2) -> Response {
    // Towards the words, so hover and press show on a light fill as well as a dark one.
    let (a, on) = (pal::fill(), pal::on_fill());
    press(ui, [a, mix(a, on, 0.14), mix(a, on, 0.28)], mix(a, on, 0.14), on, icon, words, size)
}
pub fn button(ui: &mut Ui, words: &str) -> Response {
    button_icon(ui, "", words, vec2(0.0, TALL))
}
pub fn button_icon(ui: &mut Ui, icon: &str, words: &str, size: Vec2) -> Response {
    press(ui, [pal::raised(), pal::line(), pal::surface()], mix(pal::raised(), pal::ink(), 0.07), pal::ink(), icon, words, size)
}

/// A bare icon. It must carry a tooltip saying what it does.
pub fn icon_button(ui: &mut Ui, icon: &str, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, ROUND, pal::raised());
    }
    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, icons(15.0), if resp.hovered() { pal::ink() } else { pal::muted() });
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    focus_ring(resp).on_hover_text(tip)
}

pub fn focus_ring(r: Response) -> Response {
    if r.has_focus() {
        r.ctx.layer_painter(r.layer_id).rect_stroke(r.rect.expand(1.0), ROUND + 1.0, Stroke::new(2.0, pal::accent()), StrokeKind::Outside);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// One of a few choices, side by side.
pub fn segment<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let w: Vec<f32> = options.iter().map(|o| ui.painter().layout_no_wrap(o.1.into(), strong(BODY), pal::ink()).size().x + 24.0).collect();
    let (all, base) = ui.allocate_exact_size(vec2(w.iter().sum::<f32>() + 4.0, TALL), Sense::hover());
    ui.painter().rect(all, ROUND + 1.0, pal::surface(), Stroke::new(1.0, pal::line()), StrokeKind::Inside);
    let mut changed = false;
    for (i, (v, words)) in options.iter().enumerate() {
        let at = Rect::from_min_size(all.min + vec2(2.0 + w[..i].iter().sum::<f32>(), 2.0), vec2(w[i], TALL - 4.0));
        let r = ui.interact(at, base.id.with(i), Sense::click());
        let on = *v == *value;
        if on { ui.painter().rect(at, ROUND - 1.0, pal::pick(), Stroke::new(1.0, pal::accent()), StrokeKind::Inside); }
        let ink = if on { pal::on_pick() } else if r.hovered() { pal::ink() } else { pal::muted() };
        ui.painter().text(at.center(), Align2::CENTER_CENTER, words, strong(BODY), ink);
        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *words));
        if focus_ring(r).clicked() && !on { *value = *v; changed = true }
    }
    changed
}

pub fn card<R>(ui: &mut Ui, inner: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().fill(pal::surface()).stroke(Stroke::new(1.0, pal::hair())).corner_radius(ROUND_CARD as u8).inner_margin(inner - 1.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// How far something has got. `busy` is the part being worked on that can't be measured: a light moves
/// over it, dimmer than the bar so it isn't taken for progress.
pub fn meter(ui: &Ui, r: Rect, percent: u8, busy: Option<Rangef>, ink: Color32) {
    let at = |p: f32| r.left() + r.width() * p / 100.0;
    let p = ui.painter();
    p.rect_filled(r, r.height() / 2.0, pal::raised());
    if let Some(b) = busy {
        let (from, to) = (at(b.min), at(b.max));
        let moving = ui.style().animation_time > 0.0;
        let long = if moving { (to - from) * 0.35 } else { to - from };
        // There and back every 2.4 seconds.
        let t = if moving { (ui.input(|i| i.time) / 2.4 * std::f64::consts::TAU).sin() as f32 * 0.5 + 0.5 } else { 0.0 };
        let x = from + (to - from - long) * t;
        p.rect_filled(Rect::from_x_y_ranges(x..=x + long, r.y_range()), r.height() / 2.0, pal::thumb());
        // A few pictures a second are enough to show it is alive, and cost a slow laptop little.
        if moving { ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)) }
    }
    if percent > 0 { p.rect_filled(r.with_max_x(at(percent as f32)), r.height() / 2.0, ink); }
}

/// One line of text that ends in "…" when it doesn't fit.
pub fn fit(p: &Painter, at: Pos2, side: Align2, words: impl Into<String>, font: FontId, ink: Color32, width: f32) -> Rect {
    let mut job = text::LayoutJob::simple_singleline(words.into(), font, ink);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(0.0));
    let g = p.layout_job(job);
    let r = side.anchor_size(at, g.size());
    p.galley(r.min, g, ink);
    r
}
