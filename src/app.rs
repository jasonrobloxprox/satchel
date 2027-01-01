//! The screens. They read the engine's state and call it; no rule about packages is decided here.
use crate::{theme::*, window::{Ask, Look}};
use egui::*;
use satchel_core::engine::{doing, state_word, strip_text, verb, Confirm, Engine, Op, State, ACTIVITY, FIND, INSTALLED, UPDATES};
use satchel_core::{wide, Mgr};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const BAR: f32 = 46.0;
const RAIL: f32 = 176.0;
const RAIL_SLIM: f32 = 52.0;
const STRIP: f32 = 44.0;
/// With a job running: its name, its step and the bar.
const STRIP_BUSY: f32 = 72.0;
/// Corner of the sheet the page sits on.
const SHEET: f32 = 10.0;
/// Pages stop growing here and sit in the middle, or tables get a hole in them on big screens.
const WIDEST: f32 = 1200.0;
const ROW: f32 = 44.0;
/// Room for the tick in front of each update.
const TICK: f32 = 32.0;

enum Dialog { Ask(Confirm), Close { title: String } }

pub struct App {
    pub asks: Vec<Ask>,
    pub eng: Engine,
    pub look: Look,
    settings: bool,
    dialog: Option<Dialog>,
    /// A dialog's safe button gets the keyboard once, when it opens.
    fresh: bool,
    focus: Option<Id>,
    reveal: bool,
    typed: (String, Option<Instant>),
    copied: Option<Instant>,
    /// Select what is in the search box as soon as it has the keyboard.
    pick_all: bool,
    tall: f32,
}

fn list_id() -> Id { Id::unique("apps") }
fn search_id() -> Id { Id::unique("search") }

impl App {
    pub fn new(eng: Engine, look: Look) -> Self {
        App { asks: vec![], eng, look, settings: false, dialog: None, fresh: false, focus: Some(list_id()), reveal: false, typed: Default::default(), copied: None, pick_all: false, tall: 0.0 }
    }

    /// Closing in the middle of an install is asked about first.
    pub fn close(&mut self) {
        match self.eng.m.running() {
            Some(o) => { let title = format!("Stop and close? {} {} isn't finished.", doing(o.verb), o.pkg.name); self.open(Dialog::Close { title }) }
            None => self.asks.push(Ask::Close),
        }
    }

    fn open(&mut self, d: Dialog) { self.dialog = Some(d); self.fresh = true }
    fn ask(&mut self, c: Option<Confirm>) { if let Some(c) = c { self.open(Dialog::Ask(c)) } }

    fn go(&mut self, tab: usize) {
        self.settings = false;
        self.eng.switch(tab);
        self.reveal = true;
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        if self.dialog.is_none() { self.shortcuts(ui) } else {
            // The backdrop stops the mouse; this stops a screen reader pressing what is behind the question.
            ui.visuals_mut().disabled_alpha = 1.0;
            ui.disable();
        }
        let all = ui.max_rect();
        let slim = all.width() < 760.0;
        let rail = if slim { RAIL_SLIM } else { RAIL };
        let foot = all.bottom() - if self.eng.m.running().is_some() { STRIP_BUSY } else { STRIP };
        self.bar(ui, all.with_max_y(all.top() + BAR), rail);
        self.rail(ui, Rect::from_min_max(all.min + vec2(0.0, BAR), pos2(all.left() + rail, foot)), slim);
        let page = Rect::from_min_max(all.min + vec2(rail, BAR), pos2(all.right() - 8.0, foot));
        ui.painter().rect(page, SHEET, pal::bg(), Stroke::new(1.0, pal::hair()), StrokeKind::Inside);
        let edge = if slim { PAD } else { EDGE };
        let area = Rect::from_min_max(page.min + vec2(edge, PAD), page.max - vec2(edge, 1.0));
        let area = area.shrink2(vec2(((area.width() - WIDEST) / 2.0).max(0.0).floor(), 0.0));
        let which = if self.settings { 9 } else { self.eng.m.tab };
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt(which), |ui| {
            ui.set_clip_rect(page.shrink(1.0));
            if self.settings { self.settings(ui) } else { self.page(ui) }
        });
        self.strip(ui, all.with_min_y(foot));
        self.dialogs(ui.ctx());
        if let Some(id) = self.focus.take() { ui.memory_mut(|m| m.request_focus(id)) }
        if self.eng.m.running().is_some() { ui.ctx().request_repaint_after(Duration::from_secs(1)) } // the clock in the strip
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        let hit = |k| ui.input_mut(|i| i.consume_key(Modifiers::CTRL, k));
        for (i, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4].into_iter().enumerate() {
            if hit(k) { self.go(i); self.focus = Some(if i == FIND { search_id() } else { list_id() }) }
        }
        if hit(Key::F) {
            if self.settings || self.eng.m.tab == ACTIVITY { self.go(FIND) }
            self.focus = Some(search_id());
            self.pick_all = true;
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) && !self.eng.m.refreshing { self.eng.check_again() }
    }

    // ---- Frame ----------------------------------------------------------------

    fn bar(&mut self, ui: &mut Ui, rect: Rect, rail: f32) {
        let drag = ui.interact(rect, Id::unique("bar"), Sense::CLICK | Sense::DRAG);
        if drag.drag_started() { self.asks.push(Ask::Drag) }
        if drag.double_clicked() { self.asks.push(Ask::Maximize) }
        logo(ui.painter(), rect.min + vec2(26.0, BAR / 2.0));
        if rail > RAIL_SLIM { ui.painter().text(rect.min + vec2(44.0, BAR / 2.0), Align2::LEFT_CENTER, "Satchel", title(15.0), pal::ink()); }

        // Three window buttons, a gap to drag by, and Search when it's wanted.
        let finding = !self.settings && self.eng.m.tab == FIND;
        let room = rect.width() - rail - 3.0 * 44.0 - 28.0 - if finding { 80.0 } else { 0.0 };
        let find = Rect::from_min_size(pos2(rect.left() + rail, rect.top() + 7.0), vec2(room.min(340.0), TALL));
        let tab = if self.settings || self.eng.m.tab == ACTIVITY { FIND } else { self.eng.m.tab };
        let hint = match tab { FIND => "Find an app, such as VLC", UPDATES => "Filter updates", _ => "Filter installed apps" };
        let field = TextEdit::singleline(&mut self.eng.m.texts[tab]).id(search_id()).hint_text(RichText::new(hint).font(body(BODY)).color(pal::muted()))
            .font(body(BODY)).text_color(pal::ink()).background_color(pal::bg()).margin(Margin { left: 32, right: 10, top: 7, bottom: 7 }).align(Align2::LEFT_CENTER);
        let r = ui.put(find, field);
        if self.pick_all && r.has_focus() {
            self.pick_all = false;
            if let Some(mut s) = text_edit::TextEditState::load(ui.ctx(), search_id()) {
                s.cursor.set_char_range(Some(text::CCursorRange::select_all_str(&self.eng.m.texts[tab])));
                s.store(ui.ctx(), search_id());
                ui.ctx().request_repaint();
            }
        }
        r.widget_info(|| WidgetInfo::text_edit(true, "", &self.eng.m.texts[tab], hint));
        ui.painter().rect_stroke(find, ROUND, if r.has_focus() { Stroke::new(2.0, pal::accent()) } else { Stroke::new(1.0, pal::line()) }, StrokeKind::Inside);
        ui.painter().text(pos2(find.left() + 17.0, find.center().y), Align2::CENTER_CENTER, ic::SEARCH, icons(14.0), pal::muted());
        if self.eng.m.texts[tab].is_empty() && !r.has_focus() && find.width() > 260.0 {
            ui.painter().text(find.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, "Ctrl F", body(SMALL), pal::muted());
        }
        if r.gained_focus() && tab == FIND && !finding { self.go(FIND) }
        if r.changed() && tab != FIND { self.eng.m.build_view() }
        let mut start = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if start && tab != FIND { self.focus = Some(list_id()); start = false }

        let right = rect.with_min_x(find.right() + GAP);
        if finding {
            let at = Rect::from_min_size(pos2(right.left(), find.top()), vec2(72.0, TALL));
            let ready = !self.eng.managers.all().is_empty();
            start |= ui.scope_builder(UiBuilder::new().max_rect(at), |ui| ui.add_enabled_ui(ready, |ui| button(ui, "Search").clicked()).inner).inner;
        }
        if start { self.eng.search(); self.focus = Some(list_id()) }

        ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (what, icon, name) in [(Ask::Close, ic::CLOSE, "Close"), (Ask::Maximize, ic::SQUARE, "Maximize"), (Ask::Minimize, ic::MINUS, "Minimize")] {
                let (r, resp) = ui.allocate_exact_size(vec2(44.0, BAR - 10.0), Sense::CLICK);
                let (hot, close) = (resp.hovered(), matches!(what, Ask::Close));
                if hot { ui.painter().rect_filled(r, 0.0, if close { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { pal::raised() }); }
                let ink = if hot && close { Color32::WHITE } else if hot { pal::ink() } else { pal::muted() };
                ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, icons(if name == "Maximize" { 11.5 } else { 14.5 }), ink);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                if resp.clicked() { if close { self.close() } else { self.asks.push(what) } }
            }
        });
    }

    fn rail(&mut self, ui: &mut Ui, rect: Rect, slim: bool) {
        let m = &self.eng.m;
        let busy = m.waiting() + m.running().is_some() as usize;
        let links = [(UPDATES, "", "Updates", m.updates().count()), (INSTALLED, ic::WINDOW, "Installed", 0), (FIND, ic::SEARCH, "Find apps", 0),
            (ACTIVITY, ic::CLOCK, "Activity", busy), (9, ic::GEAR, "Settings", 0)];
        for (i, icon, name, count) in links {
            let y = if i == 9 { rect.bottom() - 40.0 } else { rect.top() + 4.0 + i as f32 * 36.0 };
            let r = Rect::from_min_size(pos2(rect.left() + 8.0, y), vec2(rect.width() - 16.0, 32.0));
            let resp = ui.interact(r, Id::unique(("rail", i)), Sense::click());
            let on = if i == 9 { self.settings } else { !self.settings && self.eng.m.tab == i };
            if on || resp.hovered() { ui.painter().rect_filled(r, ROUND, if on { pal::pick() } else { pal::raised() }); }
            let ink = if on { pal::on_pick() } else if resp.hovered() { pal::ink() } else { pal::muted() };
            let at = pos2(r.left() + 18.0, r.center().y);
            if i == UPDATES { arrow(ui.painter(), at, ink) } else { ui.painter().text(at, Align2::CENTER_CENTER, icon, icons(16.0), ink); }
            if !slim { ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, name, strong(BODY), ink); }
            if count > 0 {
                if slim { ui.painter().circle_filled(pos2(r.right() - 6.0, r.top() + 7.0), 3.5, if on { pal::on_pick() } else { pal::accent() }); }
                else { ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, count, strong(SMALL), if on { pal::on_pick() } else { pal::accent() }); }
            }
            let said = if count > 0 { format!("{name}, {count}") } else { name.into() };
            resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, &said));
            let resp = focus_ring(resp);
            let resp = if slim { resp.on_hover_text(&said) } else { resp };
            if resp.clicked() {
                if i == 9 { self.settings = true } else {
                    self.go(i);
                    if i == FIND { self.focus = Some(search_id()) }
                }
            }
        }
    }

    /// What is happening now, on every screen.
    fn strip(&mut self, ui: &mut Ui, rect: Rect) {
        let m = &self.eng.m;
        let (running, waiting) = (m.running().is_some(), m.waiting());
        let stopping = m.running().is_some_and(|o| o.cancel.load(Ordering::Relaxed));
        let words = strip_text(m, &self.eng.managers);
        let bad = !running && m.ops.iter().rev().find(|o| o.state != State::Waiting).is_some_and(|o| o.state == State::Failed);
        let good = !running && m.ops.iter().rev().find(|o| o.state != State::Waiting).is_some_and(|o| o.state == State::Done);
        if let Some(o) = m.running() {
            let track = Rect::from_min_size(pos2(rect.left() + 18.0, rect.bottom() - 16.0), vec2(rect.width() - 36.0, 6.0));
            progress(ui, track, o);
        }
        let overall = m.running().map(|o| o.progress.overall()).or(good.then_some(100));
        let rect = if running { rect.with_max_y(rect.bottom() - 20.0) } else { rect };
        let inner = rect.shrink2(vec2(18.0, 7.0)).translate(vec2(0.0, 1.0));
        let mut left = inner.right();
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| if running {
            if waiting > 0 && small(ui, "Cancel all").clicked() { self.eng.cancel(true) }
            if ui.add_enabled_ui(!stopping, |ui| small(ui, "Cancel")).inner.clicked() { self.eng.cancel(false) }
            left = ui.min_rect().left() - GAP;
        });
        let ink = if running { pal::ink() } else if bad { pal::bad() } else { pal::muted() };
        let (first, second) = words.split_once('\n').unwrap_or((&words, ""));
        let mut at = inner.left_center();
        if good { ui.painter().text(at, Align2::LEFT_CENTER, ic::CHECK, icons(15.0), pal::accent()); at.x += 22.0; }
        if let Some(p) = overall { left = ui.painter().text(pos2(left - 4.0, at.y), Align2::RIGHT_CENTER, format!("{p}%"), title(TITLE), pal::ink()).left() - PAD; }
        if !second.is_empty() { fit(ui.painter(), at + vec2(0.0, 9.5), Align2::LEFT_CENTER, second, body(SMALL), pal::muted(), left - at.x); at.y -= 8.5; }
        let r = fit(ui.painter(), at, Align2::LEFT_CENTER, first, if running { strong(BODY) } else { body(BODY) }, if good { pal::ink() } else { ink }, left - at.x);
        let words = overall.filter(|_| running).map_or(words.clone(), |p| format!("{}. {p}% overall", words.replace('\n', ". ")));
        let resp = ui.interact(r, Id::unique("strip"), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
        if r.right() >= left - 2.0 { resp.on_hover_text(&words); }
    }

    fn dialogs(&mut self, ctx: &Context) {
        let Some(d) = &self.dialog else { return };
        let (head, words, yes, no) = match d {
            Dialog::Ask(c) => (c.title.as_str(), c.body.as_str(), c.yes, c.no),
            Dialog::Close { title } => (title.as_str(), "Stopping now can leave the app half installed. Waiting is safer.", "Stop and close", "Keep going"),
        };
        let mut answer = None;
        let fresh = std::mem::take(&mut self.fresh);
        let frame = Frame::new().fill(pal::surface()).stroke(Stroke::new(1.0, pal::line())).corner_radius(SHEET as u8).inner_margin(EDGE);
        let shown = Modal::new(Id::unique("dialog")).frame(frame).backdrop_color(Color32::from_black_alpha(140)).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 90.0).min(400.0));
            ui.label(RichText::new(head).font(title(TITLE)).color(pal::ink()));
            ScrollArea::vertical().max_height((ctx.content_rect().height() - 220.0).max(60.0)).show(ui, |ui| ui.label(text(words)));
            ui.add_space(GAP);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let keep = primary(ui, no);
                if fresh { keep.request_focus() }
                if keep.clicked() { answer = Some(false) }
                if button(ui, yes).clicked() { answer = Some(true) }
            });
        });
        if shown.should_close() && !fresh { answer = answer.or(Some(false)) }
        let Some(yes) = answer else { return };
        let d = self.dialog.take();
        self.focus = Some(list_id());
        match d {
            Some(Dialog::Ask(c)) if yes => self.eng.enqueue(c.verb, c.jobs),
            Some(Dialog::Close { .. }) if yes => self.asks.push(Ask::Close),
            _ => {}
        }
        ctx.request_repaint();
    }

    // ---- Screens --------------------------------------------------------------

    fn page(&mut self, ui: &mut Ui) {
        let tab = self.eng.m.tab;
        let any = !self.eng.managers.all().is_empty();
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            ui.label(RichText::new(["Updates", "Installed", "Find apps", "Activity"][tab]).font(title(DISPLAY)).color(pal::ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let m = &self.eng.m;
                let (ticked, can_ticked, can_all) = (m.ticked(), m.can_update_ticked(), m.can_update_all());
                if tab == ACTIVITY {
                    if m.ops.iter().any(|o| !matches!(o.state, State::Waiting | State::Running)) && button(ui, "Clear finished").clicked() { self.eng.clear_finished() }
                    return;
                }
                if self.eng.managers.winget.is_none() && if any { button(ui, "Get WinGet") } else { primary(ui, "Get WinGet") }.clicked() { get_winget() }
                if tab == UPDATES && any {
                    if ui.add_enabled_ui(can_all, |ui| primary(ui, "Update all")).inner.clicked() { let c = self.eng.ask_update_all(); self.ask(c) }
                    let words = if ticked > 0 { format!("Update selected ({ticked})") } else { "Update selected".into() };
                    if ui.add_enabled_ui(can_ticked, |ui| button(ui, &words)).inner.clicked() { self.eng.update_ticked() }
                }
                if (tab != FIND || !any) && ui.add_enabled_ui(!self.eng.m.refreshing, |ui| button(ui, "Check again")).inner.clicked() { self.eng.check_again() }
            });
        });
        let trouble = match tab { FIND => !self.eng.m.search_problems.is_empty(), ACTIVITY => false, _ => !self.eng.m.problems.is_empty() };
        let status = self.eng.m.status(&self.eng.managers);
        ui.label(if trouble { quiet(status).color(pal::bad()) } else { quiet(status) });

        let rest = ui.available_rect_before_wrap();
        let m = &self.eng.m;
        let chosen = m.selected_row().is_some();
        // A short panel until there is something to read, then room for it, most of all in a small window.
        let reads = tab == ACTIVITY || m.chosen().is_some_and(|p| m.asking.as_ref() == Some(&p.key()) || m.details.contains_key(&p.key()));
        let tall = if !chosen { 0.0 } else if reads { (rest.height() * if rest.height() < 300.0 { 0.66 } else { 0.5 }).min(280.0) } else { 94.0 };
        if tall != self.tall { self.tall = tall; self.reveal = true } // keep the chosen row in view as the room for it changes
        self.list(ui, rest.with_max_y(rest.bottom() - tall));
        if chosen { self.details(ui, rest.with_min_y(rest.bottom() - tall)) }
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect) {
        let tab = self.eng.m.tab;
        let wide = rect.width() - SCROLL_LANE;
        // One list of positions, shared by the headings and every row.
        let lead = if tab == UPDATES { TICK } else { 0.0 };
        let at: &[f32] = if wide < 540.0 { &[0.0, 0.52, 0.76] } else { &[0.0, 0.46, 0.65, 0.86] };
        let x = |i: usize| rect.left() + if i == 0 { lead } else { wide * at.get(i).copied().unwrap_or(1.0) };
        let names = match tab {
            UPDATES => ["App", "You have", "New version", "From"], INSTALLED => ["App", "Version", "Update", "From"],
            FIND => ["App", "Version", "On this laptop", "From"], _ => ["App", "Job", "Result", "From"],
        };
        let head = rect.with_max_y(rect.top() + 28.0);
        for i in 0..at.len() {
            let left = x(i) + if i > 0 { 0.0 } else if lead == 0.0 { GAP } else { 4.0 }; // in line with the names below
            let words = fit(ui.painter(), pos2(left, head.center().y), Align2::LEFT_CENTER, names[i], body(SMALL), pal::muted(), x(i + 1) - x(i) - 18.0);
            let (col, down) = self.eng.m.sort;
            if tab != ACTIVITY {
                let r = ui.interact(Rect::from_min_max(pos2(x(i), head.top()), pos2(x(i + 1) - GAP, head.bottom() - 2.0)), Id::unique(("head", i)), Sense::click());
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Sort by {}", names[i])));
                if (col, down) != (0, false) && col == i { sorted(ui.painter(), pos2(words.right() + 9.0, head.center().y), down) }
                if focus_ring(r).clicked() { self.eng.sort_by(i) }
            }
        }
        ui.painter().hline(rect.left()..=rect.left() + wide, head.bottom() - 0.5, Stroke::new(1.0, pal::line()));

        let area = rect.with_min_y(head.bottom());
        let count = self.eng.m.view.len();
        let picked = self.eng.m.selected_row();
        let focus = ui.interact(area, list_id(), Sense::FOCUSABLE);
        focus.widget_info(|| WidgetInfo::labeled(Role::ListBox, true, self.spoken(picked)));
        if focus.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(list_id(), EventFilter { vertical_arrows: true, ..Default::default() }));
            self.keys(ui, picked, (area.height() / ROW) as usize);
        }
        if count == 0 {
            let g = ui.painter().layout(self.eng.m.empty_text(&self.eng.managers).into(), body(BODY), pal::muted(), wide - 40.0);
            ui.painter().galley(pos2(area.center().x - g.size().x / 2.0, area.top() + (area.height() * 0.38 - g.size().y / 2.0).max(8.0)), g, pal::muted());
            return;
        }
        let picked = self.eng.m.selected_row(); // the keys may just have moved it
        let (mut chose, mut ticked, mut open) = (None, None, false);
        let mut c = ui.new_child(UiBuilder::new().max_rect(area).id_salt("rows"));
        c.set_clip_rect(area.expand2(vec2(3.0, 0.0)).intersect(ui.clip_rect()));
        c.spacing_mut().item_spacing.y = 0.0;
        let reveal = std::mem::take(&mut self.reveal);
        // Without a minimum of 0, egui makes short lists 64 points tall and the last row falls below what can be seen.
        ScrollArea::vertical().id_salt(("rows", tab)).min_scrolled_height(0.0).auto_shrink([false, false]).show_rows(&mut c, ROW, count, |ui, range| {
            let top = ui.max_rect().top() - range.start as f32 * ROW;
            let row_at = |r: usize| Rect::from_min_size(pos2(rect.left(), top + r as f32 * ROW), vec2(wide, ROW));
            if let (true, Some(r)) = (reveal, picked) { ui.scroll_to_rect(row_at(r), None) }
            let m = &self.eng.m;
            for row in range {
                let r = row_at(row);
                let resp = ui.interact(r, ui.scope_id().with(row), Sense::CLICK);
                let on = picked == Some(row);
                let p = ui.painter().clone();
                if on { p.rect_filled(r, ROUND, pal::pick()); }
                else {
                    if resp.hovered() { p.rect_filled(r, ROUND, pal::surface()); }
                    p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal::hair()));
                }
                if on && focus.has_focus() { p.rect_stroke(r.shrink(1.0), ROUND, Stroke::new(2.0, pal::accent()), StrokeKind::Inside); }
                let (ink, soft) = if on { (pal::on_pick(), pal::on_pick()) } else { (pal::ink(), pal::muted()) };
                let key = m.row_key(row).unwrap_or_default();
                let busy = m.active_op(&key).is_some();
                if tab == UPDATES {
                    let b = Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), Vec2::splat(17.0));
                    if m.checked.contains(&key) {
                        p.rect_filled(b, 4.0, pal::fill());
                        p.text(b.center(), Align2::CENTER_CENTER, ic::CHECK, icons(13.0), pal::on_fill());
                    } else if !busy { p.rect(b, 4.0, pal::bg(), Stroke::new(1.0, soft), StrokeKind::Inside); }
                }
                let name = m.cell(row, 0);
                let id = m.row_pkg(row).map(|p| p.id.clone()).unwrap_or_default();
                let (left, room) = (x(0) + if lead == 0.0 { GAP } else { 4.0 }, x(1) - x(0) - 2.0 * GAP);
                fit(&p, pos2(left, r.center().y - 8.5), Align2::LEFT_CENTER, &name, strong(BODY), ink, room);
                fit(&p, pos2(left, r.center().y + 9.0), Align2::LEFT_CENTER, id, body(SMALL), soft, room);
                let failed = tab == ACTIVITY && m.ops[m.view[row]].state == State::Failed;
                for i in 1..at.len() {
                    let ink = if i != 2 || on { soft } else if failed { pal::bad() } else if tab < FIND && !busy { pal::accent() } else { soft };
                    fit(&p, pos2(x(i), r.center().y), Align2::LEFT_CENTER, m.cell(row, i), if i == 2 { strong(BODY) } else { body(BODY) }, ink, x(i + 1) - x(i) - GAP);
                }
                if resp.clicked() {
                    let tick = tab == UPDATES && resp.interact_pointer_pos().is_some_and(|q| q.x < r.left() + TICK);
                    if tick { ticked = Some(row) } else { chose = Some(row) }
                }
                open |= resp.double_clicked();
            }
        });
        if let Some(r) = chose.or(ticked) { self.focus = Some(list_id()); if chose.is_some() { self.eng.select(Some(r)); self.reveal = true } }
        if let Some(r) = ticked { self.eng.toggle(r) }
        if open && ticked.is_none() { self.eng.about() }
    }

    /// What a screen reader says for the list: where you are and what's there.
    fn spoken(&self, row: Option<usize>) -> String {
        let m = &self.eng.m;
        let Some(r) = row else { return format!("{}. {} in the list. Use the arrow keys.", m.status(&self.eng.managers).trim_end_matches('.'), m.view.len()) };
        let ticked = m.tab == UPDATES && m.row_key(r).is_some_and(|k| m.checked.contains(&k));
        let cells: Vec<String> = (0..4).map(|c| m.cell(r, c)).filter(|c| !c.is_empty()).collect();
        format!("{}{}, {} of {}", cells.join(", "), if ticked { ", selected for update" } else { "" }, r + 1, m.view.len())
    }

    fn keys(&mut self, ui: &mut Ui, now: Option<usize>, page: usize) {
        let count = self.eng.m.view.len();
        if count == 0 { return }
        let hit = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let last = count - 1;
        let to = if hit(Key::ArrowDown) { Some(now.map_or(0, |r| (r + 1).min(last))) } else if hit(Key::ArrowUp) { Some(now.map_or(0, |r| r.saturating_sub(1))) }
            else if hit(Key::PageDown) { Some((now.unwrap_or(0) + page.max(1)).min(last)) } else if hit(Key::PageUp) { Some(now.unwrap_or(0).saturating_sub(page.max(1))) }
            else if hit(Key::Home) { Some(0) } else if hit(Key::End) { Some(last) } else { None };
        if hit(Key::Enter) { self.eng.about() }
        if hit(Key::Delete) { let c = self.eng.ask_uninstall(); self.ask(c) }
        let space = hit(Key::Space);
        // Typing letters jumps to the app that starts with them.
        let letters: String = ui.input(|i| i.events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.as_str()) } else { None }).collect());
        let going = self.typed.1.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        let mut jump = None;
        if !letters.trim().is_empty() || going && !letters.is_empty() {
            if !going { self.typed.0.clear() }
            self.typed = (std::mem::take(&mut self.typed.0) + &letters.to_lowercase(), Some(Instant::now()));
            let from = now.unwrap_or(0) + (now.is_some() && self.typed.0.chars().count() == 1) as usize;
            jump = (0..count).map(|i| (from + i) % count).find(|&r| self.eng.m.cell(r, 0).to_lowercase().starts_with(&self.typed.0));
        } else if space { if let Some(r) = now { self.eng.toggle(r) } }
        if let Some(r) = to.or(jump) { self.eng.select(Some(r)); self.reveal = true }
    }

    fn details(&mut self, ui: &mut Ui, rect: Rect) {
        let m = &self.eng.m;
        let Some(p) = m.chosen() else { return };
        let key = p.key();
        let op = m.chosen_op();
        let can = m.allowed();
        let (head, meta, words, growing) = if let Some(o) = op {
            let meta = match o.state {
                State::Running => format!("{}. {}% overall.", o.progress.words(), o.progress.overall()),
                State::Done => format!("{} successfully. {}", state_word(o), o.note).trim_end().into(),
                State::Failed | State::Cancelled => o.note.clone(), _ => state_word(o),
            };
            (format!("{} {}", verb(o.verb), p.name), meta, if o.log.is_empty() { "No log yet." } else { o.log.as_str() }, o.state == State::Running)
        } else {
            let meta = match m.have(&key) {
                Some(h) if !h.available.is_empty() => format!("{} installed, {} available. ID: {}", h.version, h.available, p.id),
                Some(h) => format!("{} installed. ID: {}", h.version, p.id),
                None => format!("Version {}. ID: {}", p.version, p.id),
            };
            let words = if m.asking.as_deref() == Some(&key) { "Looking up this app" } else { m.details.get(&key).map_or("", String::as_str) };
            (p.name.clone(), meta, words, false)
        };
        let (state, asking, failed) = (op.map(|o| o.state), m.asking.is_some(), op.is_some_and(|o| o.state == State::Failed));
        let known = !words.is_empty();
        let id = m.selected[m.tab].clone();

        let card = Rect::from_min_max(rect.min + vec2(0.0, GAP), rect.max - vec2(0.0, PAD - 4.0));
        ui.painter().rect(card, ROUND_CARD, pal::surface(), Stroke::new(1.0, pal::hair()), StrokeKind::Inside);
        #[derive(Clone, Copy)]
        enum Do { About, Remove, Main, Copy, Retry, Skip, Shut }
        let mut act = None;
        ui.scope_builder(UiBuilder::new().max_rect(card.shrink2(vec2(PAD, 10.0))).id_salt("details"), |ui| {
            ui.set_clip_rect(card.shrink(1.0).intersect(ui.clip_rect()));
            let row = ui.available_rect_before_wrap().with_max_y(ui.cursor().top() + TALL);
            let mut left = row.right();
            ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
                if icon_button(ui, ic::CLOSE, "Close details").clicked() { act = Some(Do::Shut) }
                if let Some(s) = state {
                    if matches!(s, State::Failed | State::Cancelled) && primary(ui, "Try again").clicked() { act = Some(Do::Retry) }
                    if s == State::Waiting && button(ui, "Don't run").clicked() { act = Some(Do::Skip) }
                    let fresh = self.copied.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                    if fresh { ui.ctx().request_repaint_after(Duration::from_secs(1)) }
                    if button(ui, if fresh { "Copied" } else { "Copy log" }).clicked() { act = Some(Do::Copy) }
                } else {
                    if can.update || can.install {
                        let words = if can.update { "Update" } else { "Install" };
                        // Update all already has the filled button on that screen.
                        if ui.add_enabled_ui(can.enabled, |ui| if self.eng.m.tab == UPDATES { button(ui, words) } else { primary(ui, words) }).inner.clicked() { act = Some(Do::Main) }
                    }
                    if can.uninstall && ui.add_enabled_ui(can.enabled, |ui| button(ui, "Uninstall")).inner.clicked() { act = Some(Do::Remove) }
                    if !known && ui.add_enabled_ui(!asking, |ui| button(ui, "About this app")).inner.clicked() { act = Some(Do::About) }
                }
                left = ui.min_rect().left() - GAP;
            });
            fit(ui.painter(), row.left_center(), Align2::LEFT_CENTER, &head, title(LARGE), pal::ink(), left - row.left());
            ui.add_space(2.0);
            ui.label(if failed { text(&meta).color(pal::bad()) } else { quiet(&meta) });
            if let Some(o) = self.eng.m.chosen_op().filter(|o| o.state != State::Waiting && o.started.is_some()) {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                progress(ui, r, o);
            }
            if !known { return }
            ui.add_space(4.0);
            let area = ui.available_rect_before_wrap();
            let read = ui.interact(area, Id::unique("reading"), Sense::FOCUSABLE);
            read.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
            let mut by = 0.0;
            if read.has_focus() {
                ui.memory_mut(|m| m.set_focus_lock_filter(read.id, EventFilter { vertical_arrows: true, ..Default::default() }));
                by = ui.input(|i| (i.key_pressed(Key::ArrowUp) as i32 - i.key_pressed(Key::ArrowDown) as i32) as f32 * 36.0
                    + (i.key_pressed(Key::PageUp) as i32 - i.key_pressed(Key::PageDown) as i32) as f32 * area.height());
                ui.painter().rect_stroke(area.expand(4.0), ROUND, Stroke::new(2.0, pal::accent()), StrokeKind::Inside);
            }
            ScrollArea::vertical().id_salt(("text", id)).min_scrolled_height(0.0).auto_shrink([false, false]).stick_to_bottom(growing).show(ui, |ui| {
                if by != 0.0 { ui.scroll_with_delta(vec2(0.0, by)) }
                ui.spacing_mut().item_spacing.y = 1.0;
                // Line by line, so a growing log only lays out what's new.
                for l in words.lines() { ui.add(Label::new(text(if l.is_empty() { " " } else { l })).wrap().selectable(true)); }
            });
        });
        match act {
            Some(Do::About) => self.eng.about(),
            Some(Do::Remove) => { let c = self.eng.ask_uninstall(); self.ask(c) }
            Some(Do::Main) => self.eng.main_action(),
            Some(Do::Copy) => if let Some(t) = self.eng.log_text() { self.asks.push(Ask::Copy(t)); self.copied = Some(Instant::now()) },
            Some(Do::Retry) => self.eng.retry(),
            Some(Do::Skip) => self.eng.skip(),
            Some(Do::Shut) => { self.eng.select(None); self.focus = Some(list_id()) }
            None => {}
        }
        if act.is_some() { ui.ctx().request_repaint() }
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Settings").font(title(DISPLAY)).color(pal::ink()));
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(560.0f32.min(ui.available_width()));
            card(ui, PAD, |ui| {
                ui.label(label("Theme"));
                if segment(ui, &mut self.look, &[(Look::System, "Same as Windows"), (Look::Light, "Light"), (Look::Dark, "Dark")]) {
                    self.look.save();
                    self.asks.push(Ask::Theme);
                }
            });
            card(ui, PAD, |ui| {
                ui.label(label("Where apps come from"));
                ui.label(quiet("Satchel uses the package managers already on this laptop."));
                let found = self.eng.managers.all();
                for (m, what) in [(Mgr::Winget, "Microsoft's own, with the widest choice"), (Mgr::Scoop, "Small tools, kept in your user folder"), (Mgr::Choco, "Asks for permission before each change")] {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let on = found.contains(&m);
                    let word = if on { "In use" } else { "Not installed" };
                    let p = ui.painter();
                    p.hline(r.x_range(), r.top() - 4.0, Stroke::new(1.0, pal::hair()));
                    p.text(pos2(r.left(), r.center().y - 8.5), Align2::LEFT_CENTER, m.label(), strong(BODY), pal::ink());
                    p.text(pos2(r.left(), r.center().y + 9.0), Align2::LEFT_CENTER, what, body(SMALL), pal::muted());
                    let said = p.text(r.right_center(), Align2::RIGHT_CENTER, word, strong(BODY), if on { pal::accent() } else { pal::muted() });
                    if on { p.text(said.left_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, ic::CHECK, icons(14.0), pal::accent()); }
                    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}, {word}", m.label())));
                }
                if self.eng.managers.winget.is_none() && button(ui, "Get WinGet").clicked() { get_winget() }
            });
            ui.label(quiet(format!("Satchel {}", env!("CARGO_PKG_VERSION"))));
        });
    }
}

fn get_winget() {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let null = std::ptr::null();
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide("ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1").as_ptr(), null, null, SW_SHOWNORMAL); }
}

/// A job's bar. It stops where a failed or cancelled job stopped.
fn progress(ui: &Ui, r: Rect, o: &Op) {
    let (at, of) = o.progress.place();
    // The part being worked on: to the end of this step, or of everything when an earlier round already got past that.
    let busy = (o.state == State::Running && o.progress.part.is_none()).then(|| {
        let (so_far, end) = (o.progress.overall() as f32, at as f32 * 100.0 / of as f32);
        Rangef::new(so_far, if end > so_far + 5.0 { end } else { 100.0 })
    });
    let ink = match o.state { State::Failed => pal::bad(), State::Cancelled => pal::muted(), _ => pal::accent() };
    meter(ui, r, o.progress.overall(), busy, ink);
}

/// A button that fits the job strip.
fn small(ui: &mut Ui, words: &str) -> Response { button_icon(ui, "", words, vec2(0.0, 28.0)) }

/// The satchel from the program's icon.
fn logo(p: &Painter, c: Pos2) {
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(c + vec2(x0, y0), c + vec2(x1, y1));
    p.rect_stroke(r(-4.0, -9.0, 4.0, 0.0), 3.0, Stroke::new(2.0, pal::muted()), StrokeKind::Inside);
    p.rect_filled(r(-8.0, -4.0, 8.0, 8.0), 2.0, mix(pal::fill(), Color32::BLACK, 0.35));
    p.rect_filled(r(-9.0, -5.0, 9.0, 2.0), 2.5, pal::fill());
    p.rect_filled(r(-1.5, 0.0, 1.5, 4.0), 1.0, Color32::from_rgb(0xF5, 0x9E, 0x1E));
}

/// An arrow coming down into a tray: something new is ready.
fn arrow(p: &Painter, c: Pos2, ink: Color32) {
    let s = Stroke::new(1.5, ink);
    p.line_segment([c + vec2(0.0, -6.5), c + vec2(0.0, 2.5)], s);
    p.line(vec![c + vec2(-3.5, -1.0), c + vec2(0.0, 2.5), c + vec2(3.5, -1.0)], s);
    p.line(vec![c + vec2(-6.0, 2.5), c + vec2(-6.0, 6.0), c + vec2(6.0, 6.0), c + vec2(6.0, 2.5)], s);
}

fn sorted(p: &Painter, c: Pos2, down: bool) {
    let d = if down { 2.0 } else { -2.0 };
    p.line(vec![c + vec2(-3.0, -d), c + vec2(0.0, d), c + vec2(3.0, -d)], Stroke::new(1.5, pal::muted()));
}
