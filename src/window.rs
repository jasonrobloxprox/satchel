//! The window: winit for input, egui for layout, our rasteriser and GDI for pixels.
use crate::{app::App, clip, raster::Raster, theme};
use egui_winit::accesskit_winit;
use satchel_core::{engine::{data_file, Engine}, managers::Managers, wide};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SystemParametersInfoW,
    SPI_GETCLIENTAREAANIMATION, SPI_GETWORKAREA, SW_RESTORE};
use winit::{
    application::ApplicationHandler, dpi::{LogicalSize, PhysicalPosition, PhysicalSize}, event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy}, keyboard::{KeyCode, PhysicalKey},
    platform::windows::{IconExtWindows, WindowAttributesExtWindows},
    raw_window_handle::{HasWindowHandle, RawWindowHandle}, window::{CursorIcon, Icon, ResizeDirection, UserAttentionType, Window, WindowId},
};

const SIZE: (f64, f64) = (980.0, 640.0);
const LEAST: (f64, f64) = (600.0, 400.0);
/// Class name shared with the older version, so only one of them opens at a time.
const CLASS: &str = "SatchelWindow";

/// What the screens ask of the window.
pub enum Ask { Drag, Minimize, Maximize, Close, Theme, Copy(String) }

/// Things that can wake the window from another thread.
enum Wake { Paint(Duration), Work, Access(accesskit_winit::Event) }
impl From<accesskit_winit::Event> for Wake { fn from(e: accesskit_winit::Event) -> Self { Wake::Access(e) } }

#[derive(Clone, Copy, PartialEq)]
pub enum Look { System, Light, Dark }
impl Look {
    pub fn load() -> Look {
        match data_file("theme.txt").and_then(|f| std::fs::read_to_string(f).ok()).as_deref() { Some("light") => Look::Light, Some("system") => Look::System, _ => Look::Dark }
    }
    pub fn save(self) {
        if let Some(f) = data_file("theme.txt") { let _ = std::fs::write(f, match self { Look::System => "system", Look::Light => "light", Look::Dark => "dark" }); }
    }
}

struct Open {
    window: Window, hwnd: HWND, input: egui_winit::State, ctx: egui::Context, raster: Raster, app: App,
    edge: Option<ResizeDirection>, last: Instant, system_dark: bool,
}

struct Runner { proxy: EventLoopProxy<Wake>, wake: Option<Instant>, open: Option<Open> }

pub fn run() {
    unsafe {
        CreateMutexW(std::ptr::null(), 0, wide("Satchel.SingleInstance").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let h = FindWindowW(wide(CLASS).as_ptr(), std::ptr::null());
            if !h.is_null() { if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); } SetForegroundWindow(h); }
            return;
        }
    }
    let Ok(el) = EventLoop::<Wake>::with_user_event().build() else { return };
    let proxy = el.create_proxy();
    let _ = el.run_app(&mut Runner { proxy, wake: None, open: None });
}

fn present(dc: HDC, r: &Raster) {
    if r.px.is_empty() { return }
    unsafe {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: r.w as i32, biHeight: -(r.h as i32), // top row first
            biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
        SetDIBitsToDevice(dc, 0, 0, r.w as u32, r.h as u32, 0, 0, 0, r.h as u32, r.px.as_ptr().cast(), &info, DIB_RGB_COLORS);
    }
}

impl Open {
    /// Follows the choice in Settings, or Windows, and always the person's high-contrast colours.
    fn recolour(&mut self) -> bool {
        let dark = match self.app.look { Look::System => self.system_dark, l => l == Look::Dark };
        let changed = theme::pal::set(dark);
        if changed { theme::apply(&self.ctx); still(&self.ctx) }
        changed
    }
}

/// No movement for people who have turned animations off in Windows.
fn still(ctx: &egui::Context) {
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut _ as _, 0); }
    if on == 0 { ctx.all_styles_mut(|s| s.animation_time = 0.0) }
}

impl Runner {
    fn wake_at(&mut self, t: Instant) { self.wake = Some(self.wake.map_or(t, |w| w.min(t))) }

    fn draw(&mut self, el: &ActiveEventLoop) {
        let Some(o) = &mut self.open else { return };
        let size = o.window.inner_size();
        if size.width == 0 || size.height == 0 { return } // minimised
        o.last = Instant::now();
        let raw = o.input.take_egui_input(&o.window);
        let mut out = o.ctx.run_ui(raw, |ui| o.app.ui(ui));
        for c in &out.platform_output.commands { if let egui::OutputCommand::CopyText(t) = c { clip::copy(o.hwnd, t) } }
        o.input.handle_platform_output(&o.window, out.platform_output);
        let prims = o.ctx.tessellate(out.shapes, out.pixels_per_point);
        o.raster.resize(size.width as usize, size.height as usize);
        let c = theme::pal::deep();
        o.raster.paint(&prims, &out.textures_delta, out.pixels_per_point, 0xFF00_0000 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32);
        out.textures_delta.clear(); // taken by the rasteriser
        unsafe { let dc = GetDC(o.hwnd); present(dc, &o.raster); ReleaseDC(o.hwnd, dc); }
        let asks = std::mem::take(&mut o.app.asks);
        for ask in asks {
            match ask {
                Ask::Drag => drop(o.window.drag_window()),
                Ask::Minimize => o.window.set_minimized(true),
                Ask::Maximize => o.window.set_maximized(!o.window.is_maximized()),
                Ask::Theme => { if o.recolour() { o.ctx.request_repaint() } }
                Ask::Copy(t) => clip::copy(o.hwnd, &t),
                Ask::Close => { o.window.set_visible(false); o.app.eng.stop(); return el.exit() }
            }
        }
    }
}

impl ApplicationHandler<Wake> for Runner {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.open.is_some() { return }
        let mut work: RECT = unsafe { std::mem::zeroed() };
        unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0); }
        let icon = Icon::from_resource(1, None).ok();
        let attrs = Window::default_attributes().with_title("Satchel").with_inner_size(LogicalSize::new(SIZE.0, SIZE.1)).with_window_icon(icon.clone())
            .with_taskbar_icon(icon).with_class_name(CLASS).with_decorations(false).with_undecorated_shadow(true).with_visible(false);
        let window = el.create_window(attrs).expect("window");
        let hwnd = match window.window_handle().expect("handle").as_raw() { RawWindowHandle::Win32(h) => h.hwnd.get() as HWND, _ => unreachable!() };
        // Never larger than the room beside the taskbar, which matters on small screens.
        let (rw, rh) = (work.right - work.left, work.bottom - work.top);
        let full: PhysicalSize<i32> = LogicalSize::new(SIZE.0, SIZE.1).to_physical(window.scale_factor());
        let least: PhysicalSize<i32> = LogicalSize::new(LEAST.0, LEAST.1).to_physical(window.scale_factor());
        let (w, h) = (full.width.min(rw), full.height.min(rh));
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
        window.set_min_inner_size(Some(PhysicalSize::new(least.width.min(rw), least.height.min(rh))));
        window.set_outer_position(PhysicalPosition::new(work.left + (rw - w) / 2, work.top + (rh - h) / 2));

        let ctx = egui::Context::default();
        let system_dark = window.theme() == Some(winit::window::Theme::Dark);
        let look = Look::load();
        theme::pal::set(if look == Look::System { system_dark } else { look == Look::Dark });
        theme::install(&ctx);
        still(&ctx);
        let proxy = self.proxy.clone();
        ctx.set_request_repaint_callback(move |i| { let _ = proxy.send_event(Wake::Paint(i.delay)); });
        let mut input = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, None);
        input.init_accesskit(el, &window, self.proxy.clone());
        let proxy = self.proxy.clone();
        let eng = Engine::start(Managers::detect(), Arc::new(move || { let _ = proxy.send_event(Wake::Work); }));
        let app = App::new(eng, look);
        self.open = Some(Open { window, hwnd, input, ctx, raster: Raster::default(), app, edge: None, last: Instant::now(), system_dark });
        // Painted before it's shown, so it never flashes white.
        self.draw(el);
        self.open.as_ref().unwrap().window.set_visible(true);
        self.wake_at(Instant::now() + Duration::from_millis(50));
    }

    fn user_event(&mut self, _: &ActiveEventLoop, e: Wake) {
        match e {
            Wake::Paint(delay) => if let Some(t) = Instant::now().checked_add(delay) { self.wake_at(t) },
            // Collected at once, even while minimised, so the queue keeps moving; drawn at most a few times a second.
            Wake::Work => {
                let Some(o) = &mut self.open else { return };
                if !o.app.eng.poll() { return }
                if std::mem::take(&mut o.app.eng.attention) && !o.window.has_focus() { o.window.request_user_attention(Some(UserAttentionType::Critical)) }
                let t = o.last + Duration::from_millis(200);
                self.wake_at(t);
            }
            Wake::Access(e) => {
                let Some(o) = &mut self.open else { return };
                match e.window_event {
                    accesskit_winit::WindowEvent::InitialTreeRequested => o.ctx.enable_accesskit(),
                    accesskit_winit::WindowEvent::ActionRequested(r) => o.input.on_accesskit_action_request(r),
                    accesskit_winit::WindowEvent::AccessibilityDeactivated => o.ctx.disable_accesskit(),
                }
                self.wake_at(Instant::now());
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // At most ~80 frames a second, however fast the mouse reports; none at all when nothing changes.
        let due = self.wake.map(|w| w.max(self.open.as_ref().map_or(w, |o| o.last + Duration::from_millis(12))));
        if due.is_some_and(|d| d <= Instant::now()) { self.wake = None; self.draw(el) }
        el.set_control_flow(match (self.wake, due) {
            (Some(_), Some(d)) if d > Instant::now() => ControlFlow::WaitUntil(d),
            (Some(w), _) => ControlFlow::WaitUntil(w),
            _ => ControlFlow::Wait,
        });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let Some(o) = &mut self.open else { return };
        match &e {
            WindowEvent::CloseRequested => { o.app.close(); return self.wake_at(Instant::now()) }
            WindowEvent::RedrawRequested => {
                // Uncovered by another window: the last picture is still right.
                unsafe { let mut ps = std::mem::zeroed(); let dc = BeginPaint(o.hwnd, &mut ps); present(dc, &o.raster); EndPaint(o.hwnd, &ps); }
                return;
            }
            // Without the system's frame, the edges have to be made draggable here.
            WindowEvent::CursorMoved { position: p, .. } => {
                let (s, b) = (o.window.inner_size(), 5.0 * o.window.scale_factor());
                let (l, r, t, d) = (p.x < b, p.x > s.width as f64 - b, p.y < b, p.y > s.height as f64 - b);
                use ResizeDirection::*;
                let edge = match (l, r, t, d) {
                    _ if o.window.is_maximized() => None,
                    (true, _, true, _) => Some(NorthWest),
                    (_, true, true, _) => Some(NorthEast),
                    (true, _, _, true) => Some(SouthWest),
                    (_, true, _, true) => Some(SouthEast),
                    (true, ..) => Some(West),
                    (_, true, ..) => Some(East),
                    (_, _, true, _) => Some(North),
                    (_, _, _, true) => Some(South),
                    _ => None,
                };
                if edge != o.edge { o.window.set_cursor(edge.map_or(CursorIcon::Default, CursorIcon::from)); o.edge = edge }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                if let Some(d) = o.edge { let _ = o.window.drag_resize_window(d); return }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && event.physical_key == PhysicalKey::Code(KeyCode::KeyV) => {
                if unsafe { GetKeyState(VK_CONTROL as i32) } < 0 { o.input.set_clipboard_text(clip::read(o.hwnd)) }
            }
            WindowEvent::ThemeChanged(t) => { o.system_dark = *t == winit::window::Theme::Dark; o.recolour(); }
            // High contrast can be switched on while another window is in front.
            WindowEvent::Focused(true) => { o.recolour(); }
            _ => {}
        }
        let resized = matches!(e, WindowEvent::Resized(_));
        if o.input.on_window_event(&o.window, &e).repaint || resized || matches!(e, WindowEvent::ThemeChanged(_) | WindowEvent::Focused(_)) { self.wake_at(Instant::now()) }
        if resized { self.draw(el) } // keep up while the edge is being dragged
    }
}

