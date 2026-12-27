// Noir: our UI, Servo loads the websites.
use std::{cell::{Cell, RefCell}, rc::Rc};
use euclid::{default::{Point2D, Rect, Size2D}, Scale};
use servo::*;
use url::Url;
use winit::{application::ApplicationHandler, dpi::PhysicalSize, event::{ElementState, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle}, window::Window};

const HOME: &str = "data:text/html,<body style='background:%23000;color:%23eee;font:20px sans-serif;text-align:center;padding-top:30vh'><h1>Noir</h1>Private. Black and white. No AI.";

#[derive(Clone)]
struct Waker(EventLoopProxy<()>);
impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) { let _ = self.0.send_event(()); }
}

struct Tab { view: WebView, context: Rc<OffscreenRenderingContext> }

struct Noir {
    window: Window,
    servo: Servo,
    screen: Rc<WindowRenderingContext>,
    ui: RefCell<Option<WebView>>,
    tabs: RefCell<Vec<Tab>>,
    cur: Cell<usize>,
    queue: RefCell<Vec<Url>>,
    dirty: Cell<bool>,
    mouse: Cell<(f32, f32)>,
    in_page: Cell<bool>,
    mods: Cell<Modifiers>,
}

impl WebViewDelegate for Noir {
    fn notify_new_frame_ready(&self, _: WebView) { self.window.request_redraw(); }
    fn notify_url_changed(&self, _: WebView, _: Url) { self.dirty.set(true); }
    fn notify_page_title_changed(&self, _: WebView, _: Option<String>) { self.dirty.set(true); }
    fn request_navigation(&self, view: WebView, request: NavigationRequest) {
        // Only the Noir UI may send commands; websites cannot
        let from_ui = self.ui.borrow().as_ref().map_or(false, |u| u.id() == view.id());
        if request.url.host_str() == Some("noir.invalid") {
            if from_ui { self.queue.borrow_mut().push(request.url.clone()); }
            request.deny();
        } else {
            request.allow();
        }
    }
}

impl Noir {
    fn scale(&self) -> f32 { self.window.scale_factor() as f32 }
    fn side(&self) -> u32 { (230.0 * self.scale()) as u32 }
    fn top(&self) -> u32 { (56.0 * self.scale()) as u32 }
    fn page_size(&self) -> PhysicalSize<u32> {
        let s = self.window.inner_size();
        PhysicalSize::new(s.width.saturating_sub(self.side()).max(1), s.height.saturating_sub(self.top()).max(1))
    }

    fn new_tab(self: &Rc<Self>) {
        let context = Rc::new(self.screen.offscreen_context(self.page_size()));
        let view = WebViewBuilder::new(&self.servo, context.clone())
            .url(Url::parse(HOME).unwrap())
            .hidpi_scale_factor(Scale::new(self.scale()))
            .delegate(self.clone())
            .build();
        self.tabs.borrow_mut().push(Tab { view, context });
        self.select(self.tabs.borrow().len() - 1);
    }

    fn select(&self, i: usize) {
        let tabs = self.tabs.borrow();
        let i = i.min(tabs.len() - 1);
        self.cur.set(i);
        for (n, t) in tabs.iter().enumerate() {
            if n == i { t.view.show(); t.view.resize(self.page_size()); } else { t.view.hide(); }
        }
        self.dirty.set(true);
        self.window.request_redraw();
    }

    fn page(&self) -> WebView { self.tabs.borrow()[self.cur.get()].view.clone() }

    fn command(self: &Rc<Self>, url: Url) {
        let q = url.query_pairs().find(|(k, _)| k == "q").map(|(_, v)| v.into_owned()).unwrap_or_default();
        let n: usize = q.parse().unwrap_or(0);
        match url.path() {
            "/new" => self.new_tab(),
            "/tab" => self.select(n),
            "/close" => {
                if n < self.tabs.borrow().len() {
                    let cur = self.cur.get();
                    self.tabs.borrow_mut().remove(n);
                    if self.tabs.borrow().is_empty() { self.new_tab(); }
                    else { self.select(if n < cur { cur - 1 } else { cur }); }
                }
            }
            "/back" => { self.page().go_back(1); }
            "/fwd" => { self.page().go_forward(1); }
            "/reload" => self.page().reload(),
            "/go" if !q.trim().is_empty() => {
                let q = q.trim();
                let target = if q.contains("://") { Url::parse(q) }
                    else if q.contains('.') && !q.contains(' ') { Url::parse(&format!("https://{q}")) }
                    else { Url::parse_with_params("https://www.google.com/search", &[("q", q)]) };
                if let Ok(u) = target { self.page().load(u); }
            }
            _ => self.dirty.set(true),
        }
    }

    fn refresh(&self) {
        if !self.dirty.replace(false) { return; }
        let titles: Vec<String> = self.tabs.borrow().iter()
            .map(|t| t.view.page_title().filter(|s| !s.is_empty()).unwrap_or_else(|| "New tab".into())).collect();
        let url = self.page().url().map(|u| u.to_string()).filter(|u| !u.starts_with("data:")).unwrap_or_default();
        let state = serde_json::json!({ "tabs": titles, "cur": self.cur.get(), "url": url });
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.evaluate_javascript(format!("window.render && render({state})"), |_| {});
        }
    }

    fn draw(&self) {
        let Some(ui) = self.ui.borrow().clone() else { return };
        let _ = self.screen.make_current();
        self.screen.prepare_for_rendering();
        ui.paint();
        let context = self.tabs.borrow()[self.cur.get()].context.clone();
        let _ = context.make_current();
        self.page().paint();
        let _ = self.screen.make_current();
        self.screen.prepare_for_rendering();
        if let Some(blit) = context.render_to_parent_callback() {
            let s = self.page_size();
            // OpenGL counts from the bottom, so the page starts at y = 0
            blit(&self.screen.glow_gl_api(), Rect::new(Point2D::new(self.side() as i32, 0), Size2D::new(s.width as i32, s.height as i32)));
        }
        self.screen.present();
    }

    // The webview under the mouse (or last clicked, for typing), plus local coordinates
    fn target(&self) -> (WebView, DevicePoint) {
        let (x, y) = self.mouse.get();
        let (side, top) = (self.side() as f32, self.top() as f32);
        if x >= side && y >= top { (self.page(), DevicePoint::new(x - side, y - top)) }
        else { (self.ui.borrow().clone().unwrap(), DevicePoint::new(x, y)) }
    }

    fn event(&self, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                if let Some(ui) = self.ui.borrow().as_ref() { ui.resize(size); }
                self.select(self.cur.get());
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse.set((position.x as f32, position.y as f32));
                let (view, p) = self.target();
                view.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(p.into())));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    winit::event::MouseButton::Left => MouseButton::Primary,
                    winit::event::MouseButton::Right => MouseButton::Secondary,
                    winit::event::MouseButton::Middle => MouseButton::Auxiliary,
                    _ => return,
                };
                let action = if state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                self.in_page.set(self.mouse.get().0 >= self.side() as f32 && self.mouse.get().1 >= self.top() as f32);
                let (view, p) = self.target();
                view.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, button, p.into())));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y, mode) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64 * 76.0, y as f64 * 76.0, WheelMode::DeltaLine),
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y, WheelMode::DeltaPixel),
                };
                let (view, p) = self.target();
                view.notify_input_event(InputEvent::Wheel(WheelEvent::new(WheelDelta { x, y, z: 0.0, mode }, p.into(), self.mods.get())));
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                let mut out = Modifiers::empty();
                out.set(Modifiers::SHIFT, s.shift_key());
                out.set(Modifiers::CONTROL, s.control_key());
                out.set(Modifiers::ALT, s.alt_key());
                out.set(Modifiers::META, s.super_key());
                self.mods.set(out);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                use winit::keyboard::{Key as W, NamedKey as N};
                let key = match &event.logical_key {
                    W::Character(c) => Key::Character(c.to_string()),
                    W::Named(N::Space) => Key::Character(" ".into()),
                    W::Named(n) => match format!("{n:?}").parse::<NamedKey>() { Ok(k) => Key::Named(k), Err(_) => return },
                    _ => return,
                };
                let state = if event.state == ElementState::Pressed { KeyState::Down } else { KeyState::Up };
                let view = if self.in_page.get() { self.page() } else { self.ui.borrow().clone().unwrap() };
                view.notify_input_event(InputEvent::Keyboard(KeyboardEvent::new(keyboard_types::KeyboardEvent {
                    state, key, modifiers: self.mods.get(), repeat: event.repeat, ..Default::default()
                })));
            }
            _ => {}
        }
    }
}

struct App { waker: Waker, noir: Option<Rc<Noir>> }

impl ApplicationHandler<()> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.noir.is_some() { return; }
        let window = el.create_window(Window::default_attributes().with_title("Noir")).expect("window");
        let size = window.inner_size();
        let screen = Rc::new(WindowRenderingContext::new(
            el.display_handle().expect("display"), window.window_handle().expect("handle"), size).expect("rendering"));
        let _ = screen.make_current();
        let servo = ServoBuilder::default().event_loop_waker(Box::new(self.waker.clone())).build();
        servo.setup_logging();
        let noir = Rc::new(Noir {
            window, servo, screen, ui: Default::default(), tabs: Default::default(), cur: Cell::new(0),
            queue: Default::default(), dirty: Cell::new(true), mouse: Cell::new((0.0, 0.0)),
            in_page: Cell::new(false), mods: Cell::new(Modifiers::empty()),
        });
        let path = std::env::temp_dir().join("noir-ui.html");
        std::fs::write(&path, include_str!("ui.html")).expect("write UI");
        let ui = WebViewBuilder::new(&noir.servo, noir.screen.clone())
            .url(Url::from_file_path(path).expect("UI path"))
            .hidpi_scale_factor(Scale::new(noir.scale()))
            .delegate(noir.clone())
            .build();
        *noir.ui.borrow_mut() = Some(ui);
        noir.new_tab();
        self.noir = Some(noir);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) { self.pump(); }

    fn window_event(&mut self, el: &ActiveEventLoop, _: winit::window::WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) { el.exit(); return; }
        if let Some(noir) = &self.noir { noir.event(event); }
        self.pump();
    }
}

impl App {
    fn pump(&self) {
        let Some(noir) = &self.noir else { return };
        noir.servo.spin_event_loop();
        let commands: Vec<Url> = noir.queue.borrow_mut().drain(..).collect();
        for c in commands { noir.command(c); }
        noir.refresh();
    }
}

fn main() {
    rustls::crypto::aws_lc_rs::default_provider().install_default().expect("crypto");
    let el = EventLoop::with_user_event().build().expect("event loop");
    let mut app = App { waker: Waker(el.create_proxy()), noir: None };
    el.run_app(&mut app).expect("run");
}
