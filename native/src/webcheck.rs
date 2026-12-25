// monochrome's turnstile quick check in a short-lived native OS webview subprocess (mirrors Android's WebCheckRunner.kt)
// running in its own process lets winit run a clean event loop for the webview and frees 100% of webview RAM on exit

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn run_helper(output_path: &std::path::Path) -> i32 {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowAttributes, WindowId};
    use wry::{WebView, WebViewBuilder};

    const SHOWN_HEIGHT_PX: f64 = 8.0;
    const TIMEOUT: Duration = Duration::from_secs(90);

    enum Msg {
        Height(f64),
        Token(String),
    }

    struct App {
        proxy: winit::event_loop::EventLoopProxy<Msg>,
        window: Option<Window>,
        webview: Option<WebView>,
        out: PathBuf,
        started: Instant,
        shown: bool,
        exit_code: i32,
    }

    impl ApplicationHandler<Msg> for App {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let attrs = WindowAttributes::default()
                .with_title("Monochrome quick check")
                .with_inner_size(LogicalSize::new(320.0, 110.0))
                .with_resizable(false)
                .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
                .with_visible(false);
            let Ok(window) = event_loop.create_window(attrs) else {
                event_loop.exit();
                return;
            };
            let init_script = r#"
(function() {
  var sent = false;
  function poll() {
    if (sent) return;
    try {
      var field = document.getElementsByName('cf-turnstile-response')[0];
      var token = field && field.value ? field.value : '';
      var height = document.body ? document.body.scrollHeight : 0;
      if (token.length > 0) {
        sent = true;
        window.ipc.postMessage(JSON.stringify({ type: 'token', token: token }));
        return;
      }
      window.ipc.postMessage(JSON.stringify({ type: 'height', height: height }));
    } catch (_) {}
    setTimeout(poll, 400);
  }
  setTimeout(poll, 400);
})();
"#;
            let ipc_proxy = self.proxy.clone();
            let webview = WebViewBuilder::new()
                .with_url(mochy_core::monochrome::CHECK_URL)
                .with_initialization_script(init_script)
                .with_ipc_handler(move |req| {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(req.body()) else { return };
                    match v.get("type").and_then(|t| t.as_str()) {
                        Some("token") => {
                            if let Some(tok) = v.get("token").and_then(|t| t.as_str()).filter(|s| !s.is_empty()) {
                                let _ = ipc_proxy.send_event(Msg::Token(tok.to_string()));
                            }
                        }
                        Some("height") => {
                            if let Some(h) = v.get("height").and_then(|h| h.as_f64()) {
                                let _ = ipc_proxy.send_event(Msg::Height(h));
                            }
                        }
                        _ => {}
                    }
                })
                .build(&window);
            match webview {
                Ok(wv) => {
                    self.webview = Some(wv);
                    self.window = Some(window);
                }
                Err(_) => {
                    event_loop.exit();
                }
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::CloseRequested) {
                event_loop.exit();
            }
        }

        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Msg) {
            match event {
                Msg::Height(h) => {
                    if !self.shown && h > SHOWN_HEIGHT_PX {
                        self.shown = true;
                        if let Some(window) = &self.window {
                            window.set_visible(true);
                            window.focus_window();
                        }
                    }
                }
                Msg::Token(tok) => {
                    if std::fs::write(&self.out, tok.as_bytes()).is_ok() {
                        self.exit_code = 0;
                    }
                    event_loop.exit();
                }
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if self.started.elapsed() >= TIMEOUT {
                event_loop.exit();
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500)));
            }
        }
    }

    let Ok(event_loop) = EventLoop::<Msg>::with_user_event().build() else {
        return 1;
    };
    let mut app = App {
        proxy: event_loop.create_proxy(),
        window: None,
        webview: None,
        out: output_path.to_path_buf(),
        started: Instant::now(),
        shown: false,
        exit_code: 1,
    };
    let _ = event_loop.run_app(&mut app);
    app.exit_code
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn run_helper(_output_path: &std::path::Path) -> i32 {
    1
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub async fn acquire_turnstile_token() -> Option<String> {
    use std::sync::OnceLock;
    use std::time::Duration;
    static GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _guard = GATE.get_or_init(|| tokio::sync::Mutex::new(())).lock().await;

    let exe = std::env::current_exe().ok()?;
    let tmp = std::env::temp_dir().join(format!(
        "mochy-mono-check-{}-{}.tok",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
    ));
    let _ = std::fs::remove_file(&tmp);

    let tmp_arg = tmp.clone();
    let res = tokio::task::spawn_blocking(move || {
        let mut child = std::process::Command::new(exe)
            .arg("--monochrome-check")
            .arg(&tmp_arg)
            .spawn()
            .ok()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(95);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return status.success().then_some(());
                }
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten();

    let token = if res.is_some() {
        std::fs::read_to_string(&tmp).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    } else {
        None
    };
    let _ = std::fs::remove_file(&tmp);
    token
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub async fn acquire_turnstile_token() -> Option<String> {
    None
}
