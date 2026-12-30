// Noir: our UI, Servo loads the websites.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod vault;
use std::{cell::{Cell, RefCell}, path::PathBuf, rc::Rc, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use crypto_box::SecretKey;
use serde_json::{json, Value};
use sysinfo::{ProcessesToUpdate, System};
use vault::Vault;
use euclid::{default::{Point2D, Rect, Size2D}, Scale};
use servo::*;
use url::Url;
use winit::{application::ApplicationHandler, dpi::PhysicalSize, event::{ElementState, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle}, window::Window};

const DEFAULT_GAMES: &str = "cs2.exe, cs2, RocketLeague.exe, FortniteClient-Win64-Shipping.exe, Minecraft.Windows.exe";

fn data_dir() -> PathBuf {
    let var = |k| std::env::var_os(k).map(PathBuf::from);
    var("APPDATA").or_else(|| var("XDG_DATA_HOME")).or_else(|| var("HOME").map(|h| h.join(".local/share")))
        .unwrap_or_else(std::env::temp_dir).join("Noir")
}

fn default_config() -> Value {
    let mut c = json!({ "layout": "vertical", "auto": true, "games": DEFAULT_GAMES, "shortcuts": [
        ["GitHub", "https://github.com"], ["YouTube", "https://youtube.com"], ["Canvas", "https://canvas.instructure.com"]] });
    let saved = std::fs::read_to_string(data_dir().join("config.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if let (Some(Value::Object(saved)), Some(map)) = (saved, c.as_object_mut()) { map.extend(saved); }
    c
}

fn to_url(q: &str) -> Option<Url> {
    let q = q.trim();
    if q.is_empty() { None }
    else if q.starts_with("http://") || q.starts_with("https://") { Url::parse(q).ok() }
    else if q.contains('.') && !q.contains(' ') { Url::parse(&format!("https://{q}")).ok() }
    else { Url::parse_with_params("https://www.google.com/search", &[("q", q)]).ok() }
}

#[derive(Clone)]
struct Waker(EventLoopProxy<()>);
impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) { let _ = self.0.send_event(()); }
}

struct Live { view: WebView, context: Rc<OffscreenRenderingContext> }
// url without live = a sleeping tab; neither = a blank new tab (both cost almost nothing)
#[derive(Default)]
struct Tab { live: Option<Live>, url: Option<Url>, title: String, seen: String }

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
    vault: Vault,
    key: RefCell<Option<SecretKey>>,
    history: RefCell<Vec<String>>,
    config: RefCell<Value>,
    panel: RefCell<String>,
    msg: RefCell<String>,
    gaming: Cell<bool>,
    auto_on: Cell<bool>,
    game_seen: Cell<bool>,
    reveal: Cell<bool>,
    system: RefCell<System>,
    checked: Cell<Instant>,
}

impl WebViewDelegate for Noir {
    fn notify_new_frame_ready(&self, _: WebView) { self.window.request_redraw(); }
    fn notify_url_changed(&self, view: WebView, url: Url) {
        if let Ok(mut tabs) = self.tabs.try_borrow_mut() {
            if let Some(t) = tabs.iter_mut().find(|t| t.live.as_ref().map_or(false, |l| l.view.id() == view.id())) {
                if url.scheme().starts_with("http") && t.seen != url.as_str() {
                    t.seen = url.to_string();
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    self.vault.record(&format!("{now}\t{url}"));
                }
                t.url = Some(url);
            }
        }
        self.dirty.set(true);
    }
    fn notify_page_title_changed(&self, view: WebView, title: Option<String>) {
        if let Ok(mut tabs) = self.tabs.try_borrow_mut() {
            if let Some(t) = tabs.iter_mut().find(|t| t.live.as_ref().map_or(false, |l| l.view.id() == view.id())) {
                t.title = title.unwrap_or_default();
            }
        }
        self.dirty.set(true);
    }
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
    fn left(&self) -> u32 {
        let show = match self.config.borrow()["layout"].as_str() { Some("top") => false, Some("hidden") => self.reveal.get(), _ => true };
        if show { (232.0 * self.scale()) as u32 } else { 0 }
    }
    fn top(&self) -> u32 {
        let h = if self.config.borrow()["layout"] == "top" { 138.0 } else { 73.0 };
        (h * self.scale()) as u32
    }
    fn page_size(&self) -> PhysicalSize<u32> {
        let s = self.window.inner_size();
        PhysicalSize::new(s.width.saturating_sub(self.left()).max(1), s.height.saturating_sub(self.top()).max(1))
    }

    fn page(&self) -> Option<WebView> {
        self.tabs.borrow().get(self.cur.get()).and_then(|t| t.live.as_ref().map(|l| l.view.clone()))
    }
    fn web_shown(&self) -> bool { self.panel.borrow().is_empty() && self.page().is_some() }

    fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        let _ = std::fs::write(data_dir().join("config.json"), self.config.borrow().to_string());
    }

    // Leaving History/Settings forgets the key
    fn show(&self, panel: &str) {
        if panel != "history" && panel != "settings" { self.key.borrow_mut().take(); self.history.borrow_mut().clear(); }
        *self.panel.borrow_mut() = panel.into();
        self.msg.borrow_mut().clear();
        self.in_page.set(false);
        self.relayout();
    }

    fn relayout(&self) {
        for (n, t) in self.tabs.borrow().iter().enumerate() {
            let Some(l) = &t.live else { continue };
            if n == self.cur.get() { l.view.show(); l.view.resize(self.page_size()); } else { l.view.hide(); }
        }
        self.dirty.set(true);
        self.window.request_redraw();
    }

    fn wake(self: &Rc<Self>, i: usize) {
        let url = match self.tabs.borrow().get(i) { Some(t) if t.live.is_none() => t.url.clone(), _ => return };
        let Some(url) = url else { return };
        let context = Rc::new(self.screen.offscreen_context(self.page_size()));
        let view = WebViewBuilder::new(&self.servo, context.clone())
            .url(url.clone())
            .hidpi_scale_factor(Scale::new(self.scale()))
            .delegate(self.clone())
            .build();
        let mut tabs = self.tabs.borrow_mut();
        tabs[i].seen = url.to_string();
        tabs[i].live = Some(Live { view, context });
    }

    fn sleep_others(&self) {
        let cur = self.cur.get();
        for (n, t) in self.tabs.borrow_mut().iter_mut().enumerate() { if n != cur { t.live = None; } }
    }

    fn new_tab(self: &Rc<Self>) {
        self.tabs.borrow_mut().push(Tab::default());
        self.select(self.tabs.borrow().len() - 1);
    }

    fn select(self: &Rc<Self>, i: usize) {
        let i = i.min(self.tabs.borrow().len().saturating_sub(1));
        self.cur.set(i);
        self.wake(i);
        if self.gaming.get() { self.sleep_others(); }
        self.show("");
    }

    fn go(self: &Rc<Self>, q: &str) {
        let Some(url) = to_url(q) else { return };
        let i = self.cur.get();
        match self.page() {
            Some(view) => view.load(url),
            None => { self.tabs.borrow_mut()[i].url = Some(url); self.wake(i);
                      self.tabs.borrow_mut()[i].seen.clear(); }
        }
        // A brand new page: record it even though it was built with this URL
        if let Some(u) = to_url(q) {
            let fresh = self.tabs.borrow()[i].seen.is_empty();
            if fresh {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                self.vault.record(&format!("{now}\t{u}"));
                self.tabs.borrow_mut()[i].seen = u.to_string();
            }
        }
        self.show("");
    }

    fn set_gaming(self: &Rc<Self>, on: bool) {
        self.gaming.set(on);
        self.auto_on.set(false);
        if on { self.sleep_others(); } else { let count = self.tabs.borrow().len(); for i in 0..count { self.wake(i); } }
        self.relayout();
    }

    // Acts only when a game starts or stops, so a manual toggle is not fought
    fn check_games(self: &Rc<Self>) {
        if self.config.borrow()["auto"] != true || self.checked.get().elapsed() < Duration::from_secs(5) { return; }
        self.checked.set(Instant::now());
        let games: Vec<String> = self.config.borrow()["games"].as_str().unwrap_or("")
            .split(',').map(|g| g.trim().to_lowercase()).filter(|g| !g.is_empty()).collect();
        let running = {
            let mut sys = self.system.borrow_mut();
            sys.refresh_processes(ProcessesToUpdate::All, true);
            sys.processes().values().any(|p| {
                let name = p.name().to_string_lossy().to_lowercase();
                // Linux cuts process names at 15 characters
                games.iter().any(|g| *g == name || (cfg!(target_os = "linux") && name.len() == 15 && g.starts_with(&name)))
            })
        };
        if running == self.game_seen.replace(running) { return; }
        if running && !self.gaming.get() { self.set_gaming(true); self.auto_on.set(true); }
        else if !running && self.auto_on.get() { self.set_gaming(false); }
    }

    fn unlock(&self, password: &str) {
        match self.vault.unlock(password) {
            Some(k) => { *self.history.borrow_mut() = self.vault.read(&k); *self.key.borrow_mut() = Some(k); self.msg.borrow_mut().clear(); }
            None => *self.msg.borrow_mut() = "WRONG PASSWORD".into(),
        }
    }

    fn command(self: &Rc<Self>, url: Url) {
        let get = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned()).unwrap_or_default();
        let (q, p) = (get("q"), get("p"));
        let n: usize = q.parse().unwrap_or(0);
        let open = self.key.borrow().is_some();
        let may_configure = open || !self.vault.exists();
        match url.path() {
            "/new" => self.new_tab(),
            "/tab" => self.select(n),
            "/close" if n < self.tabs.borrow().len() => {
                let cur = self.cur.get();
                self.tabs.borrow_mut().remove(n);
                if self.tabs.borrow().is_empty() { self.new_tab(); }
                else { self.select(if n < cur { cur - 1 } else { cur }); }
            }
            "/panel" => self.show(&q),
            "/back" => { if let Some(v) = self.page() { v.go_back(1); } }
            "/fwd" => { if let Some(v) = self.page() { v.go_forward(1); } }
            "/reload" => { if let Some(v) = self.page() { v.reload(); } }
            "/go" => self.go(&q),
            "/create" => { if self.vault.create(&q) { self.unlock(&q); } else { *self.msg.borrow_mut() = "USE 4+ CHARACTERS".into(); } }
            "/unlock" => self.unlock(&q),
            "/change" if open => *self.msg.borrow_mut() = if self.vault.change(&q, &p) { "password changed." } else { "not changed: check both fields." }.into(),
            "/clear" if open => { self.vault.clear(); self.history.borrow_mut().clear(); }
            "/tabs" if may_configure => { self.config.borrow_mut()["layout"] = json!(q); self.save(); self.relayout(); }
            "/auto" if may_configure => { self.config.borrow_mut()["auto"] = json!(q == "1"); self.save(); }
            "/games" if may_configure => { self.config.borrow_mut()["games"] = json!(q); self.save(); }
            "/gaming" => self.set_gaming(!self.gaming.get()),
            "/addshort" => {
                if let Some(u) = to_url(&p) {
                    if let Some(list) = self.config.borrow_mut()["shortcuts"].as_array_mut() { list.push(json!([q, u.as_str()])); }
                    self.save();
                }
            }
            "/delshort" => {
                if let Some(list) = self.config.borrow_mut()["shortcuts"].as_array_mut() { if n < list.len() { list.remove(n); } }
                self.save();
            }
            _ => {}
        }
        self.dirty.set(true);
        self.window.request_redraw();
    }

    fn refresh(&self) {
        if !self.dirty.replace(false) { return; }
        let cur = self.cur.get();
        let tabs: Vec<Value> = self.tabs.borrow().iter().map(|t| json!({
            "title": if t.title.is_empty() { t.url.as_ref().and_then(|u| u.host_str()).unwrap_or("New tab").to_string() } else { t.title.clone() },
            "asleep": t.live.is_none() && t.url.is_some() })).collect();
        let url = self.tabs.borrow().get(cur).and_then(|t| t.url.as_ref().map(|u| u.to_string())).unwrap_or_default();
        let panel = self.panel.borrow().clone();
        let shown = if !panel.is_empty() { panel } else if self.page().is_some() { "web".into() } else { "home".into() };
        let history: Vec<Vec<Value>> = self.history.borrow().iter()
            .filter_map(|e| e.split_once('\t').map(|(t, u)| vec![json!(t.parse::<u64>().unwrap_or(0)), json!(u)])).collect();
        let mut state = self.config.borrow().clone();
        let extra = json!({ "tabs": tabs, "cur": cur, "url": url, "panel": shown, "history": history, "msg": *self.msg.borrow(),
            "haspw": self.vault.exists(), "unlocked": self.key.borrow().is_some(), "gaming": self.gaming.get(), "reveal": self.reveal.get() });
        if let (Some(a), Value::Object(b)) = (state.as_object_mut(), extra) { a.extend(b); }
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.evaluate_javascript(format!("window.render && render({state})"), |_| {});
        }
    }

    fn draw(&self) {
        let Some(ui) = self.ui.borrow().clone() else { return };
        let _ = self.screen.make_current();
        self.screen.prepare_for_rendering();
        ui.paint();
        let live = self.tabs.borrow().get(self.cur.get()).and_then(|t| t.live.as_ref().map(|l| (l.view.clone(), l.context.clone())));
        let Some((view, context)) = live.filter(|_| self.web_shown()) else { self.screen.present(); return };
        let _ = context.make_current();
        view.paint();
        let _ = self.screen.make_current();
        self.screen.prepare_for_rendering();
        if let Some(blit) = context.render_to_parent_callback() {
            let s = self.page_size();
            // OpenGL counts from the bottom, so the page starts at y = 0
            blit(&self.screen.glow_gl_api(), Rect::new(Point2D::new(self.left() as i32, 0), Size2D::new(s.width as i32, s.height as i32)));
        }
        self.screen.present();
    }

    fn over_page(&self) -> bool {
        let (x, y) = self.mouse.get();
        self.web_shown() && x >= self.left() as f32 && y >= self.top() as f32
    }

    // The webview under the mouse, plus local coordinates
    fn target(&self) -> (WebView, DevicePoint) {
        let (x, y) = self.mouse.get();
        match self.page() {
            Some(page) if self.over_page() => (page, DevicePoint::new(x - self.left() as f32, y - self.top() as f32)),
            _ => (self.ui.borrow().clone().unwrap(), DevicePoint::new(x, y)),
        }
    }

    fn event(self: &Rc<Self>, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                if let Some(ui) = self.ui.borrow().as_ref() { ui.resize(size); }
                self.relayout();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse.set((position.x as f32, position.y as f32));
                if self.config.borrow()["layout"] == "hidden" {
                    let x = position.x as f32 / self.scale();
                    let reveal = if self.reveal.get() { x <= 232.0 } else { x < 8.0 };
                    if reveal != self.reveal.replace(reveal) { self.relayout(); }
                }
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
                self.in_page.set(self.over_page());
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
                if state == KeyState::Down && !event.repeat && self.mods.get().contains(Modifiers::CONTROL) {
                    if let Key::Character(c) = &key {
                        if c.eq_ignore_ascii_case("t") { self.new_tab(); return; }
                        if c.eq_ignore_ascii_case("g") && self.mods.get().contains(Modifiers::SHIFT) { self.set_gaming(!self.gaming.get()); return; }
                    }
                }
                let page = self.page().filter(|_| self.in_page.get() && self.web_shown());
                let view = page.unwrap_or_else(|| self.ui.borrow().clone().unwrap());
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
        let window = el.create_window(Window::default_attributes().with_title("Noir").with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0))).expect("window");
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
            vault: Vault::new(data_dir()), key: Default::default(), history: Default::default(),
            config: RefCell::new(default_config()), panel: Default::default(), msg: Default::default(),
            gaming: Cell::new(false), auto_on: Cell::new(false), game_seen: Cell::new(false), reveal: Cell::new(false),
            system: RefCell::new(System::new()), checked: Cell::new(Instant::now()),
        });
        let path = std::env::temp_dir().join("noir-ui.html");
        std::fs::write(&path, include_str!("ui.html").replace("/*FONTS*/", include_str!("fonts.css"))).expect("write UI");
        let ui = WebViewBuilder::new(&noir.servo, noir.screen.clone())
            .url(Url::from_file_path(path).expect("UI path"))
            .hidpi_scale_factor(Scale::new(noir.scale()))
            .delegate(noir.clone())
            .build();
        *noir.ui.borrow_mut() = Some(ui);
        noir.new_tab();
        self.noir = Some(noir);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(noir) = &self.noir else { return };
        noir.check_games();
        let auto = noir.config.borrow()["auto"] == true;
        el.set_control_flow(if auto { ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(5)) } else { ControlFlow::Wait });
        self.pump();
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
