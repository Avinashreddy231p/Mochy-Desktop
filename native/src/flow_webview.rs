// Hardware-accelerated 4K video playback layer using the OS WebView (WebView2 / WKWebView).
// Matches Flow-Tube/Flow-Desktop's exact pipeline: Rust resolves & caches via FlowProxy, and the
// system WebView decodes H.264 / VP9 / AV1 up to 4K60 on the GPU at near-0% CPU.

#[cfg(any(windows, target_os = "macos"))]
use wry::{Rect as WryRect, WebView, WebViewBuilder};

#[cfg(any(windows, target_os = "macos"))]
pub struct FlowWebVideo {
    view: WebView,
    visible: bool,
    last_url: String,
    last_bounds: (f64, f64, f64, f64),
    last_cover: Option<bool>,
    last_paused: Option<bool>,
    last_sync: std::time::Instant,
}

#[cfg(any(windows, target_os = "macos"))]
impl FlowWebVideo {
    pub fn open(
        window: &winit::window::Window,
        url: &str,
        bounds: (f64, f64, f64, f64),
    ) -> Result<Self, String> {
        let (x, y, w, h) = bounds;
        let view = WebViewBuilder::new()
            .with_url(url)
            .with_bounds(WryRect {
                position: wry::dpi::Position::Logical(wry::dpi::LogicalPosition::new(x, y)),
                size: wry::dpi::Size::Logical(wry::dpi::LogicalSize::new(w.max(1.0), h.max(1.0))),
            })
            .with_transparent(false)
            .with_background_color((0, 0, 0, 255))
            .with_autoplay(true)
            .build_as_child(window)
            .map_err(|e| format!("Flow WebView video init failed: {e}"))?;
        Ok(Self {
            view,
            visible: true,
            last_url: url.to_string(),
            last_bounds: bounds,
            last_cover: None,
            last_paused: None,
            last_sync: std::time::Instant::now(),
        })
    }

    pub fn load(&mut self, url: &str) {
        if self.last_url != url {
            self.last_url = url.to_string();
            self.last_cover = None;
            self.last_paused = None;
            let _ = self.view.load_url(url);
        }
    }

    pub fn sync(&mut self, secs: f64, paused: bool) {
        let paused_changed = self.last_paused != Some(paused);
        if !paused_changed && self.last_sync.elapsed() < std::time::Duration::from_millis(250) {
            return;
        }
        self.last_paused = Some(paused);
        self.last_sync = std::time::Instant::now();
        let script = format!("window.__mochySync && window.__mochySync({secs:.3}, {paused});");
        let _ = self.view.evaluate_script(&script);
    }

    pub fn set_fit(&mut self, cover: bool) {
        if self.last_cover == Some(cover) {
            return;
        }
        self.last_cover = Some(cover);
        let mode = if cover { "cover" } else { "contain" };
        let script = format!("window.__mochyFit && window.__mochyFit('{mode}');");
        let _ = self.view.evaluate_script(&script);
    }

    pub fn set_bounds(&mut self, bounds: (f64, f64, f64, f64)) {
        if self.last_bounds == bounds {
            return;
        }
        self.last_bounds = bounds;
        let (x, y, w, h) = bounds;
        let _ = self.view.set_bounds(WryRect {
            position: wry::dpi::Position::Logical(wry::dpi::LogicalPosition::new(x, y)),
            size: wry::dpi::Size::Logical(wry::dpi::LogicalSize::new(w.max(1.0), h.max(1.0))),
        });
    }

    pub fn set_visible(&mut self, show: bool) {
        if self.visible != show {
            self.visible = show;
            let _ = self.view.set_visible(show);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub struct FlowWebVideo;

#[cfg(not(any(windows, target_os = "macos")))]
impl FlowWebVideo {
    pub fn open(
        _window: &winit::window::Window,
        _url: &str,
        _bounds: (f64, f64, f64, f64),
    ) -> Result<Self, String> {
        Err("Flow WebView hardware video is currently supported on Windows and macOS.".into())
    }
    pub fn load(&mut self, _url: &str) {}
    pub fn sync(&mut self, _secs: f64, _paused: bool) {}
    pub fn set_fit(&mut self, _cover: bool) {}
    pub fn set_bounds(&mut self, _bounds: (f64, f64, f64, f64)) {}
    pub fn set_visible(&mut self, _show: bool) {}
}
