// mochy drawn natively, it opens the window and feeds it input or renders frames headless with --snapshot and --bench, and main.rs on the desktop and the iphone and android_main on android all start here

mod audio;
mod backend;
mod canvas;
mod downloads;
mod firewall;
mod flow_webview;
mod gfx;
mod i18n;
mod i18n_pages;
#[cfg(target_os = "linux")]
mod gnome_panel;
mod images;
mod importer;
mod imports;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod instance;
mod mcp;
mod module_store;
mod own_pictures;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod rehearsal;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod mpris;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod pack_cli;
mod pages;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod setup;
mod shell;
mod sign_in;
#[cfg(target_os = "windows")]
mod smtc;
mod system;
mod theme;
mod transport;
mod tray_types;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(windows)]
#[path = "tray_windows.rs"]
mod tray;
mod ui;
mod video;
mod webcheck;
mod widgets;

pub fn run_monochrome_check(output_path: &std::path::Path) -> i32 {
    webcheck::run_helper(output_path)
}

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Fullscreen, ResizeDirection, Window, WindowAttributes, WindowId};

// the window's size and smallest size
const WINDOW_WIDTH: f32 = 1240.0;
const WINDOW_HEIGHT: f32 = 800.0;
const MIN_WIDTH: f32 = 640.0;
const MIN_HEIGHT: f32 = 540.0;

// while the window is hidden, playback is looked after this often, so the next song still starts and errors still show
const BACKGROUND_TICK: Duration = Duration::from_millis(250);

// how long an unfocused window waits before pausing decorative motion and trimming idle memory
const UNFOCUSED_RESTRICT_AFTER: Duration = Duration::from_secs(5);

// how often an idle visible window sweeps expired textures and text layouts
const IDLE_SWEEP_INTERVAL: Duration = Duration::from_secs(5);

// short wait after the last frame so a gpu poll retires finished staging buffers
const POST_FRAME_POLL_DELAY: Duration = Duration::from_millis(150);

// on linux a redraw still missing this long after it was asked for means wayland stopped sending frames to a minimised window
const FRAME_STALL: Duration = Duration::from_millis(250);

// an unfocused window, or one drawn on the cpu by a software renderer, keeps animating at 30 fps instead of the screen's full rate
const CAPPED_FRAME: Duration = Duration::from_millis(33);

// how close to the window's edge the pointer has to be to resize a window that has no frame of its own
const RESIZE_EDGE: f32 = 6.0;

// two presses on the top strip this close together maximise the window
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

// how far a finger can wander and still count as a tap rather than a scroll, in scene units
const TAP_SLOP: f32 = 10.0;

// a finger held this long without moving is the phone's right click, opening the menu for what's under it
const LONG_PRESS: Duration = Duration::from_millis(480);

// a flicked list keeps gliding and slows like ios's normal scroll deceleration, stopping once it's barely moving
const FLING_DECAY: f32 = 2.4;
const FLING_STOP: f32 = 24.0;

// a finger resting this long before it lifts means the list should stay put instead of gliding
const FLING_HOLD: Duration = Duration::from_millis(70);

// the strip along the top that drags the window anywhere no button sits
const DRAG_STRIP: f32 = 44.0;

// the keyboard's play, pause, stop and skip keys, as the shell's shortcut names
fn media_shortcut(key: &Key) -> Option<&'static str> {
    // windows hands the media keys to the system media controls, so handling them here too would fire twice
    if cfg!(target_os = "windows") {
        return None;
    }
    match key {
        Key::Named(NamedKey::MediaPlayPause) => Some("media_play_pause"),
        Key::Named(NamedKey::MediaPlay) => Some("media_play"),
        Key::Named(NamedKey::MediaPause) => Some("media_pause"),
        Key::Named(NamedKey::MediaStop) => Some("media_stop"),
        Key::Named(NamedKey::MediaTrackNext) => Some("media_next"),
        Key::Named(NamedKey::MediaTrackPrevious) => Some("media_prev"),
        _ => None,
    }
}

// wayland touchpads report smaller unaccelerated pixel deltas without os inertia, so scale and glide them on linux
const LINUX_PIXEL_SCROLL_SCALE: f32 = 3.3;

// a wheel or trackpad delta in scene units, whether it moves directly, and the raw trackpad travel for swipe-back
fn map_scroll_delta(delta: MouseScrollDelta, scale: f64, linux: bool) -> (f32, f32, bool, Option<(f32, f32)>) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (-x * 48.0, -y * 48.0, false, None),
        MouseScrollDelta::PixelDelta(p) => {
            let (raw_dx, raw_dy) = (-(p.x / scale) as f32, -(p.y / scale) as f32);
            if linux {
                (raw_dx * LINUX_PIXEL_SCROLL_SCALE, raw_dy * LINUX_PIXEL_SCROLL_SCALE, false, Some((raw_dx, raw_dy)))
            } else {
                (raw_dx, raw_dy, true, Some((raw_dx, raw_dy)))
            }
        }
    }
}

// the desktop start: the checks and headless modes first, then the window
pub fn run_mcp_bridge() -> Result<(), String> {
    mcp::run_cli_bridge()
}

pub fn run() {
    tune_allocator();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        if let Err(e) = mcp::run_cli_bridge() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(at) = args.iter().position(|a| a == pack_cli::FLAG) {
        match pack_cli::run(&args[at + 1..]) {
            Ok(said) => println!("{said}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    // the sign in page of another service, opened by the mochy that's already running
    if let Some(at) = args.iter().position(|a| a == sign_in::FLAG) {
        sign_in::run(args.get(at + 1).map_or("", String::as_str));
        return;
    }
    let gpu_prefs = gfx::GpuPrefs::from_args(&args);
    #[cfg(windows)]
    if args.iter().any(|a| a == setup::REMOVE_FLAG) {
        setup::uninstall(&args, gpu_prefs);
        return;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let wants_setup = args.iter().any(|a| a == "--setup");
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if wants_setup && args.iter().any(|a| a == "--snapshot" || a == "--bench") {
        if let Err(e) = setup::run_headless(&args, &gpu_prefs) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--audio-check") {
        let downloads = args.windows(2).any(|args| args[0] == "--tab" && args[1] == "downloads");
        if let Err(e) = audio_check(&gpu_prefs, downloads) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--snapshot" || a == "--bench") {
        if let Err(e) = headless(&args, &gpu_prefs) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "ios")]
    ios::prepare();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let instance = {
        let wait_for_release = args.iter().any(|a| a == "--wait-instance");
        // asked before the lock, which makes the data folder
        let first_run = !wait_for_release && setup::is_wanted();
        let guard = match instance::acquire(&mochy_core::profiles::home_dir(), wait_for_release) {
            instance::Outcome::Primary(guard) => Some(guard),
            instance::Outcome::Secondary => {
                if wants_setup {
                    eprintln!("Mochy is already open. Close it first, then start setup again.");
                }
                return;
            }
        };
        // a copy started by an update or a profile switch goes straight into the app
        if wants_setup || first_run {
            setup::run(gpu_prefs, guard, setup::start_from(&args));
            return;
        }
        guard
    };
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(folder) = mochy_core::profiles::unplugged() {
        diag::fatal(&format!("Mochy's library is in {}, and that drive isn't connected. Plug it in and open Mochy again.", folder.display()));
        return;
    }
    diag::init();
    #[cfg(windows)]
    setup::refresh_version();
    run_window(
        EventLoop::with_user_event().build(),
        gpu_prefs,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        instance,
    );
}

// android hands over its activity, which the event loop has to be built around, and a private folder for the library and caches
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    if let Some(dir) = app.internal_data_path() {
        std::env::set_var("MOCHY_DATA_DIR", &dir);
        std::env::set_var("TMPDIR", dir.join("cache"));
        let _ = std::fs::create_dir_all(dir.join("cache"));
    }
    diag::init();
    run_window(EventLoop::with_user_event().with_android_app(app).build(), gfx::GpuPrefs::default());
}

fn run_window(
    event_loop: Result<EventLoop<()>, winit::error::EventLoopError>,
    gpu_prefs: gfx::GpuPrefs,
    #[cfg(not(any(target_os = "android", target_os = "ios")))] mut instance: Option<instance::Guard>,
) {
    let event_loop = match event_loop {
        Ok(l) => l,
        Err(e) => {
            diag::fatal(&format!("Couldn't start the window system ({e})."));
            std::process::exit(1);
        }
    };
    let proxy = Arc::new(Mutex::new(event_loop.create_proxy()));
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let pending_raise: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(guard) = instance.as_mut() {
        let slot = pending_raise.clone();
        let wake_proxy = proxy.clone();
        guard.listen(move |token| {
            if let Ok(mut pending) = slot.lock() {
                *pending = Some(token);
            }
            if let Ok(p) = wake_proxy.lock() {
                let _ = p.send_event(());
            }
        });
    }
    let mut app = App {
        running: None,
        proxy,
        gpu_prefs,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        pending_raise,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        diag::log(&format!("The window closed unexpectedly ({e})."));
        eprintln!("The window closed unexpectedly ({e}).");
    }
}

struct App {
    running: Option<Running>,
    // how the backend's thread nudges the window when an answer lands
    proxy: Arc<Mutex<EventLoopProxy<()>>>,
    gpu_prefs: gfx::GpuPrefs,
    // set by the single-instance listener when a second launch asks to bring this window forward
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pending_raise: Arc<Mutex<Option<Option<String>>>>,
}

struct Running {
    // none while the window is hidden to the tray on wayland, which can only hide a window by destroying it
    window: Option<Arc<Window>>,
    // none while android has the app in the background and has taken the window away
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    gpu: gfx::Gpu,
    // no graphics card was usable, so every frame is drawn by the cpu (llvmpipe and friends)
    software: bool,
    renderer: gfx::Renderer,
    text: gfx::TextSystem,
    scene: gfx::Scene,
    ui: ui::Ui,
    shell: shell::Shell,
    flow_web: Option<flow_webview::FlowWebVideo>,
    modifiers: ModifiersState,
    started: Instant,
    last_frame: Instant,
    os_occluded: bool,
    surface_occluded: bool,
    minimized: bool,
    focused: bool,
    unfocused_since: Option<Instant>,
    bg_trimmed: bool,
    unfocused_trimmed: bool,
    // set when input or backend replies land, or when animations want another frame right away
    dirty: bool,
    next_wake: Option<Instant>,
    // when the hidden-window playback tick runs next
    next_background: Option<Instant>,
    // when a redraw was asked for that hasn't arrived, and whether it waited so long the window counts as hidden
    redraw_pending_since: Option<Instant>,
    frame_stalled: bool,
    post_frame_poll: Option<Instant>,
    next_idle_sweep: Option<Instant>,
    // the resize edge under the pointer on a frameless window, and when and where the top strip was last pressed
    edge: Option<ResizeDirection>,
    chrome_pressed: Option<(Instant, (f32, f32))>,
    close_requested: bool,
    #[cfg(any(target_os = "linux", windows))]
    tray: TrayWindow,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    mini: Option<MiniPlayerWindow>,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pending_mini_toggle: bool,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    mini_launch_checked: bool,
    #[cfg(target_os = "windows")]
    global_hotkey: Arc<std::sync::atomic::AtomicU8>,
    // the finger on the glass on a touch screen, how fast a flicked list is still gliding, and whether the pointer goes once the finger's gone
    finger: Option<Finger>,
    fling: Option<(f32, f32)>,
    lift_pointer: bool,
    // whether a phone's on screen keyboard is up for a text field, and a press of its return key that should put it away after this frame
    keyboard_up: bool,
    blur_after_frame: bool,
    // tells macos the app is busy while music plays, so a hidden window isn't put to sleep
    #[cfg(target_os = "macos")]
    awake: mac_activity::Awake,
}

// the window hidden to the tray, and its size and maximised state for bringing it back the way it was
#[cfg(any(target_os = "linux", windows))]
#[derive(Default)]
struct TrayWindow {
    hidden: bool,
    // a show waiting for the event loop, which is the only thing that can build a new window, with the tray's activation token
    pending_show: Option<Option<String>>,
    size: Option<LogicalSize<f32>>,
    maximized: bool,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct MiniPlayerWindow {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    ui: ui::Ui,
    mode: shell::mini_player::MiniMode,
    show_queue: bool,
    pinned: bool,
    notch: shell::mini_player::NotchState,
    notch_x_frac: f64,
    floating_x: Option<i32>,
    floating_y: Option<i32>,
    floating_w: Option<f32>,
    floating_h: Option<f32>,
    last_scale: f32,
    last_rgn: Option<(i32, i32, bool, bool, i32, i32)>,
    last_win_style: Option<(u8, bool, bool)>,
    edge: Option<ResizeDirection>,
    lyric_motion: shell::mini_player::LyricMotion,
    q_drag: shell::mini_player::QueueDrag,
    stats_state: shell::mini_player::MiniStatsState,
    last_frame: Instant,
    #[cfg(target_os = "windows")]
    last_topmost: Instant,
    dirty: bool,
    next_wake: Option<Instant>,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl MiniPlayerWindow {
    fn save_prefs(&self) {
        shell::mini_player::MiniPrefs {
            mode: self.mode,
            pinned: self.pinned,
            docked_notch: self.notch.docked,
            notch_x_frac: self.notch_x_frac,
            floating_x: self.floating_x,
            floating_y: self.floating_y,
            floating_w: self.floating_w,
            floating_h: self.floating_h,
        }
        .save();
    }
}

// where a finger went down and was last seen, how fast it was going, and whether it has turned into a scroll or a long press
#[derive(Clone, Copy)]
struct Finger {
    id: u64,
    from: (f32, f32),
    last: (f32, f32),
    down_at: Instant,
    moved_at: Instant,
    velocity: (f32, f32),
    scrolling: bool,
    held: bool,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(r) = &mut self.running {
            // android takes the drawing surface away while the app is in the background and hands a new one back here
            if let Err(e) = r.attach_surface() {
                eprintln!("{e}");
            }
            return;
        }
        let proxy = self.proxy.clone();
        let wake: backend::Wake = Arc::new(move || {
            if let Ok(p) = proxy.lock() {
                let _ = p.send_event(());
            }
        });
        match Running::open(event_loop, wake, &self.gpu_prefs) {
            Ok(r) => self.running = Some(r),
            Err(e) => {
                diag::fatal(&e);
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(r) = &mut self.running {
            r.detach_surface();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(r) = &mut self.running else { return };
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if r.mini.as_ref().is_some_and(|m| m.window.id() == id) {
            r.mini_event(event_loop, event);
            return;
        }
        // events still queued for a window the tray destroyed are dropped
        let Some(window) = r.window.clone().filter(|w| w.id() == id) else { return };
        let scale = window.scale_factor();
        match event {
            WindowEvent::CloseRequested => {
                if !r.close_to_tray() {
                    event_loop.exit();
                }
            }
            WindowEvent::Moved(_) => r.chrome_pressed = None,
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    r.minimized = true;
                    r.sync_background_state();
                } else {
                    r.minimized = window.is_minimized().unwrap_or(false);
                    r.surface_occluded = false;
                    r.resize(size.width, size.height);
                    r.sync_background_state();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = surface_size(&window);
                if size.width == 0 || size.height == 0 {
                    r.minimized = true;
                    r.sync_background_state();
                } else {
                    r.minimized = window.is_minimized().unwrap_or(false);
                    r.surface_occluded = false;
                    r.resize(size.width, size.height);
                    r.sync_background_state();
                }
            }
            WindowEvent::Occluded(hidden) => {
                r.os_occluded = hidden;
                if !hidden {
                    r.surface_occluded = false;
                    r.dirty = true;
                }
                r.sync_background_state();
            }
            WindowEvent::Focused(focused) => {
                r.focused = focused;
                if focused {
                    #[cfg(any(target_os = "linux", windows))]
                    r.shell.set_tray_window_visible(true);
                    r.unfocused_since = None;
                    r.surface_occluded = false;
                    r.os_occluded = false;
                    let size = window.inner_size();
                    if size.width > 0 && size.height > 0 && window.is_minimized() != Some(true) {
                        r.minimized = false;
                    }
                    r.dirty = true;
                } else {
                    r.unfocused_since = Some(Instant::now());
                }
                r.sync_background_state();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = ((position.x / scale) as f32, (position.y / scale) as f32);
                r.surface_occluded = false;
                r.ui.input.moved(x, y);
                r.update_edge(x, y);
                r.dirty = true;
            }
            WindowEvent::CursorLeft { .. } => {
                r.ui.input.left();
                r.dirty = true;
            }
            // ctrl-click is the mac's right click
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } if cfg!(target_os = "macos") && r.modifiers.control_key() => {
                r.ui.input.secondary = true;
                r.dirty = true;
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                r.ui.input.secondary = true;
                r.dirty = true;
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Back, .. } => {
                r.ui.input.back = true;
                r.dirty = true;
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let down = state == ElementState::Pressed;
                let fullscreen = window.fullscreen().is_some();
                let pointer = r.ui.input.pointer;
                let on_chrome = !fullscreen
                    && !system::MOBILE
                    && pointer.is_some_and(|(x, y)| {
                        let top_chrome = [
                            ui::id("win-min"),
                            ui::id("win-max"),
                            ui::id("win-close"),
                            ui::id("corner-logo"),
                            ui::id("corner-toggle"),
                            ui::id("artist-back"),
                            ui::id("collection-back"),
                            ui::id("pane-tab-queue"),
                            ui::id("pane-tab-lyrics"),
                            ui::id("pane-close"),
                        ];
                        (y < DRAG_STRIP && !r.ui.over_interactive_at(x, y)) || (y < 22.0 && !r.ui.over_any_of(x, y, &top_chrome))
                    });
                let edge = r.edge.filter(|_| down && !fullscreen);
                if let Some(edge) = edge {
                    let _ = window.drag_resize_window(edge);
                } else if down && on_chrome {
                    let pos = pointer.unwrap_or((0.0, 0.0));
                    // a second quick press in the same spot maximises, while a drag resets chrome_pressed on window move
                    let double = r.chrome_pressed.is_some_and(|(at, prev)| {
                        at.elapsed() < DOUBLE_CLICK && (pos.0 - prev.0).hypot(pos.1 - prev.1) < 6.0
                    });
                    if double && !cfg!(target_os = "macos") {
                        r.chrome_pressed = None;
                        window.set_maximized(!window.is_maximized());
                    } else {
                        r.chrome_pressed = Some((Instant::now(), pos));
                        let _ = window.drag_window();
                    }
                } else {
                    r.ui.pointer_button(down);
                }
                r.dirty = true;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy, direct, swipe) = map_scroll_delta(delta, scale, cfg!(target_os = "linux"));
                if let Some((sx, sy)) = swipe {
                    r.ui.input.swiped(sx, sy);
                }
                // a plain mouse wheel moves shelves sideways while shift is held, like in a browser
                let (dx, dy) = if r.modifiers.shift_key() && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
                r.ui.input.scrolled(dx, dy, direct);
                r.dirty = true;
            }
            WindowEvent::Touch(touch) => r.touch(touch, scale),
            WindowEvent::ModifiersChanged(m) => r.modifiers = m.state(),
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                if r.ui.has_focus() && !text.is_empty() {
                    r.ui.input.typed.push_str(&text);
                    r.dirty = true;
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                // f11 on desktop and ctrl+cmd+f on mac toggle real os fullscreen even while typing in a field
                if !event.repeat && !system::MOBILE {
                    let toggle_fs = match &event.logical_key {
                        Key::Named(NamedKey::F11) => true,
                        Key::Character(c) if cfg!(target_os = "macos") && r.modifiers.super_key() && r.modifiers.control_key() && c.eq_ignore_ascii_case("f") => true,
                        _ => false,
                    };
                    if toggle_fs {
                        toggle_fullscreen(&window);
                        r.dirty = true;
                        return;
                    }
                }
                // media keys work even while typing in a field, like they do in every other player
                if let Some(media) = media_shortcut(&event.logical_key) {
                    if !event.repeat && r.shell.shortcut(media, false, false) {
                        r.dirty = true;
                    }
                    return;
                }
                // the mac's command key, ctrl everywhere else
                let cmd = if cfg!(target_os = "macos") { r.modifiers.super_key() } else { r.modifiers.control_key() };
                if r.ui.has_focus() {
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => {
                            r.ui.input.backspace = true;
                            r.dirty = true;
                            return;
                        }
                        Key::Named(NamedKey::Enter) => {
                            r.ui.input.enter = true;
                            r.dirty = true;
                            return;
                        }
                        // the iphone's keyboard types its return key as a new line, and it puts the keyboard away once the field has it
                        Key::Character(c) if c == "\n" || c == "\r" => {
                            r.ui.input.enter = true;
                            r.blur_after_frame = system::MOBILE;
                            r.dirty = true;
                            return;
                        }
                        Key::Named(NamedKey::Escape) => {
                            r.ui.input.escape = true;
                            r.dirty = true;
                            return;
                        }
                        Key::Character(c) if cmd && c.eq_ignore_ascii_case("v") => {
                            r.ui.input.paste = true;
                            r.dirty = true;
                            return;
                        }
                        Key::Character(c) if cmd && c.eq_ignore_ascii_case("a") => {
                            r.ui.input.select_all = true;
                            r.dirty = true;
                            return;
                        }
                        #[cfg(not(target_os = "android"))]
                        Key::Character(c) if cmd && c.eq_ignore_ascii_case("c") => {
                            r.ui.input.copy = true;
                            r.dirty = true;
                            return;
                        }
                        #[cfg(not(target_os = "android"))]
                        Key::Character(c) if cmd && c.eq_ignore_ascii_case("x") => {
                            r.ui.input.cut = true;
                            r.dirty = true;
                            return;
                        }
                        Key::Character(c) if cmd && c == "," && !event.repeat => {
                            r.ui.blur();
                            if r.shell.shortcut(",", true, r.modifiers.alt_key()) {
                                r.dirty = true;
                            }
                            return;
                        }
                        _ => {}
                    }
                    if !cmd && !r.modifiers.alt_key() {
                        if let Some(txt) = event.text.as_deref() {
                            if !txt.is_empty() && !txt.chars().all(char::is_control) {
                                r.ui.input.typed.push_str(txt);
                                r.dirty = true;
                            }
                        }
                    }
                    return;
                }
                if event.repeat {
                    return;
                }
                let key = match &event.logical_key {
                    Key::Character(c) => c.to_lowercase(),
                    Key::Named(NamedKey::Space) => " ".to_string(),
                    Key::Named(NamedKey::ArrowRight) => "right".to_string(),
                    Key::Named(NamedKey::ArrowLeft) => "left".to_string(),
                    Key::Named(NamedKey::ArrowUp) => "up".to_string(),
                    Key::Named(NamedKey::ArrowDown) => "down".to_string(),
                    Key::Named(NamedKey::Home) => "home".to_string(),
                    Key::Named(NamedKey::End) => "end".to_string(),
                    Key::Named(NamedKey::Escape) => "escape".to_string(),
                    _ => return,
                };
                if r.shell.shortcut(&key, cmd, r.modifiers.alt_key()) {
                    r.dirty = true;
                }
            }
            WindowEvent::RedrawRequested => {
                r.redraw_pending_since = None;
                r.frame_stalled = false;
                let size = window.inner_size();
                if size.width > 0 && size.height > 0 && window.is_minimized() != Some(true) {
                    r.minimized = false;
                    if !r.os_occluded {
                        r.surface_occluded = false;
                    }
                }
                r.sync_background_state();
                if !r.is_hidden() {
                    r.frame();
                }
            }
            _ => {}
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: ()) {
        if let Some(r) = &mut self.running {
            r.dirty = true;
            if !r.is_hidden() {
                r.queue_redraw();
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let Some(m) = &mut r.mini {
                m.dirty = true;
                m.window.request_redraw();
            }
        }
    }

    // only redraws while something is moving, on input, or when a scheduled tick (hero turn, progress bar) comes due
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(r) = &mut self.running else { return };
        if r.close_requested {
            event_loop.exit();
            return;
        }
        #[cfg(target_os = "macos")]
        r.awake.set(r.shell.playing());
        let now = Instant::now();
        r.check_long_press(now);
        if cfg!(target_os = "linux") && !r.frame_stalled && r.redraw_pending_since.is_some_and(|at| now.saturating_duration_since(at) >= FRAME_STALL) {
            r.frame_stalled = true;
        }
        r.sync_background_state();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(token) = self.pending_raise.lock().ok().and_then(|mut p| p.take()) {
            r.raise_window(event_loop, token);
        }
        #[cfg(any(target_os = "linux", windows))]
        if let Some(token) = r.tray.pending_show.take() {
            r.show_window(event_loop, token);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if !r.mini_launch_checked && r.shell.is_settings_loaded() {
            r.mini_launch_checked = true;
            if shell::mini_player::show_on_launch(&r.shell) && r.mini.is_none() {
                r.toggle_mini_player(event_loop);
            }
        }
        #[cfg(target_os = "windows")]
        {
            let hk = r.global_hotkey.swap(0, std::sync::atomic::Ordering::AcqRel);
            if hk & 1 != 0 {
                r.toggle_mini_player(event_loop);
            }
            if hk & 2 != 0 {
                r.shell.toggle_mini_click_through();
                if let Some(m) = r.mini.as_mut() {
                    m.last_win_style = None;
                    m.dirty = true;
                }
            }
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if r.pending_mini_toggle {
            r.pending_mini_toggle = false;
            r.toggle_mini_player(event_loop);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(m) = &mut r.mini {
            #[cfg(target_os = "windows")]
            if m.pinned && now.saturating_duration_since(m.last_topmost) >= Duration::from_millis(400) {
                m.last_topmost = now;
                Running::reassert_mini_topmost(&m.window);
            }
            let hover_exp = shell::mini_player::hover_expand(&r.shell);
            let delay = shell::mini_player::collapse_delay(&r.shell);
            let busy = m.ui.dragging(ui::id("mini-seek")) || m.q_drag.dragging.is_some();
            let real_inside = Running::real_cursor_in_window(&m.window);
            if m.notch.tick_collapse(now, delay, hover_exp, real_inside, busy) {
                m.dirty = true;
            }
            // keep checking real OS cursor while expanded so hover-exit always collapses even if Windows drops CursorLeft
            if m.notch.docked && m.notch.expanded && !busy {
                let poll_at = match m.notch.leave_at {
                    Some(at) => (at + delay).min(now + Duration::from_millis(80)),
                    None => now + Duration::from_millis(80),
                };
                m.next_wake = Some(match m.next_wake {
                    Some(cur) => cur.min(poll_at),
                    None => poll_at,
                });
            }
            if m.dirty || m.next_wake.is_some_and(|at| now >= at) {
                m.dirty = false;
                m.next_wake = None;
                m.window.request_redraw();
            }
        }
        if r.is_hidden() {
            // nothing is drawn, but backend replies and playback keep moving while hidden
            if r.dirty || (r.shell.needs_background() && r.next_background.is_none_or(|at| now >= at)) {
                r.dirty = false;
                r.shell.background(r.started.elapsed().as_secs_f32());
                r.apply_window_request();
                if r.close_requested {
                    event_loop.exit();
                    return;
                }
                r.next_background = r.shell.needs_background().then_some(now + BACKGROUND_TICK);
            }
            if !r.is_hidden() || r.show_pending() {
                // the tray or mpris asked for the window back while it was hidden, so go round again and show it
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
            if r.shell.needs_background() {
                let mut wake = r.next_background.unwrap_or(now + BACKGROUND_TICK);
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                if let Some(at) = r.mini.as_ref().and_then(|m| m.next_wake) {
                    wake = wake.min(at);
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
            } else {
                r.next_background = None;
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                if let Some(at) = r.mini.as_ref().and_then(|m| m.next_wake) {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(at));
                } else {
                    event_loop.set_control_flow(ControlFlow::Wait);
                }
                #[cfg(any(target_os = "android", target_os = "ios"))]
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            return;
        }
        if r.post_frame_poll.is_some_and(|at| now >= at) {
            r.post_frame_poll = None;
            r.renderer.retire_metal_idle(&r.gpu);
        }
        if r.next_idle_sweep.is_some_and(|at| now >= at) {
            r.next_idle_sweep = None;
            let freed_pool = r.renderer.sweep_idle(&r.gpu);
            let freed_text = r.text.sweep_idle();
            let freed_img = r.shell.sweep_idle(&mut r.renderer);
            if freed_pool || freed_img {
                r.renderer.retire_metal_idle(&r.gpu);
            }
            if freed_pool || freed_text || freed_img {
                os_trim_memory();
            }
        }
        // schedule the periodic idle sweep before the redraw early-return so continuous animations never starve memory cleanup
        let needs_sweep = r.renderer.has_idle_pool()
            || r.text.has_cached_layouts()
            || r.text.has_loaded_fonts()
            || r.shell.has_cached_images()
            || shell::romanize::is_loaded();
        if needs_sweep {
            r.next_idle_sweep.get_or_insert(now + IDLE_SWEEP_INTERVAL);
        } else {
            r.next_idle_sweep = None;
        }
        let due = r.next_wake.is_some_and(|at| now >= at);
        if r.dirty || due {
            r.dirty = false;
            r.next_wake = None;
            r.queue_redraw();
            // linux wakes once more to notice a redraw the compositor never delivers
            match r.redraw_pending_since.filter(|_| cfg!(target_os = "linux")) {
                Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at + FRAME_STALL)),
                None => event_loop.set_control_flow(ControlFlow::Wait),
            }
            return;
        }
        let mut soonest = r.next_wake;
        let mut push = |at: Instant| {
            soonest = Some(match soonest {
                Some(cur) => cur.min(at),
                None => at,
            });
        };
        if let Some(at) = r.post_frame_poll {
            push(at);
        }
        if let Some(f) = r.finger.filter(|f| !f.scrolling && !f.held) {
            push(f.down_at + LONG_PRESS);
        }
        if let Some(at) = r.redraw_pending_since.filter(|_| cfg!(target_os = "linux")) {
            push(at + FRAME_STALL);
        }
        if !r.focused && !r.unfocused_trimmed && r.shell.background_restriction() {
            if let Some(since) = r.unfocused_since {
                push(since + UNFOCUSED_RESTRICT_AFTER);
            }
        }
        if let Some(at) = r.next_idle_sweep {
            push(at);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(at) = r.mini.as_ref().and_then(|m| m.next_wake) {
            push(at);
        }
        match soonest {
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

impl Running {
    fn open(event_loop: &ActiveEventLoop, wake: backend::Wake, gpu_prefs: &gfx::GpuPrefs) -> Result<Self, String> {
        let attrs = window_attributes();
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| format!("Couldn't open the window ({e})."))?);
        #[cfg(target_os = "macos")]
        style_macos_window(&window);
        let (gpu, surface) = gfx::Gpu::open_window(window.clone(), gpu_prefs, Arc::new(diag::log))?;

        let config = surface_config(&surface, &gpu, surface_size(&window))?;
        configure_surface(&surface, &gpu.device, &config);
        diag::log(&format!("surface ready: {:?} {:?} {:?}", config.format, config.color_space, config.alpha_mode));

        let text = gfx::TextSystem::new_fast(wake.clone());
        let mut renderer = gfx::Renderer::new(&gpu, &text);
        let mut shell = shell::Shell::new(&gpu, &mut renderer, wake.clone())?;
        shell.graphics = gfx::Graphics::new(&gpu, &surface);
        shell.begin_launch(&gpu, &mut renderer, window.scale_factor() as f32, None);
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let shell = {
            let mut shell = shell;
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            shell.start_mpris();
            #[cfg(any(target_os = "linux", windows))]
            shell.start_tray();
            shell
        };
        #[cfg(target_os = "windows")]
        let shell = {
            let mut shell = shell;
            shell.start_smtc(window_hwnd(&window));
            shell
        };
        #[cfg(target_os = "windows")]
        let global_hotkey = Self::spawn_global_hotkeys(wake.clone());
        Ok(Self {
            window: Some(window),
            surface: Some(surface),
            config,
            software: gpu.adapter.get_info().device_type == wgpu::DeviceType::Cpu,
            gpu,
            renderer,
            text,
            scene: gfx::Scene::new(),
            ui: ui::Ui::new(),
            shell,
            flow_web: None,
            modifiers: ModifiersState::empty(),
            started: Instant::now(),
            last_frame: Instant::now(),
            os_occluded: false,
            surface_occluded: false,
            minimized: false,
            focused: true,
            unfocused_since: None,
            bg_trimmed: false,
            unfocused_trimmed: false,
            dirty: true,
            next_wake: None,
            next_background: None,
            redraw_pending_since: None,
            frame_stalled: false,
            post_frame_poll: None,
            next_idle_sweep: None,
            edge: None,
            chrome_pressed: None,
            close_requested: false,
            #[cfg(any(target_os = "linux", windows))]
            tray: TrayWindow::default(),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            mini: None,
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            pending_mini_toggle: false,
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            mini_launch_checked: false,
            #[cfg(target_os = "windows")]
            global_hotkey,
            finger: None,
            fling: None,
            lift_pointer: false,
            keyboard_up: false,
            blur_after_frame: false,
            #[cfg(target_os = "macos")]
            awake: mac_activity::Awake::default(),
        })
    }

    fn is_hidden(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        let in_tray = self.tray.hidden;
        #[cfg(not(any(target_os = "linux", windows)))]
        let in_tray = false;
        self.window.is_none() || self.surface.is_none() || self.os_occluded || self.surface_occluded || self.minimized || self.frame_stalled || in_tray
    }

    // a tray show waiting for the event loop, which is the only thing that can build a window
    fn show_pending(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        let pending = self.tray.pending_show.is_some();
        #[cfg(not(any(target_os = "linux", windows)))]
        let pending = false;
        pending
    }

    // keeps background restriction in step with visibility and focus across windows, linux and macos
    fn sync_background_state(&mut self) {
        if self.is_hidden() {
            self.shell.set_hidden(true);
            if !self.bg_trimmed && self.shell.background_restriction() {
                self.bg_trimmed = true;
                self.unfocused_trimmed = true;
                self.post_frame_poll = None;
                self.next_idle_sweep = None;
                self.next_wake = None;
                self.shell.enter_background(&mut self.renderer);
                self.renderer.trim_background(&self.gpu);
                self.text.trim_background();
                self.scene.trim_background();
                self.ui.trim_background();
                os_trim_memory();
            }
            return;
        }
        if self.bg_trimmed || self.shell.is_hidden() {
            self.bg_trimmed = false;
            self.shell.set_hidden(false);
            self.dirty = true;
        }
        if !self.focused && self.shell.background_restriction() {
            if !self.unfocused_trimmed && self.unfocused_since.is_some_and(|at| at.elapsed() >= UNFOCUSED_RESTRICT_AFTER) {
                self.unfocused_trimmed = true;
                self.shell.trim_unfocused(&mut self.renderer);
                self.renderer.clear_pool(&self.gpu);
                self.text.trim_soft();
                os_trim_memory();
            }
        } else if self.unfocused_trimmed || self.shell.is_restricted() {
            self.unfocused_trimmed = false;
            self.shell.set_restricted(false);
            self.dirty = true;
        }
    }

    // the surface goes before android destroys the window under it; the music carries on in the background
    fn detach_surface(&mut self) {
        self.surface = None;
        self.sync_background_state();
    }

    fn attach_surface(&mut self) -> Result<(), String> {
        let Some(window) = self.window.clone() else { return Ok(()) };
        if self.surface.is_some() {
            return Ok(());
        }
        let surface = self.gpu.instance.create_surface(window.clone()).map_err(|e| format!("Couldn't draw into the window ({e})."))?;
        let size = surface_size(&window);
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        configure_surface(&surface, &self.gpu.device, &self.config);
        self.surface = Some(surface);
        self.os_occluded = false;
        self.surface_occluded = false;
        self.minimized = false;
        self.sync_background_state();
        self.dirty = true;
        self.queue_redraw();
        Ok(())
    }

    // a phone has fingers instead of a mouse, a tap clicks where it lands, a finger that travels scrolls what's under it and a flick keeps it gliding
    fn touch(&mut self, touch: winit::event::Touch, scale: f64) {
        use winit::event::TouchPhase;
        let at = ((touch.location.x / scale) as f32, (touch.location.y / scale) as f32);
        let now = Instant::now();
        match touch.phase {
            TouchPhase::Started if self.finger.is_none() => {
                // a finger landing on a gliding list just stops it, the way ios does, instead of tapping what's under it
                let caught = self.fling.take().is_some();
                self.finger = Some(Finger { id: touch.id, from: at, last: at, down_at: now, moved_at: now, velocity: (0.0, 0.0), scrolling: caught, held: false });
                self.ui.input.moved(at.0, at.1);
                self.ui.input.touching = true;
            }
            TouchPhase::Moved => {
                let Some(finger) = self.finger.as_mut().filter(|f| f.id == touch.id) else { return };
                if !finger.scrolling && !finger.held && (at.0 - finger.from.0).hypot(at.1 - finger.from.1) > TAP_SLOP {
                    finger.scrolling = true;
                }
                if finger.scrolling {
                    let (dx, dy) = (finger.last.0 - at.0, finger.last.1 - at.1);
                    self.ui.input.scrolled(dx, dy, true);
                    let dt = now.saturating_duration_since(finger.moved_at).as_secs_f32().max(1.0 / 240.0);
                    let (vx, vy) = (dx / dt, dy / dt);
                    finger.velocity = (finger.velocity.0 * 0.4 + vx * 0.6, finger.velocity.1 * 0.4 + vy * 0.6);
                }
                finger.last = at;
                finger.moved_at = now;
            }
            TouchPhase::Ended if self.finger.is_some_and(|f| f.id == touch.id) => {
                let Some(finger) = self.finger.take() else { return };
                self.ui.input.touching = false;
                self.lift_pointer = true;
                if finger.scrolling {
                    let (vx, vy) = finger.velocity;
                    let resting = now.saturating_duration_since(finger.moved_at) > FLING_HOLD;
                    self.fling = (!resting && vx.hypot(vy) > FLING_STOP * 4.0).then_some((vx, vy));
                } else if !finger.held {
                    // down and up in the same frame is a click, the same as a quick mouse click
                    self.ui.input.moved(at.0, at.1);
                    self.ui.input.button(true);
                    self.ui.input.button(false);
                }
            }
            TouchPhase::Cancelled => {
                self.finger = None;
                self.ui.input.touching = false;
                self.lift_pointer = true;
            }
            _ => return,
        }
        self.dirty = true;
        self.queue_redraw();
    }

    // a finger held still long enough opens the menu for what's under it, like a right click
    fn check_long_press(&mut self, now: Instant) {
        let Some(finger) = self.finger.as_mut().filter(|f| !f.scrolling && !f.held) else { return };
        if now.saturating_duration_since(finger.down_at) < LONG_PRESS {
            return;
        }
        finger.held = true;
        self.ui.input.secondary = true;
        self.dirty = true;
    }

    // moves a flicked list on by this frame's share of its speed and lets it slow down
    fn glide(&mut self, dt: f32) {
        let Some((vx, vy)) = self.fling else { return };
        self.ui.input.scrolled(vx * dt, vy * dt, true);
        let keep = (-FLING_DECAY * dt).exp();
        let (vx, vy) = (vx * keep, vy * keep);
        self.fling = (vx.hypot(vy) > FLING_STOP).then_some((vx, vy));
    }

    // after a tap or a scroll the finger is gone, so nothing should stay lit as if a mouse rested there, and the keyboard follows the text field
    fn after_touch_frame(&mut self, window: &Window) {
        if self.lift_pointer && self.finger.is_none() && self.fling.is_none() {
            self.lift_pointer = false;
            self.ui.input.left();
            self.dirty = true;
        }
        if std::mem::take(&mut self.blur_after_frame) {
            self.ui.blur();
        }
    }

    // keeps the operating system's input method enabled while a text field has focus
    fn sync_ime(&mut self, window: &Window) {
        let wanted = self.ui.has_focus();
        if wanted != self.keyboard_up {
            self.keyboard_up = wanted;
            window.set_ime_allowed(wanted);
        }
    }

    // a frameless window resizes from its edges, the pointer changes over them and a press there starts the resize
    fn update_edge(&mut self, x: f32, y: f32) {
        let Some(window) = self.window.clone() else { return };
        // the maximised and fullscreen flags are read once a frame so mouse moves never query the display server
        if cfg!(target_os = "macos") || system::MOBILE || self.shell.maximized || self.shell.fullscreen {
            if self.edge.take().is_some() {
                window.set_cursor(CursorIcon::Default);
            }
            return;
        }
        let size = window.inner_size();
        let scale = window.scale_factor() as f32;
        let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
        let (left, right, top, bottom) = (x < RESIZE_EDGE, x > w - RESIZE_EDGE, y < RESIZE_EDGE, y > h - RESIZE_EDGE);
        let edge = match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, ..) => Some(ResizeDirection::West),
            (_, true, ..) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (.., true) => Some(ResizeDirection::South),
            _ => None,
        };
        if edge != self.edge {
            self.edge = edge;
            let cursor = match edge {
                Some(ResizeDirection::West | ResizeDirection::East) => CursorIcon::EwResize,
                Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
                Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
                Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => CursorIcon::NeswResize,
                None => CursorIcon::Default,
            };
            window.set_cursor(cursor);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = &self.surface {
            configure_surface(&surface, &self.gpu.device, &self.config);
        }
        self.dirty = true;
        self.queue_redraw();
    }

    // asks for a frame and remembers when, so a compositor that never sends it can be noticed
    fn queue_redraw(&mut self) {
        let Some(window) = &self.window else { return };
        self.redraw_pending_since.get_or_insert_with(Instant::now);
        window.request_redraw();
    }

    fn frame(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        objc2::rc::autoreleasepool(|_| self.frame_inner());
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        self.frame_inner();
    }

    fn frame_inner(&mut self) {
        let Some(window) = self.window.clone().filter(|_| !self.is_hidden()) else { return };
        let size = surface_size(&window);
        // skip drawing before any queue writes when minimised so staging buffers never pile up
        if size.width == 0 || size.height == 0 || window.is_minimized() == Some(true) {
            self.minimized = true;
            self.sync_background_state();
            return;
        }
        // acquire the swapchain image before pumping textures so occluded or lost frames never leak staging writes
        let (frame, suboptimal) = match self.surface.as_ref().map(|s| s.get_current_texture()) {
            Some(wgpu::CurrentSurfaceTexture::Success(t)) => (t, false),
            Some(wgpu::CurrentSurfaceTexture::Suboptimal(t)) => (t, true),
            Some(wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost) => {
                if let Some(surface) = &self.surface {
                    configure_surface(&surface, &self.gpu.device, &self.config);
                }
                self.dirty = true;
                return;
            }
            Some(wgpu::CurrentSurfaceTexture::Occluded) => {
                self.surface_occluded = true;
                self.sync_background_state();
                return;
            }
            Some(wgpu::CurrentSurfaceTexture::Timeout) => {
                if !self.focused {
                    self.surface_occluded = true;
                    self.sync_background_state();
                }
                return;
            }
            _ => return,
        };

        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let time = self.started.elapsed().as_secs_f32();

        if self.text.poll_fonts() {
            self.dirty = true;
        }
        self.shell.pump(&self.gpu, &mut self.renderer);
        let scale = window.scale_factor() as f32;
        let (lw, lh) = (size.width as f32 / scale, size.height as f32 / scale);
        self.shell.insets = safe_insets(&window);
        self.glide(dt);
        self.scene.begin(lw, lh, scale);
        self.ui.begin(time, dt);
        self.shell.frame(&mut self.ui, &mut self.scene, &mut self.text, time);
        if let Some(wv) = self.flow_web.as_mut() {
            wv.set_visible(false);
        }
        let ui_moving = self.ui.end() || self.fling.is_some();
        if system::MOBILE {
            self.after_touch_frame(&window);
        }
        self.sync_ime(&window);

        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let target = Some((&view, self.config.format, self.config.color_space));
        self.renderer.render(&self.gpu, &mut self.scene, &mut self.text, size.width, size.height, target);
        drop(view);
        window.pre_present_notify();
        self.gpu.queue.present(frame);
        if suboptimal {
            self.config.width = size.width.max(1);
            self.config.height = size.height.max(1);
            if let Some(surface) = &self.surface {
                configure_surface(&surface, &self.gpu.device, &self.config);
            }
        }
        self.shell.end_frame(&mut self.renderer);
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        self.post_frame_poll = Some(Instant::now() + POST_FRAME_POLL_DELAY);
        self.shell.maximized = window.is_maximized();
        self.shell.fullscreen = window.fullscreen().is_some();
        self.apply_window_request();

        if self.is_hidden() {
            self.dirty = false;
            self.next_wake = None;
            return;
        }

        if self.close_requested {
            self.dirty = true;
            self.next_wake = None;
            return;
        }
        let delay = if ui_moving { Some(Duration::ZERO) } else { self.shell.next_wakeup(&self.ui, time) };
        match delay {
            // lyrics ask for every frame even while unfocused, so the cap counts from when this frame started
            Some(delay) if delay.is_zero() => match self.frame_cap() {
                Some(cap) => self.next_wake = Some(now + cap),
                None => {
                    self.dirty = true;
                    self.next_wake = None;
                }
            },
            Some(delay) => self.next_wake = Some(Instant::now() + delay),
            None => self.next_wake = None,
        }
    }

    // how often live motion may draw when it shouldn't run at the screen's full rate, none when it can
    fn frame_cap(&self) -> Option<Duration> {
        (self.software || self.shell.is_restricted()).then_some(CAPPED_FRAME)
    }

    // carries out what the shell asked of the window, from a button, a shortcut, the tray or mpris
    fn apply_window_request(&mut self) {
        let Some(request) = self.shell.window_request.take() else { return };
        match (request, self.window.clone()) {
            (shell::WindowRequest::Close, _) => {
                if !self.close_to_tray() {
                    self.close_requested = true;
                }
            }
            (shell::WindowRequest::Quit, _) => self.close_requested = true,
            #[cfg(any(target_os = "linux", windows))]
            (shell::WindowRequest::Hide, _) => self.hide_to_tray(),
            #[cfg(any(target_os = "linux", windows))]
            (shell::WindowRequest::Show, _) => self.tray.pending_show = Some(self.shell.take_tray_activation_token()),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            (shell::WindowRequest::ToggleMiniPlayer, _) => self.pending_mini_toggle = true,
            // the rest come from buttons drawn on the window, so there's always one to act on
            (_, None) => {}
            (shell::WindowRequest::Minimize, Some(window)) => window.set_minimized(true),
            (shell::WindowRequest::ToggleMaximize, Some(window)) => {
                if window.fullscreen().is_some() {
                    window.set_fullscreen(None);
                } else {
                    window.set_maximized(!window.is_maximized());
                }
            }
            (shell::WindowRequest::ToggleFullscreen, Some(window)) => toggle_fullscreen(&window),
            (shell::WindowRequest::ExitFullscreen, Some(window)) => window.set_fullscreen(None),
        }
    }

    // closing hides the window to the tray instead when that's turned on, true when it did
    fn close_to_tray(&mut self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        if self.shell.should_close_to_tray() {
            self.hide_to_tray();
            return true;
        }
        false
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn toggle_mini_player(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(m) = self.mini.take() {
            m.save_prefs();
            return;
        }
        let prefs = shell::mini_player::MiniPrefs::load();
        let (def_mode, def_notch) = shell::mini_player::default_open_mode(&self.shell);
        let mode = if prefs.floating_w.is_some() || prefs.docked_notch { prefs.mode } else { def_mode };
        let docked_notch = if prefs.floating_w.is_some() { prefs.docked_notch } else { def_notch };
        let ears = shell::mini_player::notch_ears(&self.shell);
        let ear_total = if ears { shell::mini_player::EAR_R * 2.0 } else { 0.0 };
        let notch_h = shell::mini_player::notch_height(&self.shell);
        let sz = shell::mini_player::size_scale(&self.shell);
        let (default_w, default_h) = mode.size();
        let (default_min_w, default_min_h) = mode.min_size();
        let (w, h) = if docked_notch {
            ((shell::mini_player::NOTCH_W + ear_total) * sz, notch_h * sz)
        } else {
            (
                prefs.floating_w.unwrap_or(default_w * sz).max(default_min_w * sz),
                prefs.floating_h.unwrap_or(default_h * sz).max(default_min_h * sz),
            )
        };
        let (min_w, min_h) = if docked_notch {
            ((shell::mini_player::NOTCH_MIN_W + ear_total) * sz, notch_h * sz)
        } else {
            (default_min_w * sz, default_min_h * sz)
        };
        let attrs = WindowAttributes::default()
            .with_title("Mochy Mini Player")
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(min_w, min_h))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(!prefs.docked_notch)
            .with_window_level(if prefs.pinned {
                winit::window::WindowLevel::AlwaysOnTop
            } else {
                winit::window::WindowLevel::Normal
            })
            .with_window_icon(window_icon());
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                diag::log(&format!("Couldn't open mini player window ({e})."));
                return;
            }
        };
        if docked_notch {
            Running::position_mini_notch(&window, w, h, prefs.notch_x_frac);
        } else if let (Some(x), Some(y)) = (prefs.floating_x, prefs.floating_y) {
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let surface = match self.gpu.instance.create_surface(window.clone()) {
            Ok(s) => s,
            Err(e) => {
                diag::log(&format!("Couldn't create mini player surface ({e})."));
                return;
            }
        };
        let caps = surface.get_capabilities(&self.gpu.adapter);
        let format = self.config.format;
        let color_space = pick_color_space(&caps, format);
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else {
            caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto)
        };
        let size = surface_size(&window);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            desired_maximum_frame_latency: 1,
            view_formats: vec![],
        };
        configure_surface(&surface, &self.gpu.device, &config);
        self.mini = Some(MiniPlayerWindow {
            window,
            surface,
            config,
            ui: ui::Ui::default(),
            mode,
            show_queue: false,
            pinned: prefs.pinned,
            notch: shell::mini_player::NotchState {
                docked: docked_notch,
                expanded: false,
                leave_at: None,
                morph: if docked_notch { 0.0 } else { 1.0 },
                morph_vel: 0.0,
                notch_w: shell::mini_player::NOTCH_W + ear_total,
            },
            notch_x_frac: prefs.notch_x_frac,
            floating_x: prefs.floating_x,
            floating_y: prefs.floating_y,
            floating_w: prefs.floating_w,
            floating_h: prefs.floating_h,
            last_scale: sz,
            last_rgn: None,
            last_win_style: None,
            edge: None,
            lyric_motion: shell::mini_player::LyricMotion::default(),
            q_drag: shell::mini_player::QueueDrag::default(),
            stats_state: shell::mini_player::MiniStatsState::default(),
            last_frame: Instant::now(),
            #[cfg(target_os = "windows")]
            last_topmost: Instant::now(),
            dirty: true,
            next_wake: None,
        });
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn mini_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let Some(mini) = self.mini.as_mut() else { return };
        let scale = mini.window.scale_factor();
        match event {
            WindowEvent::CloseRequested => {
                if let Some(m) = self.mini.take() {
                    m.save_prefs();
                }
            }
            WindowEvent::Moved(pos) => {
                if mini.notch.docked {
                    // keep docked notch flush to the top edge while letting the user drag it horizontally
                    if let Some(monitor) = mini.window.current_monitor().or_else(|| mini.window.primary_monitor()) {
                        let mon_pos = monitor.position();
                        let mon_w = monitor.size().width.max(1) as f64;
                        let phys_w = mini.window.outer_size().width as f64;
                        let center_x = (pos.x - mon_pos.x) as f64 + phys_w * 0.5;
                        mini.notch_x_frac = (center_x / mon_w).clamp(0.08, 0.92);
                        if pos.y != mon_pos.y {
                            mini.window.set_outer_position(winit::dpi::PhysicalPosition::new(pos.x, mon_pos.y));
                        }
                    }
                } else {
                    mini.floating_x = Some(pos.x);
                    mini.floating_y = Some(pos.y);
                }
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    mini.config.width = size.width;
                    mini.config.height = size.height;
                    configure_surface(&mini.surface, &self.gpu.device, &mini.config);
                    if !mini.notch.docked {
                        mini.floating_w = Some((size.width as f64 / scale) as f32);
                        mini.floating_h = Some((size.height as f64 / scale) as f32);
                    }
                    mini.dirty = true;
                    mini.window.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = surface_size(&mini.window);
                if size.width > 0 && size.height > 0 {
                    mini.config.width = size.width;
                    mini.config.height = size.height;
                    configure_surface(&mini.surface, &self.gpu.device, &mini.config);
                    mini.dirty = true;
                    mini.window.request_redraw();
                }
            }
            WindowEvent::Focused(false) => {
                mini.q_drag = shell::mini_player::QueueDrag::default();
                #[cfg(target_os = "windows")]
                if mini.pinned {
                    mini.last_topmost = Instant::now();
                    Self::reassert_mini_topmost(&mini.window);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let sz = shell::mini_player::size_scale(&self.shell);
                let (lx, ly) = ((position.x / scale) as f32, (position.y / scale) as f32);
                let (x, y) = (lx / sz, ly / sz);
                mini.ui.input.moved(x, y);
                if mini.notch.docked {
                    if mini.edge.take().is_some() {
                        mini.window.set_cursor(CursorIcon::Default);
                    }
                    if mini.notch.on_pointer_inside(shell::mini_player::hover_expand(&self.shell)) {
                        mini.window.request_redraw();
                    }
                } else {
                    let inner = mini.window.inner_size();
                    let (w, h) = (inner.width as f32 / scale as f32, inner.height as f32 / scale as f32);
                    let edge = match (lx < RESIZE_EDGE, lx > w - RESIZE_EDGE, ly < RESIZE_EDGE, ly > h - RESIZE_EDGE) {
                        (true, _, true, _) => Some(ResizeDirection::NorthWest),
                        (_, true, true, _) => Some(ResizeDirection::NorthEast),
                        (true, _, _, true) => Some(ResizeDirection::SouthWest),
                        (_, true, _, true) => Some(ResizeDirection::SouthEast),
                        (true, ..) => Some(ResizeDirection::West),
                        (_, true, ..) => Some(ResizeDirection::East),
                        (_, _, true, _) => Some(ResizeDirection::North),
                        (.., true) => Some(ResizeDirection::South),
                        _ => None,
                    };
                    if edge != mini.edge {
                        mini.edge = edge;
                        let cursor = match edge {
                            Some(ResizeDirection::West | ResizeDirection::East) => CursorIcon::EwResize,
                            Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
                            Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
                            Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => CursorIcon::NeswResize,
                            None => CursorIcon::Default,
                        };
                        mini.window.set_cursor(cursor);
                    }
                }
                mini.dirty = true;
            }
            WindowEvent::CursorLeft { .. } => {
                mini.ui.input.left();
                if mini.edge.take().is_some() {
                    mini.window.set_cursor(CursorIcon::Default);
                }
                let busy = mini.ui.dragging(ui::id("mini-seek")) || mini.q_drag.dragging.is_some();
                if !busy {
                    mini.q_drag = shell::mini_player::QueueDrag::default();
                }
                // verify with real OS cursor position so resize/track-change spurious CursorLeft never snaps shut
                if Self::real_cursor_in_window(&mini.window) != Some(true) {
                    let at = Instant::now();
                    mini.notch.on_pointer_outside(at, busy);
                    if mini.notch.leave_at.is_some() {
                        mini.next_wake = Some(at + shell::mini_player::collapse_delay(&self.shell));
                    }
                }
                mini.dirty = true;
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let down = state == ElementState::Pressed;
                if down && !mini.notch.docked {
                    if let Some(edge) = mini.edge {
                        let _ = mini.window.drag_resize_window(edge);
                        return;
                    }
                }
                // when hover auto-expand is off, clicking the collapsed notch expands it
                if down && mini.notch.docked && !mini.notch.expanded && !shell::mini_player::hover_expand(&self.shell) {
                    mini.notch.expanded = true;
                    mini.notch.leave_at = None;
                    mini.dirty = true;
                    mini.window.request_redraw();
                    return;
                }
                let on_drag = down
                    && mini.ui.input.pointer.is_some_and(|(x, y)| shell::mini_player::is_drag_area(&mini.ui, x, y));
                if on_drag {
                    let _ = mini.window.drag_window();
                } else {
                    mini.ui.pointer_button(down);
                    mini.window.request_redraw();
                }
                mini.dirty = true;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy, direct, _) = map_scroll_delta(delta, scale, cfg!(target_os = "linux"));
                mini.ui.input.scrolled(dx, dy, direct);
                mini.dirty = true;
            }
            WindowEvent::RedrawRequested => {
                self.mini_frame(event_loop);
            }
            _ => {}
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn mini_frame(&mut self, event_loop: &ActiveEventLoop) {
        let Some(mini) = self.mini.as_mut() else { return };
        let window = mini.window.clone();
        let size = surface_size(&window);
        if size.width == 0 || size.height == 0 || window.is_minimized() == Some(true) {
            return;
        }
        let (frame, suboptimal) = match mini.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => (t, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => (t, true),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                configure_surface(&mini.surface, &self.gpu.device, &mini.config);
                mini.dirty = true;
                return;
            }
            _ => return,
        };

        let now = Instant::now();
        let dt = (now - mini.last_frame).as_secs_f32().min(0.05);
        mini.last_frame = now;
        let time = self.started.elapsed().as_secs_f32();

        let sz = shell::mini_player::size_scale(&self.shell);
        let notch_h = shell::mini_player::notch_height(&self.shell);
        if (sz - mini.last_scale).abs() > 0.005 {
            mini.last_scale = sz;
            let (def_w, def_h) = mini.mode.size();
            let (min_w, min_h) = mini.mode.min_size();
            if mini.notch.docked {
                let ear_total = if shell::mini_player::notch_ears(&self.shell) {
                    shell::mini_player::EAR_R * 2.0
                } else {
                    0.0
                };
                mini.window.set_min_inner_size(Some(LogicalSize::new(
                    (shell::mini_player::NOTCH_MIN_W + ear_total) * sz,
                    notch_h * sz,
                )));
            } else {
                mini.window.set_min_inner_size(Some(LogicalSize::new(min_w * sz, min_h * sz)));
                let _ = mini.window.request_inner_size(LogicalSize::new(def_w * sz, def_h * sz));
            }
            mini.last_rgn = None;
        }

        // integrate unconditionally stable Dynamic Island spring morph
        let desired_nw = shell::mini_player::desired_notch_width(&self.shell);
        let morphing = mini.notch.step_spring(dt, desired_nw);
        if mini.notch.docked {
            let (exp_w, exp_h) = mini.mode.size();
            let ear_total = if shell::mini_player::notch_ears(&self.shell) {
                shell::mini_player::EAR_R * 2.0
            } else {
                0.0
            };
            let exp_total_w = exp_w + ear_total;
            let t = mini.notch.morph.clamp(0.0, 1.02);
            let cur_w = (mini.notch.notch_w + (exp_total_w - mini.notch.notch_w) * t).max(shell::mini_player::NOTCH_MIN_W) * sz;
            let cur_h = (notch_h + (exp_h - notch_h) * t).max(notch_h) * sz;
            Running::position_mini_notch(&window, cur_w, cur_h, mini.notch_x_frac);
        }

        self.shell.pump(&self.gpu, &mut self.renderer);
        let phys_scale = window.scale_factor() as f32;
        let eff_scale = phys_scale * sz;
        let (lw, lh) = (size.width as f32 / eff_scale, size.height as f32 / eff_scale);

        // clip the native Windows HWND silhouette so rounded corners and concave notch ears have zero black artifacts
        #[cfg(target_os = "windows")]
        {
            let ears = mini.notch.docked && shell::mini_player::notch_ears(&self.shell);
            let m = if mini.notch.docked { mini.notch.morph.clamp(0.0, 1.0) } else { 1.0 };
            let r_logical = if mini.notch.docked {
                16.0 + (shell::mini_player::WIN_RADIUS - 16.0) * m
            } else {
                shell::mini_player::WIN_RADIUS
            };
            let r_px = (r_logical * eff_scale).round() as i32;
            let ear_px = if ears {
                (shell::mini_player::EAR_R * eff_scale).round() as i32
            } else {
                0
            };
            let key = (size.width as i32, size.height as i32, mini.notch.docked, ears, r_px, ear_px);
            if mini.last_rgn != Some(key) {
                Self::apply_mini_window_region(&window, size.width as i32, size.height as i32, mini.notch.docked, ears, r_px, ear_px);
                mini.last_rgn = Some(key);
            }

            let alpha_u8 = (shell::mini_player::opacity(&self.shell) * 255.0).round().clamp(153.0, 255.0) as u8;
            let hide_tb = shell::mini_player::hide_taskbar(&self.shell);
            let ghost = shell::mini_player::click_through(&self.shell);
            let style_key = (alpha_u8, hide_tb, ghost);
            if mini.last_win_style != Some(style_key) {
                Self::apply_mini_window_style(&window, alpha_u8, hide_tb, ghost);
                mini.last_win_style = Some(style_key);
            }
        }

        self.scene.begin(lw, lh, eff_scale);
        mini.ui.begin(time, dt);
        let action = shell::mini_player::draw(
            &mut self.shell,
            &mut mini.ui,
            &mut self.scene,
            &mut self.text,
            mini.mode,
            mini.show_queue,
            mini.pinned,
            mini.notch.docked,
            mini.notch.morph,
            &mut mini.lyric_motion,
            &mut mini.q_drag,
            mini.stats_state,
            time,
        );
        mini.stats_state.scroll_queue_to_now = false;
        let ui_moving = mini.ui.end();

        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let target = Some((&view, mini.config.format, mini.config.color_space));
        self.renderer.render(&self.gpu, &mut self.scene, &mut self.text, size.width, size.height, target);
        drop(view);
        window.pre_present_notify();
        self.gpu.queue.present(frame);
        if suboptimal {
            mini.config.width = size.width.max(1);
            mini.config.height = size.height.max(1);
            configure_surface(&mini.surface, &self.gpu.device, &mini.config);
        }
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);

        match action {
            shell::mini_player::MiniAction::Close => {
                if let Some(m) = self.mini.take() {
                    m.save_prefs();
                }
                return;
            }
            shell::mini_player::MiniAction::ExpandToMain => {
                self.raise_window(event_loop, None);
                if let Some(m) = self.mini.take() {
                    m.save_prefs();
                }
                return;
            }
            shell::mini_player::MiniAction::OpenDetails | shell::mini_player::MiniAction::OpenNowPlaying => {
                self.raise_window(event_loop, None);
                self.dirty = true;
            }
            shell::mini_player::MiniAction::ToggleMode => {
                if let Some(m) = self.mini.as_mut() {
                    m.mode = m.mode.toggled();
                    let (w, h) = m.mode.size();
                    let (min_w, min_h) = m.mode.min_size();
                    m.window.set_min_inner_size(Some(LogicalSize::new(min_w, min_h)));
                    if m.notch.docked {
                        m.notch.expanded = true;
                        Running::position_mini_notch(&m.window, w + shell::mini_player::EAR_R * 2.0, h, m.notch_x_frac);
                    } else {
                        m.floating_w = Some(w);
                        m.floating_h = Some(h);
                        let _ = m.window.request_inner_size(LogicalSize::new(w, h));
                    }
                    m.save_prefs();
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::SetPanel(show_queue) => {
                if let Some(m) = self.mini.as_mut() {
                    if show_queue && !m.show_queue {
                        m.stats_state.scroll_queue_to_now = true;
                    }
                    m.show_queue = show_queue;
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::ToggleStatScore => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_score = !m.stats_state.show_score;
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::ToggleStatTime => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_time = !m.stats_state.show_time;
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::ToggleStatSize => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_size = !m.stats_state.show_size;
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::ToggleAddMenu => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_add_menu = !m.stats_state.show_add_menu;
                    if m.stats_state.show_add_menu {
                        m.stats_state.show_src_menu = false;
                    }
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::CloseAddMenu => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_add_menu = false;
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::ToggleSrcMenu => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_src_menu = !m.stats_state.show_src_menu;
                    if m.stats_state.show_src_menu {
                        m.stats_state.show_add_menu = false;
                    }
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::CloseSrcMenu => {
                if let Some(m) = self.mini.as_mut() {
                    m.stats_state.show_src_menu = false;
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::TogglePin => {
                if let Some(m) = self.mini.as_mut() {
                    m.pinned = !m.pinned;
                    let level = if m.pinned {
                        winit::window::WindowLevel::AlwaysOnTop
                    } else {
                        winit::window::WindowLevel::Normal
                    };
                    m.window.set_window_level(level);
                    m.save_prefs();
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::ToggleNotch => {
                if let Some(m) = self.mini.as_mut() {
                    m.notch.docked = !m.notch.docked;
                    m.notch.leave_at = None;
                    m.notch.morph_vel = 0.0;
                    if m.notch.docked {
                        m.notch.expanded = false;
                        m.notch.morph = 1.0;
                        m.pinned = true;
                        m.window.set_window_level(winit::window::WindowLevel::AlwaysOnTop);
                        m.window.set_resizable(false);
                        m.window.set_min_inner_size(Some(LogicalSize::new(
                            shell::mini_player::NOTCH_MIN_W + shell::mini_player::EAR_R * 2.0,
                            shell::mini_player::NOTCH_H,
                        )));
                    } else {
                        m.notch.expanded = false;
                        m.notch.morph = 1.0;
                        let (w, h) = m.mode.size();
                        let (min_w, min_h) = m.mode.min_size();
                        m.window.set_resizable(true);
                        m.window.set_min_inner_size(Some(LogicalSize::new(min_w, min_h)));
                        let fw = m.floating_w.unwrap_or(w).max(min_w);
                        let fh = m.floating_h.unwrap_or(h).max(min_h);
                        let _ = m.window.request_inner_size(LogicalSize::new(fw, fh));
                        if let (Some(fx), Some(fy)) = (m.floating_x, m.floating_y) {
                            m.window.set_outer_position(winit::dpi::PhysicalPosition::new(fx, fy));
                        }
                    }
                    m.save_prefs();
                    m.dirty = true;
                }
            }
            shell::mini_player::MiniAction::None => {}
        }

        // mirror any state change back to the main window immediately so both stay in sync
        self.dirty = true;
        if let Some(m) = self.mini.as_mut() {
            let mut wake = if morphing {
                Some(now + Duration::from_millis(24))
            } else if ui_moving {
                Some(now + Duration::from_millis(16))
            } else {
                shell::mini_player::next_wakeup(&self.shell).map(|d| now + d)
            };
            if m.notch.docked && m.notch.expanded {
                let poll_at = match m.notch.leave_at {
                    Some(at) => (at + shell::mini_player::collapse_delay(&self.shell)).min(now + Duration::from_millis(80)),
                    None => now + Duration::from_millis(80),
                };
                wake = Some(match wake {
                    Some(cur) => cur.min(poll_at),
                    None => poll_at,
                });
            } else if let Some(leave_at) = m.notch.leave_at {
                let collapse_at = leave_at + shell::mini_player::collapse_delay(&self.shell);
                wake = Some(match wake {
                    Some(cur) => cur.min(collapse_at),
                    None => collapse_at,
                });
            }
            m.next_wake = wake;
        }
    }

    // brings the existing window back to the front when a second launch hands off to this one
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn raise_window(&mut self, event_loop: &ActiveEventLoop, token: Option<String>) {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.show_window(event_loop, token);
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (event_loop, token);
            if let Some(window) = self.window.clone() {
                window.set_visible(true);
                window.set_minimized(false);
                window.focus_window();
                self.minimized = false;
                self.os_occluded = false;
                self.surface_occluded = false;
                self.sync_background_state();
                self.dirty = true;
                self.queue_redraw();
            }
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
fn position_mini_notch(window: &Window, lw: f32, lh: f32, x_frac: f64) {
    let scale = window.scale_factor();
    let phys_w = (lw as f64 * scale).round() as i32;
    let phys_h = (lh as f64 * scale).round() as i32;
    let cur = window.inner_size();
    // only request an OS resize when physical dimensions actually changed by >= 2px to avoid DX12 swapchain thrashing
    if (cur.width as i32 - phys_w).abs() >= 2 || (cur.height as i32 - phys_h).abs() >= 2 {
        let _ = window.request_inner_size(LogicalSize::new(lw, lh));
    }
    if let Some(monitor) = window.current_monitor().or_else(|| window.primary_monitor()) {
        let mon_pos = monitor.position();
        let mon_size = monitor.size();
        let mon_w = mon_size.width as i32;
        let desired_center = (mon_w as f64 * x_frac.clamp(0.0, 1.0)).round() as i32;
        let x = mon_pos.x + (desired_center - phys_w / 2).clamp(0, (mon_w - phys_w).max(0));
        let cur_pos = window.outer_position().unwrap_or(winit::dpi::PhysicalPosition::new(x, mon_pos.y));
        if (cur_pos.x - x).abs() >= 2 || (cur_pos.y - mon_pos.y).abs() >= 2 {
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, mon_pos.y));
        }
    }
}

// queries the real OS cursor against the window's bounding rect (immune to spurious Windows CursorLeft on resize/track-change)
#[cfg(target_os = "windows")]
fn real_cursor_in_window(window: &Window) -> Option<bool> {
    let hwnd = window_hwnd(window)?;
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn GetWindowRect(hwnd: *mut std::ffi::c_void, rect: *mut Rect) -> i32;
    }
    unsafe {
        let mut pt = Point { x: 0, y: 0 };
        let mut rc = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        if GetCursorPos(&mut pt) != 0 && GetWindowRect(hwnd, &mut rc) != 0 {
            Some(pt.x >= rc.left && pt.x <= rc.right && pt.y >= rc.top && pt.y <= rc.bottom)
        } else {
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
fn real_cursor_in_window(_window: &Window) -> Option<bool> {
    None
}

// clips the windows hwnd to the exact rounded card or concave-ear notch silhouette (eliminates black corners & enables click-through in cutouts)
#[cfg(target_os = "windows")]
fn apply_mini_window_region(window: &Window, pw: i32, ph: i32, docked_notch: bool, ears: bool, r_px: i32, ear_px: i32) {
    let Some(hwnd) = window_hwnd(window) else { return };
    if pw <= 0 || ph <= 0 {
        return;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> isize;
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
        fn CreateEllipticRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
        fn CombineRgn(dst: isize, src1: isize, src2: isize, mode: i32) -> i32;
        fn DeleteObject(obj: isize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowRgn(hwnd: *mut std::ffi::c_void, hrgn: isize, redraw: i32) -> i32;
    }
    const RGN_OR: i32 = 2;
    const RGN_DIFF: i32 = 4;

    unsafe {
        let rgn = if docked_notch && ears {
            let r = r_px.max(2);
            let e = ear_px.max(0);
            // center pill with flat top edge (top extended above 0) and rounded bottom corners
            let body = CreateRoundRectRgn(e, -r, pw - e + 1, ph + 1, r * 2, r * 2);
            if e > 0 {
                let top_strip = CreateRectRgn(0, 0, pw + 1, e + 1);
                CombineRgn(body, body, top_strip, RGN_OR);
                DeleteObject(top_strip);

                let left_cut = CreateEllipticRgn(-e, 0, e + 1, e * 2 + 1);
                CombineRgn(body, body, left_cut, RGN_DIFF);
                DeleteObject(left_cut);

                let right_cut = CreateEllipticRgn(pw - e, 0, pw + e + 1, e * 2 + 1);
                CombineRgn(body, body, right_cut, RGN_DIFF);
                DeleteObject(right_cut);
            }
            body
        } else {
            let d = (r_px.max(2)) * 2;
            CreateRoundRectRgn(0, 0, pw + 1, ph + 1, d, d)
        };
        if rgn != 0 {
            // SetWindowRgn takes ownership of the HRGN on success
            if SetWindowRgn(hwnd, rgn, 1) == 0 {
                DeleteObject(rgn);
            }
        }
    }
}

// registers Ctrl+Alt+M (toggle mini player) and Ctrl+Alt+G (toggle click-through ghost mode) globally on Windows
#[cfg(target_os = "windows")]
fn spawn_global_hotkeys(wake: backend::Wake) -> Arc<std::sync::atomic::AtomicU8> {
    let pending = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let flag = pending.clone();
    std::thread::Builder::new()
        .name("mochy-hotkeys".into())
        .spawn(move || {
            #[repr(C)]
            struct Point {
                x: i32,
                y: i32,
            }
            #[repr(C)]
            struct Msg {
                hwnd: *mut std::ffi::c_void,
                message: u32,
                wparam: usize,
                lparam: isize,
                time: u32,
                pt: Point,
            }
            #[link(name = "user32")]
            extern "system" {
                fn RegisterHotKey(hwnd: *mut std::ffi::c_void, id: i32, mods: u32, vk: u32) -> i32;
                fn UnregisterHotKey(hwnd: *mut std::ffi::c_void, id: i32) -> i32;
                fn GetMessageW(msg: *mut Msg, hwnd: *mut std::ffi::c_void, min: u32, max: u32) -> i32;
            }
            const MOD_ALT: u32 = 0x0001;
            const MOD_CONTROL: u32 = 0x0002;
            const MOD_NOREPEAT: u32 = 0x4000;
            const VK_M: u32 = 0x4D;
            const VK_G: u32 = 0x47;
            const WM_HOTKEY: u32 = 0x0312;
            const HK_MINI: i32 = 1;
            const HK_GHOST: i32 = 2;

            unsafe {
                let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
                let ok_m = RegisterHotKey(std::ptr::null_mut(), HK_MINI, mods, VK_M) != 0;
                let ok_g = RegisterHotKey(std::ptr::null_mut(), HK_GHOST, mods, VK_G) != 0;
                if !ok_m && !ok_g {
                    return;
                }
                let mut msg = std::mem::zeroed::<Msg>();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    if msg.message == WM_HOTKEY {
                        let bit = match msg.wparam as i32 {
                            HK_MINI => 1u8,
                            HK_GHOST => 2u8,
                            _ => 0u8,
                        };
                        if bit != 0 {
                            flag.fetch_or(bit, std::sync::atomic::Ordering::Release);
                            wake();
                        }
                    }
                }
                if ok_m {
                    UnregisterHotKey(std::ptr::null_mut(), HK_MINI);
                }
                if ok_g {
                    UnregisterHotKey(std::ptr::null_mut(), HK_GHOST);
                }
            }
        })
        .ok();
    pending
}

// re-asserts HWND_TOPMOST without stealing focus so the pinned notch stays above the Windows taskbar even after taskbar clicks
#[cfg(target_os = "windows")]
fn reassert_mini_topmost(window: &Window) {
    let Some(hwnd) = window_hwnd(window) else { return };
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(hwnd: *mut std::ffi::c_void, after: *mut std::ffi::c_void, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    const HWND_TOPMOST: *mut std::ffi::c_void = -1isize as *mut std::ffi::c_void;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_ASYNCWINDOWPOS: u32 = 0x4000;
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

// applies Win32 extended styles for opacity, hiding from taskbar/Alt+Tab, and click-through ghost mode
#[cfg(target_os = "windows")]
fn apply_mini_window_style(window: &Window, alpha: u8, hide_taskbar: bool, click_through: bool) {
    let Some(hwnd) = window_hwnd(window) else { return };
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongW(hwnd: *mut std::ffi::c_void, index: i32) -> i32;
        fn SetWindowLongW(hwnd: *mut std::ffi::c_void, index: i32, val: i32) -> i32;
        fn SetLayeredWindowAttributes(hwnd: *mut std::ffi::c_void, key: u32, alpha: u8, flags: u32) -> i32;
        fn SetWindowPos(hwnd: *mut std::ffi::c_void, after: *mut std::ffi::c_void, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_LAYERED: i32 = 0x0008_0000;
    const WS_EX_TRANSPARENT: i32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: i32 = 0x0000_0080;
    const WS_EX_APPWINDOW: i32 = 0x0004_0000;
    const LWA_ALPHA: u32 = 0x0000_0002;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    unsafe {
        let mut ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        ex |= WS_EX_LAYERED;
        if click_through {
            ex |= WS_EX_TRANSPARENT;
        } else {
            ex &= !WS_EX_TRANSPARENT;
        }
        if hide_taskbar {
            ex |= WS_EX_TOOLWINDOW;
            ex &= !WS_EX_APPWINDOW;
        } else {
            ex &= !WS_EX_TOOLWINDOW;
        }
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex);
        SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
        // flush extended style change immediately so toggling click-through OFF restores mouse input right away
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

// closes the window and keeps the music going, and wayland, which can't hide a window, has it destroyed and rebuilt on show
    #[cfg(any(target_os = "linux", windows))]
    fn hide_to_tray(&mut self) {
        let Some(window) = self.window.take() else { return };
        self.remember_window(&window);
        self.edge = None;
        self.chrome_pressed = None;
        self.modifiers = ModifiersState::empty();
        self.redraw_pending_since = None;
        self.frame_stalled = false;
        self.next_wake = None;
        self.tray.hidden = true;
        #[cfg(target_os = "linux")]
        if is_wayland(&window) {
            // the surface goes first so wgpu lets go of the wayland surface before the window under it is destroyed
            self.surface = None;
        } else {
            window.set_visible(false);
            self.window = Some(window);
        }
        #[cfg(windows)]
        {
            window.set_visible(false);
            self.window = Some(window);
        }
        self.sync_background_state();
        self.shell.set_tray_window_visible(false);
    }

    // brings the window back from the tray or a minimise, building a new one where wayland's had to go
    #[cfg(any(target_os = "linux", windows))]
    fn show_window(&mut self, event_loop: &ActiveEventLoop, token: Option<String>) {
        #[cfg(not(target_os = "linux"))]
        let _ = (event_loop, token);
        if let Some(window) = self.window.clone() {
            #[cfg(windows)]
            {
                window.set_visible(true);
                window.set_minimized(false);
                window.focus_window();
                self.shown();
                return;
            }
            #[cfg(target_os = "linux")]
            {
            let wayland = is_wayland(&window);
            // a minimised wayland window can't take focus, but a new one carrying the tray's activation token can
            if !(wayland && self.frame_stalled && token.is_some()) {
                window.set_visible(true);
                window.set_minimized(false);
                window.focus_window();
                if wayland {
                    window.request_user_attention(Some(winit::window::UserAttentionType::Critical));
                }
                self.shown();
                return;
            }
            self.remember_window(&window);
            self.surface = None;
            self.window = None;
            }
        }
        #[cfg(target_os = "linux")]
        {
        let mut attrs = window_attributes().with_maximized(self.tray.maximized);
        if let Some(size) = self.tray.size {
            attrs = attrs.with_inner_size(size);
        }
        if let Some(token) = token {
            use winit::platform::startup_notify::WindowAttributesExtStartupNotify;
            attrs = attrs.with_activation_token(winit::window::ActivationToken::from_raw(token));
        }
        match event_loop.create_window(attrs) {
            Ok(window) => self.window = Some(Arc::new(window)),
            Err(e) => return diag::log(&format!("couldn't bring the window back ({e})")),
        }
        if let Err(e) = self.attach_surface() {
            diag::log(&e);
        }
        self.last_frame = Instant::now();
        self.shown();
        }
    }

    // the window is on screen again, so drawing picks up where it left off
    #[cfg(any(target_os = "linux", windows))]
    fn shown(&mut self) {
        self.tray.hidden = false;
        self.minimized = false;
        self.os_occluded = false;
        self.surface_occluded = false;
        self.frame_stalled = false;
        self.redraw_pending_since = None;
        self.sync_background_state();
        self.shell.set_tray_window_visible(true);
        self.dirty = true;
        self.queue_redraw();
    }

    // the size and maximised state to rebuild the window with, the unmaximised size so restoring later still works
    #[cfg(any(target_os = "linux", windows))]
    fn remember_window(&mut self, window: &Window) {
        self.tray.maximized = window.is_maximized();
        let size = window.inner_size();
        if !self.tray.maximized && size.width > 0 && size.height > 0 {
            let scale = window.scale_factor();
            self.tray.size = Some(LogicalSize::new((size.width as f64 / scale) as f32, (size.height as f64 / scale) as f32));
        }
    }
}

// asks the os allocator to hand back freed heap pages when entering the background
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn os_trim_memory() {
    extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    unsafe {
        let _ = malloc_trim(0);
    }
}

// the raw window handle windows' media controls hang off this window
#[cfg(target_os = "windows")]
fn window_hwnd(window: &Window) -> Option<*mut std::ffi::c_void> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    }
}

// asks windows to trim unused working set pages while minimised or unfocused
#[cfg(target_os = "windows")]
fn os_trim_memory() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn SetProcessWorkingSetSize(process: *mut core::ffi::c_void, min_size: usize, max_size: usize) -> i32;
    }
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

// how a window's surface is set up, the same for the app and the setup window
fn surface_config(surface: &wgpu::Surface<'_>, gpu: &gfx::Gpu, size: winit::dpi::PhysicalSize<u32>) -> Result<wgpu::SurfaceConfiguration, String> {
    let caps = surface.get_capabilities(&gpu.adapter);
    let format = pick_surface_format(&caps).ok_or("This window can't be drawn into.")?;
    Ok(wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        color_space: pick_color_space(&caps, format),
        width: size.width.max(1),
        height: size.height.max(1),
        present_mode: wgpu::PresentMode::AutoVsync,
        // double-buffered swapchain on macos/linux avoids holding a third full-resolution retina/vulkan drawable in ram
        desired_maximum_frame_latency: if cfg!(any(target_os = "macos", target_os = "linux")) { 1 } else { 2 },
        alpha_mode: pick_alpha_mode(&caps),
        view_formats: vec![],
    })
}

// wraps surface reconfiguration in an autorelease pool on apple platforms so resize drawables release immediately
fn configure_surface(surface: &wgpu::Surface<'_>, device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    objc2::rc::autoreleasepool(|_| surface.configure(device, config));
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    surface.configure(device, config);
}

// asks darwin libmalloc to release freed magazine pages back to the vm when trimming caches or going idle
#[cfg(any(target_os = "macos", target_os = "ios"))]
fn os_trim_memory() {
    extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut core::ffi::c_void, goal: usize);
    }
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "ios", all(target_os = "linux", target_env = "gnu"))))]
fn os_trim_memory() {}

// glibc gives every busy thread its own heap and holds on to big freed buffers, so ram on linux climbed far past what the app was really using
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_allocator() {
    const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
    const M_ARENA_MAX: std::ffi::c_int = -8;
    extern "C" {
        fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
    }
    // two heaps for the whole app, and covers, video frames and songs past 256 kib get their own mapping that goes straight back on free
    unsafe {
        let _ = mallopt(M_ARENA_MAX, 2);
        let _ = mallopt(M_MMAP_THRESHOLD, 256 * 1024);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn tune_allocator() {}

// wayland has an xdg toplevel behind every window, x11 never does
#[cfg(target_os = "linux")]
fn is_wayland(window: &Window) -> bool {
    use winit::platform::wayland::WindowExtWayland;
    window.xdg_toplevel().is_some()
}

// the window's look on each system, the same for the first window and one rebuilt after the tray hid it
fn window_attributes() -> WindowAttributes {
    let attrs = Window::default_attributes()
        .with_title("Mochy")
        .with_inner_size(LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT))
        .with_min_inner_size(LogicalSize::new(MIN_WIDTH, MIN_HEIGHT));
    // the mac keeps its own traffic lights, sitting on top of our content
    #[cfg(target_os = "macos")]
    let attrs = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs.with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true)
    };
    // windows and linux draw their own window buttons, so the system's title bar goes, and the taskbar gets the app's icon
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    let attrs = attrs.with_decorations(false).with_window_icon(window_icon());
    // wayland's app id and x11's window class both say mochy, so the desktop matches the window to mochy.desktop
    #[cfg(target_os = "linux")]
    let attrs = {
        use winit::platform::wayland::WindowAttributesExtWayland;
        attrs.with_name("mochy", "mochy")
    };
    #[cfg(target_os = "windows")]
    let attrs = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs.with_undecorated_shadow(true)
    };
    attrs
}

// the size to draw at, which on an iphone is the whole screen even though winit's inner size leaves out the notch and home bar
fn surface_size(window: &Window) -> winit::dpi::PhysicalSize<u32> {
    if cfg!(target_os = "ios") {
        window.outer_size()
    } else {
        window.inner_size()
    }
}

// how much of each edge the notch, status bar and home bar keep, in points, which winit gives as the safe area inside the screen
#[cfg(target_os = "ios")]
fn safe_insets(window: &Window) -> shell::Insets {
    let (Ok(safe), Ok(screen)) = (window.inner_position(), window.outer_position()) else { return shell::Insets::default() };
    let (inner, outer, scale) = (window.inner_size(), window.outer_size(), window.scale_factor() as f32);
    let left = (safe.x - screen.x) as f32 / scale;
    let top = (safe.y - screen.y) as f32 / scale;
    shell::Insets {
        top,
        left,
        right: (outer.width as f32 - inner.width as f32) / scale - left,
        bottom: (outer.height as f32 - inner.height as f32) / scale - top,
    }
}

#[cfg(not(target_os = "ios"))]
fn safe_insets(_window: &Window) -> shell::Insets {
    shell::Insets::default()
}

// switches the window into real os fullscreen (native space on mac, borderless monitor fill on windows and linux)
fn toggle_fullscreen(window: &Window) {
    if window.fullscreen().is_some() {
        window.set_fullscreen(None);
    } else {
        window.set_fullscreen(Some(Fullscreen::Borderless(None)));
    }
}

// the iphone keeps every app in its own folder, so the library goes in its application support, and songs need the playback audio session
#[cfg(target_os = "ios")]
mod ios {
    use objc2_avf_audio::{AVAudioSession, AVAudioSessionCategoryPlayback};

    pub fn prepare() {
        if let Some(home) = std::env::var_os("HOME") {
            let support = std::path::PathBuf::from(home).join("Library").join("Application Support");
            let _ = std::fs::create_dir_all(&support);
            std::env::set_var("MOCHY_DATA_DIR", support);
        }
        start_audio_session();
    }

    // playback keeps songs going with the screen locked and through the silent switch, like any music app
    fn start_audio_session() {
        let session = unsafe { AVAudioSession::sharedInstance() };
        if let Some(category) = unsafe { AVAudioSessionCategoryPlayback } {
            let _ = unsafe { session.setCategory_error(category) };
        }
        let _ = unsafe { session.setActive_error(true) };
    }
}

// macos naps apps whose windows are hidden, which held back the next song, so an activity held while playing keeps it awake
#[cfg(target_os = "macos")]
mod mac_activity {
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_foundation::{NSActivityOptions, NSObjectProtocol, NSProcessInfo, NSString};

    #[derive(Default)]
    pub struct Awake {
        token: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    }

    impl Awake {
        pub fn set(&mut self, on: bool) {
            match (on, self.token.is_some()) {
                (true, false) => {
                    let info = NSProcessInfo::processInfo();
                    let reason = NSString::from_str("Playing music");
                    self.token = Some(info.beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &reason));
                }
                (false, true) => {
                    if let Some(token) = self.token.take() {
                        unsafe { NSProcessInfo::processInfo().endActivity(&token) };
                    }
                }
                _ => {}
            }
        }
    }
}

// gives the window macos finder's unified toolbar traffic-light inset without showing a separator line
#[cfg(target_os = "macos")]
fn style_macos_window(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowDidExitFullScreenNotification, NSWindowWillEnterFullScreenNotification};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return };
    let view: &NSView = unsafe { &*(appkit.ns_view.as_ptr() as *const NSView) };
    let Some(ns_window) = view.window() else { return };
    set_finder_toolbar(&ns_window, true);
    // in fullscreen the empty toolbar drops down with the menu bar as a blank gray strip over the rail, so it steps aside there
    unsafe {
        on_fullscreen_change(&ns_window, NSWindowWillEnterFullScreenNotification, false);
        on_fullscreen_change(&ns_window, NSWindowDidExitFullScreenNotification, true);
    }
}

// puts the empty unified toolbar that insets the traffic lights on the window, or takes it off
#[cfg(target_os = "macos")]
fn set_finder_toolbar(ns_window: &objc2_app_kit::NSWindow, on: bool) {
    use objc2::MainThreadOnly;
    use objc2_app_kit::{NSToolbar, NSWindowToolbarStyle};

    if !on {
        ns_window.setToolbar(None);
        return;
    }
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), objc2_foundation::ns_string!("mochy-toolbar"));
    ns_window.setToolbar(Some(&toolbar));
    ns_window.setToolbarStyle(NSWindowToolbarStyle::Unified);
}

// turns the toolbar on or off whenever this window posts the given fullscreen notification
#[cfg(target_os = "macos")]
unsafe fn on_fullscreen_change(ns_window: &objc2_app_kit::NSWindow, name: &objc2_foundation::NSNotificationName, toolbar: bool) {
    use objc2_app_kit::NSWindow;
    use objc2_foundation::{NSNotification, NSNotificationCenter};

    let block = block2::RcBlock::new(move |note: std::ptr::NonNull<NSNotification>| {
        let Some(window) = note.as_ref().object().and_then(|o| o.downcast::<NSWindow>().ok()) else { return };
        set_finder_toolbar(&window, toolbar);
    });
    let token = NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(name), Some(ns_window), None, &block);
    // the window lives as long as the app, so the observer is kept for good rather than removed
    std::mem::forget(token);
}

// the app's icon for the taskbar and window switcher on windows and linux
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn window_icon() -> Option<winit::window::Icon> {
    let decoded = image::load_from_memory(include_bytes!("../assets/app-icons/128x128@2x.png")).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    winit::window::Icon::from_rgba(decoded.into_raw(), w, h).ok()
}

// writes startup gpu info and panics to mochy.log and shows a dialog on windows if the window cannot open
mod diag {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

    fn path() -> &'static PathBuf {
        LOG_PATH.get_or_init(|| {
            let dir = mochy_core::profiles::base_dir();
            let _ = fs::create_dir_all(&dir);
            dir.join("mochy.log")
        })
    }

    pub fn init() {
        let p = path();
        // the last run's log stays beside the new one, since reopening the app is what people do right after something went wrong
        let _ = fs::rename(p, p.with_file_name("mochy.prev.log"));
        let header = format!("mochy {} ({}/{})\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
        let _ = fs::write(p, header);
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            log(&format!("panic: {info}"));
            prev(info);
        }));
    }

    pub fn log(line: &str) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path()) {
            let _ = writeln!(f, "{line}");
        }
    }

    pub fn fatal(msg: &str) {
        eprintln!("{msg}");
        log(&format!("fatal: {msg}"));
        #[cfg(target_os = "windows")]
        show_windows_error(msg);
    }

    #[cfg(target_os = "windows")]
    fn show_windows_error(msg: &str) {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
        }
        let body = format!("{msg}\n\nLog saved to:\n{}", path().display());
        let wide = |s: &str| OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let text = wide(&body);
        let title = wide("Mochy failed to start");
        unsafe {
            MessageBoxW(core::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x0000_0010);
        }
    }
}

// --snapshot out.png saves a frame, --bench n times n, and both take --scale --time --size --scroll --filter (library tab) --open-playlist id --scroll-collection --sidebar --pane --tab --pick --open --full --full-at --queue --pointer x,y and --phone with --insets top,bottom and --lyrics for the iphone layout
fn headless(args: &[String], gpu_prefs: &gfx::GpuPrefs) -> Result<(), String> {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let number = |name: &str, default: f32| value(name).and_then(|v| v.parse().ok()).unwrap_or(default);
    let pair = |name: &str| value(name).and_then(|s| s.split_once(['x', ','])).and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)));
    let scale = number("--scale", 2.0);
    let time = number("--time", 8.0);
    let (w, h) = pair("--size").unwrap_or((WINDOW_WIDTH, WINDOW_HEIGHT));
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);

    let profile = args.iter().any(|a| a == "--profile");
    let t0 = Instant::now();
    let gpu = gfx::Gpu::open_headless(gpu_prefs)?;
    let t_gpu = t0.elapsed();
    let mut text = gfx::TextSystem::new();
    let t_text = t0.elapsed() - t_gpu;
    let mut renderer = gfx::Renderer::new(&gpu, &text);
    let t_ren = t0.elapsed() - t_gpu - t_text;
    let mut shell = shell::Shell::new(&gpu, &mut renderer, Arc::new(|| {}))?;
    let t_shell = t0.elapsed() - t_gpu - t_text - t_ren;
    if profile {
        let info = gpu.adapter.get_info();
        println!("adapter: {} ({:?}, {:?})", info.name, info.device_type, info.backend);
        println!(
            "startup: total={:.1}ms gpu={:.1}ms text={:.1}ms renderer={:.1}ms shell={:.1}ms",
            t0.elapsed().as_secs_f64() * 1000.0,
            t_gpu.as_secs_f64() * 1000.0,
            t_text.as_secs_f64() * 1000.0,
            t_ren.as_secs_f64() * 1000.0,
            t_shell.as_secs_f64() * 1000.0,
        );
    }
    shell.sidebar_open = args.iter().any(|a| a == "--sidebar");
    shell.phone |= args.iter().any(|a| a == "--phone");
    // --launch-at holds the opening at that many seconds in
    if let Some(at) = value("--launch-at").and_then(|v| v.parse().ok()) {
        shell.begin_launch(&gpu, &mut renderer, scale, Some(at));
    }
    if let Some((top, bottom)) = pair("--insets") {
        shell.insets = shell::Insets { top, bottom, ..Default::default() };
    }
    shell.pane = match value("--pane").map(String::as_str) {
        Some("queue") => Some(shell::PaneTab::Queue),
        Some("lyrics") => Some(shell::PaneTab::Lyrics),
        _ => None,
    };
    shell.tab = match value("--tab").map(String::as_str) {
        Some("library") => shell::Tab::Library,
        Some("local") => shell::Tab::Local,
        Some("downloads") => shell::Tab::Downloads,
        Some("stats") => shell::Tab::Stats,
        Some("search") => shell::Tab::Search,
        _ => shell::Tab::Home,
    };
    let t_ui0 = Instant::now();
    let mut ui = ui::Ui::new();
    if profile {
        println!("ui/icons startup: {:.1}ms", t_ui0.elapsed().as_secs_f64() * 1000.0);
    }
    ui.input.pointer = pair("--pointer");
    let mut scene = gfx::Scene::new();
    // a stand-in for the window's surface, so headless runs go through the same last copy a real window does
    let surface_format = wgpu::TextureFormat::Bgra8Unorm;
    let stand_in = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("stand-in surface"),
        size: wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: surface_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let stand_in = stand_in.create_view(&wgpu::TextureViewDescriptor::default());

    let pick = args.iter().any(|a| a == "--pick");
    let pick_download = pick && shell.tab == shell::Tab::Downloads;
    let mut draw = |ui: &mut ui::Ui, shell: &mut shell::Shell, t: f32| {
        shell.pump_all(&gpu, &mut renderer);
        scene.begin(w, h, scale);
        ui.begin(t, 1.0 / 60.0);
        shell.frame(ui, &mut scene, &mut text, t);
        ui.end();
        renderer.render(&gpu, &mut scene, &mut text, pw, ph, Some((&stand_in, surface_format, wgpu::SurfaceColorSpace::Srgb)));
        shell.end_frame(&mut renderer);
    };

    // frames keep coming until the feed, the covers it asked for and any lyrics have landed, or twenty seconds pass
    let deadline = Instant::now() + Duration::from_secs(45);
    draw(&mut ui, &mut shell, time - 2.0);
    let mut picked = false;
    // a home with no songs on it plays the first playlist instead, so a picked song is always there to look at
    let mut borrowed = false;
    while shell.waiting() || shell.route_waiting() || (pick && !picked) {
        if pick_download && !picked {
            shell.player.set_volume(0.0);
            picked = shell.play_first_download();
        } else if pick && !picked && !shell.waiting() && !shell.route_waiting() {
            if borrowed {
                picked = shell.play_route();
                shell.route = None;
                if !picked {
                    eprintln!("nothing on the home page could be played");
                    break;
                }
            } else if shell.pick_first() {
                picked = true;
            } else {
                borrowed = shell.open_first();
                if !borrowed {
                    break;
                }
            }
        }
        if Instant::now() > deadline {
            eprintln!("still waiting on the network after 45 seconds, saving what's there");
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        draw(&mut ui, &mut shell, time - 2.0);
    }
    // an album or playlist page, the full player (pinned partway open with --full-at) and its queue, each waiting for what it asks for
    let flag = |name: &str| args.iter().any(|a| a == name);
    if flag("--open") {
        if shell.open_first() {
            shell.route_progress = Some(1.0);
        } else {
            eprintln!("this time youtube's home has no albums or playlists on it to open");
        }
    }
    if let Some(q) = value("--search") {
        shell.snapshot_search(q);
        let deadline = Instant::now() + Duration::from_secs(20);
        while shell.route_waiting() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            draw(&mut ui, &mut shell, time - 2.0);
        }
        if flag("--open-artist") && !shell.snapshot_open_artist() {
            eprintln!("that search found no artist to open");
        }
        if flag("--play-result") {
            if shell.snapshot_play_result() {
                // the song's stream and lyrics come next, so they're waited for too
                let deadline = Instant::now() + Duration::from_secs(25);
                while (shell.waiting() || !shell.player.has_song()) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                    draw(&mut ui, &mut shell, time - 2.0);
                }
            } else {
                eprintln!("that search found no song to play");
            }
        }
    }
    if flag("--fake-words") {
        shell.fake_word_timing();
    }
    // a moment into the song, so the lyrics have a line being sung
    if let Some(at) = value("--seek").and_then(|v| v.parse::<f64>().ok()) {
        shell.player.seek(at);
        std::thread::sleep(Duration::from_millis(400));
    }
    if flag("--full") {
        shell.full_open = true;
        shell.queue_open = flag("--queue");
        shell.lyrics_open = flag("--lyrics");
        if flag("--menu") {
            shell.open_menu_for_current();
        }
        // pinned fully open unless asked otherwise, since the frames here never move the clock and the slide would never finish
        shell.full_progress = Some(value("--full-at").and_then(|v| v.parse().ok()).unwrap_or(1.0));
    }
    if flag("--settings") {
        shell.open_settings(value("--settings-cat").map(String::as_str), value("--settings-sub").map(String::as_str));
    }
    draw(&mut ui, &mut shell, time - 2.0);
    let deadline = Instant::now() + Duration::from_secs(20);
    while (shell.waiting() || shell.route_waiting()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        draw(&mut ui, &mut shell, time - 2.0);
    }
    // the next frames see hovers and scrolls and let their animations finish, a second apart
    if let Some(hero_idx) = value("--hero").and_then(|v| v.parse::<usize>().ok()) {
        // --hero-age leaves the slide that many seconds old, so a bench can run through the middle of it
        shell.set_hero(hero_idx, time - number("--hero-age", 3.0));
        draw(&mut ui, &mut shell, time - 1.5);
    }
    if let Some(playlist) = value("--open-playlist") {
        shell.snapshot_open_playlist(playlist);
        let deadline = Instant::now() + Duration::from_secs(10);
        while shell.route_waiting() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            draw(&mut ui, &mut shell, time - 1.9);
        }
        draw(&mut ui, &mut shell, time - 1.8);
    }
    if let Some(filter) = value("--filter").and_then(|v| v.parse::<usize>().ok()) {
        shell.snapshot_library_filter(filter);
        draw(&mut ui, &mut shell, time - 1.8);
    }
    // --scroll moves the page on the open tab, home or library
    let page = if value("--tab").map(String::as_str) == Some("library") { "library" } else { "home" };
    ui.scroll_to(ui::id(page), number("--scroll", 0.0));
    // --scroll-collection moves the song list of an album or playlist page opened with --open-playlist
    ui.scroll_to(ui::id("collection-rows"), number("--scroll-collection", 0.0));
    draw(&mut ui, &mut shell, time - 1.0);
    draw(&mut ui, &mut shell, time);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let time = match value("--do") {
        Some(script) => rehearsal::play(script, &mut ui, time, &mut |ui, now| draw(ui, &mut shell, now))?,
        None => time,
    };
    // pictures a page only asked for in these last frames get a moment to land too
    let deadline = Instant::now() + Duration::from_secs(5);
    while shell.waiting() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        draw(&mut ui, &mut shell, time);
    }

    if let Some(n) = value("--bench").and_then(|v| v.parse::<u32>().ok()) {
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        text.shape_misses = 0;
        text.layout_hits = 0;
        let (start, mut cpu, mut ui_s, mut ren_s) = (Instant::now(), 0.0, 0.0, 0.0);
        let (mut plan_us, mut encode_us, mut submit_us) = (0u64, 0u64, 0u64);
        for i in 0..n {
            let mut step = || {
                let frame = Instant::now();
                let t = time + i as f32 / 60.0;
                shell.pump(&gpu, &mut renderer);
                scene.begin(w, h, scale);
                ui.begin(t, 1.0 / 60.0);
                shell.frame(&mut ui, &mut scene, &mut text, t);
                ui.end();
                let mid = Instant::now();
                renderer.render(&gpu, &mut scene, &mut text, pw, ph, Some((&stand_in, surface_format, wgpu::SurfaceColorSpace::Srgb)));
                shell.end_frame(&mut renderer);
                let done = Instant::now();
                ui_s += (mid - frame).as_secs_f64();
                ren_s += (done - mid).as_secs_f64();
                cpu += (done - frame).as_secs_f64();
                plan_us += renderer.last_stats.plan_us;
                encode_us += renderer.last_stats.encode_us;
                submit_us += renderer.last_stats.submit_us;
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            };
            #[cfg(target_os = "macos")]
            objc2::rc::autoreleasepool(|_| step());
            #[cfg(not(target_os = "macos"))]
            step();
        }
        let per = |secs: f64| secs * 1000.0 / n.max(1) as f64;
        let (total, cpu) = (per(start.elapsed().as_secs_f64()), per(cpu));
        println!("{n} frames at {pw}x{ph}: {total:.2} ms each, {cpu:.2} ms of it building and submitting, the rest waiting on the gpu");
        if profile {
            let s = renderer.last_stats;
            let nf = n.max(1) as f64;
            println!(
                "profile: ui={:.2}ms ren={:.2}ms (plan={:.2}ms enc={:.2}ms sub={:.2}ms) gpu_wait={:.2}ms | passes={} rpasses={} draws={} quads={} layers={} backdrops={} fills={} pool={} | text: cached={} misses={:.1}/f hits={:.1}/f",
                per(ui_s),
                per(ren_s),
                plan_us as f64 / 1000.0 / nf,
                encode_us as f64 / 1000.0 / nf,
                submit_us as f64 / 1000.0 / nf,
                total - cpu,
                s.passes,
                s.render_passes,
                s.draws,
                s.quads,
                s.layers,
                s.backdrops,
                s.fills,
                s.pool_items,
                text.cached_layouts(),
                text.shape_misses as f64 / nf,
                text.layout_hits as f64 / nf,
            );
        }
    }

    if let Some(path) = value("--snapshot") {
        let (width, height, pixels) = renderer.read_pixels(&gpu).ok_or("The frame couldn't be read back.")?;
        image::save_buffer(path, &pixels, width, height, image::ColorType::Rgba8).map_err(|e| format!("Couldn't save {path} ({e})."))?;
        println!("saved {path} ({width}x{height})");
    }
    Ok(())
}

// plays the first song on the home page with the volume at zero for a few seconds, to check streaming, decoding and the speaker without a sound
fn audio_check(gpu_prefs: &gfx::GpuPrefs, downloads: bool) -> Result<(), String> {
    let gpu = gfx::Gpu::open_headless(gpu_prefs)?;
    let text = gfx::TextSystem::new();
    let mut renderer = gfx::Renderer::new(&gpu, &text);
    let mut shell = shell::Shell::new(&gpu, &mut renderer, Arc::new(|| {}))?;
    shell.player.set_volume(0.0);
    let started = Instant::now();
    let mut picked = false;
    let mut reported_load = false;
    loop {
        shell.pump(&gpu, &mut renderer);
        if !picked && downloads {
            picked = shell.play_first_download();
        } else if !picked && shell.feed_ready() {
            if !shell.pick_first() {
                return Err("This time youtube's home has no songs on it, only playlists. Run the check again.".into());
            }
            picked = true;
            println!("picked a song after {:.1}s", started.elapsed().as_secs_f32());
        }
        if let Some(e) = shell.player.error() {
            return Err(format!("playback failed: {e}"));
        }
        if !reported_load && shell.player.has_song() && !shell.player.buffering() {
            if downloads && !shell.stream_meta.as_ref().is_some_and(|meta| meta.provider == "Downloads") {
                return Err("The audio check didn't load from a saved download.".into());
            }
            println!("first sound after {:.1}s, the song is {:.0}s long", started.elapsed().as_secs_f32(), shell.player.duration());
            reported_load = true;
        }
        if shell.player.position() > 4.0 {
            if downloads {
                println!("Downloaded audio played to {:.2}s, silently", shell.player.position());
                return Ok(());
            }
            println!("played to {:.2}s, silently", shell.player.position());
            shell.player.seek(60.0);
            std::thread::sleep(Duration::from_millis(600));
            println!("after seeking to 60s the speaker is at {:.2}s", shell.player.position());
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(40) {
            return Err(format!("nothing played within 40s (picked: {picked}, position {:.2}s)", shell.player.position()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// prefers 8 bit sdr formats before float targets so hyprland never reads srgb ui as linear scrgb
fn pick_surface_format(caps: &wgpu::SurfaceCapabilities) -> Option<wgpu::TextureFormat> {
    const PREFERRED: &[wgpu::TextureFormat] = &[
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Rgb10a2Unorm,
    ];
    for &fmt in PREFERRED {
        if caps.formats.contains(&fmt) && caps.color_spaces(fmt).contains(wgpu::SurfaceColorSpaces::SRGB) {
            return Some(fmt);
        }
    }
    for &fmt in PREFERRED {
        if caps.formats.contains(&fmt) {
            return Some(fmt);
        }
    }
    caps.formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb() && *f != wgpu::TextureFormat::Rgba16Float)
        .or_else(|| caps.formats.iter().copied().find(|f| !f.is_srgb()))
        .or_else(|| caps.formats.first().copied())
}

// locks the swapchain to plain srgb when supported so wayland color management never washes dark ui out
fn pick_color_space(caps: &wgpu::SurfaceCapabilities, format: wgpu::TextureFormat) -> wgpu::SurfaceColorSpace {
    if caps.color_spaces(format).contains(wgpu::SurfaceColorSpaces::SRGB) {
        wgpu::SurfaceColorSpace::Srgb
    } else {
        wgpu::SurfaceColorSpace::Auto
    }
}

// prefers opaque compositing so wayland compositors never alpha blend or blur behind the window
fn pick_alpha_mode(caps: &wgpu::SurfaceCapabilities) -> wgpu::CompositeAlphaMode {
    [wgpu::CompositeAlphaMode::Opaque, wgpu::CompositeAlphaMode::Inherit]
        .into_iter()
        .find(|m| caps.alpha_modes.contains(m))
        .or_else(|| caps.alpha_modes.first().copied())
        .unwrap_or(wgpu::CompositeAlphaMode::Auto)
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn skips_float_hdr_and_picks_opaque_srgb_on_wayland() {
        let caps = wgpu::SurfaceCapabilities {
            formats: vec![
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureFormat::Bgra8Unorm,
            ],
            format_capabilities: vec![
                wgpu::SurfaceFormatCapabilities {
                    format: wgpu::TextureFormat::Bgra8UnormSrgb,
                    color_spaces: wgpu::SurfaceColorSpaces::SRGB,
                },
                wgpu::SurfaceFormatCapabilities {
                    format: wgpu::TextureFormat::Rgba16Float,
                    color_spaces: wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
                },
                wgpu::SurfaceFormatCapabilities {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    color_spaces: wgpu::SurfaceColorSpaces::SRGB,
                },
            ],
            present_modes: vec![wgpu::PresentMode::Fifo],
            alpha_modes: vec![wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::Opaque],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
        };
        let format = pick_surface_format(&caps).unwrap();
        assert_eq!(format, wgpu::TextureFormat::Bgra8Unorm);
        assert_eq!(pick_color_space(&caps, format), wgpu::SurfaceColorSpace::Srgb);
        assert_eq!(pick_alpha_mode(&caps), wgpu::CompositeAlphaMode::Opaque);
        assert!(!gfx::present_needs_linear(format, wgpu::SurfaceColorSpace::Srgb));
        assert!(gfx::present_needs_linear(wgpu::TextureFormat::Bgra8UnormSrgb, wgpu::SurfaceColorSpace::Srgb));
        assert!(gfx::present_needs_linear(wgpu::TextureFormat::Rgba16Float, wgpu::SurfaceColorSpace::Auto));
        assert!(gfx::present_needs_linear(wgpu::TextureFormat::Rgba16Float, wgpu::SurfaceColorSpace::ExtendedSrgbLinear));
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;
    use winit::dpi::PhysicalPosition;

    #[test]
    fn linux_pixel_scroll_scales_and_glides_while_preserving_unscaled_swipe() {
        let delta = MouseScrollDelta::PixelDelta(PhysicalPosition::new(-8.0, -12.0));
        assert_eq!(map_scroll_delta(delta, 2.0, true), (13.2, 19.8, false, Some((4.0, 6.0))));
        assert_eq!(map_scroll_delta(delta, 2.0, false), (4.0, 6.0, true, Some((4.0, 6.0))));
    }

    #[test]
    fn line_scroll_stays_identical_across_platforms() {
        let delta = MouseScrollDelta::LineDelta(0.0, -1.0);
        assert_eq!(map_scroll_delta(delta, 1.5, true), (-0.0, 48.0, false, None));
        assert_eq!(map_scroll_delta(delta, 1.5, false), (-0.0, 48.0, false, None));
    }
}
