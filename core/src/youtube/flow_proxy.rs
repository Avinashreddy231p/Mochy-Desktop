// Localhost HTTP Range & caching proxy ported from Flow-Tube/Flow-Desktop (src-tauri/src/streaming/proxy.rs).
// Serves remote MP4/WebM streams (H.264, VP9, AV1 up to 4K) to the OS WebView hardware decoder with
// in-memory caching, Range support (206 Partial Content), and clean pitch-black HTML5 <video> player pages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MAX_CACHED_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOTAL_CACHE_BYTES: usize = 192 * 1024 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MEDIA_STALL_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct ProxySession {
    pub remote_url: String,
    pub content_type: String,
    pub headers: HashMap<String, String>,
    pub registered_at: Instant,
    pub expires_at: Instant,
}

#[derive(Clone)]
struct CachedRange {
    status: u16,
    content_type: String,
    content_range: Option<String>,
    body: Vec<u8>,
    cached_at: Instant,
}

#[derive(Clone)]
pub struct FlowProxy {
    port: u16,
    http: reqwest::Client,
    sessions: Arc<Mutex<HashMap<String, ProxySession>>>,
    cache: Arc<Mutex<HashMap<String, Arc<CachedRange>>>>,
}

impl FlowProxy {
    /// Starts the localhost HTTP proxy on an ephemeral loopback port.
    pub async fn start(http: reqwest::Client) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Flow proxy bind failed: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Flow proxy addr failed: {e}"))?
            .port();
        let proxy = Self {
            port,
            http,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            cache: Arc::new(Mutex::new(HashMap::new())),
        };
        let serve = proxy.clone();
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { continue };
                let p = serve.clone();
                tokio::spawn(async move {
                    let _ = p.handle_conn(socket).await;
                });
            }
        });
        Ok(proxy)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Registers a remote video URL and returns the local stream URL (`http://127.0.0.1:<port>/stream/<token>`).
    pub fn register(
        &self,
        token: &str,
        remote_url: String,
        content_type: String,
        headers: HashMap<String, String>,
    ) -> String {
        let now = Instant::now();
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|_, s| now < s.expires_at);
        sessions.insert(
            token.to_string(),
            ProxySession {
                remote_url,
                content_type,
                headers,
                registered_at: now,
                expires_at: now + CACHE_TTL,
            },
        );
        format!("http://127.0.0.1:{}/stream/{token}", self.port)
    }

    /// Returns the local HTML5 hardware-decoded `<video>` player URL for a registered token.
    pub fn player_url(&self, token: &str, fit_cover: bool) -> String {
        let fit = if fit_cover { "cover" } else { "contain" };
        format!("http://127.0.0.1:{}/player/{token}?fit={fit}", self.port)
    }

    pub fn unregister(&self, token: &str) {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.remove(token);
        let prefix = format!("{token}:");
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|k, _| !k.starts_with(&prefix));
    }

    async fn handle_conn(&self, mut socket: TcpStream) -> std::io::Result<()> {
        let mut buf = vec![0u8; MAX_HEADER_BYTES];
        let mut read = 0;
        let header_end = loop {
            if read >= buf.len() {
                return Ok(());
            }
            let n = socket.read(&mut buf[read..]).await?;
            if n == 0 {
                return Ok(());
            }
            read += n;
            if let Some(pos) = buf[..read].windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let req_text = String::from_utf8_lossy(&buf[..header_end]);
        let mut lines = req_text.lines();
        let Some(first) = lines.next() else { return Ok(()) };
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("GET");
        let raw_path = parts.next().unwrap_or("/");
        if method == "OPTIONS" {
            let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Range\r\nConnection: close\r\n\r\n";
            socket.write_all(resp.as_bytes()).await?;
            return Ok(());
        }
        let range = lines.find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("range").then(|| v.trim().to_string())
        });
        let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));

        if let Some(token) = path.strip_prefix("/player/") {
            let fit = if query.contains("fit=cover") { "cover" } else { "contain" };
            let html = player_html(&format!("/stream/{token}"), fit);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                html.len()
            );
            socket.write_all(head.as_bytes()).await?;
            socket.write_all(html.as_bytes()).await?;
            return Ok(());
        }

        if let Some(token) = path.strip_prefix("/stream/") {
            return self.serve_stream(&mut socket, method, token, range.as_deref()).await;
        }

        socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await
    }

    async fn serve_stream(&self, socket: &mut TcpStream, method: &str, token: &str, range: Option<&str>) -> std::io::Result<()> {
        let session = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(token).cloned();
        let Some(session) = session else {
            return socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        };
        let is_head = method.eq_ignore_ascii_case("HEAD");
        let cache_key = format!("{token}:{}", range.unwrap_or("full"));
        if !is_head {
            if let Some(hit) = self.get_cached(&cache_key) {
                return write_cached(socket, &hit).await;
            }
        }

        let mut req = if is_head {
            self.http.head(&session.remote_url)
        } else {
            self.http.get(&session.remote_url)
        };
        if let Some(r) = range {
            req = req.header("Range", r);
        }
        for (k, v) in &session.headers {
            req = req.header(k, v);
        }
        let resp = match tokio::time::timeout(MEDIA_STALL_TIMEOUT, req.send()).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                eprintln!("[flow-proxy] upstream error for {token}: {e}");
                return socket.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            }
            Err(_) => {
                eprintln!("[flow-proxy] upstream connect timeout for {token}");
                return socket.write_all(b"HTTP/1.1 504 Gateway Timeout\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            }
        };
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or(&session.content_type)
            .to_string();
        let content_range = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let content_length = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());

        let reason = match status {
            200 => "OK",
            206 => "Partial Content",
            403 => "Forbidden",
            404 => "Not Found",
            416 => "Range Not Satisfiable",
            _ => "OK",
        };
        let mut head = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\n"
        );
        if let Some(cl) = content_length {
            head.push_str(&format!("Content-Length: {cl}\r\n"));
        }
        if let Some(cr) = &content_range {
            head.push_str(&format!("Content-Range: {cr}\r\n"));
        }
        head.push_str("Connection: close\r\n\r\n");
        socket.write_all(head.as_bytes()).await?;
        if is_head {
            return Ok(());
        }

        let can_cache = (status == 200 || status == 206)
            && content_length.map(|l| l as usize <= MAX_CACHED_RESPONSE_BYTES).unwrap_or(true);
        let mut cache_buf: Vec<u8> = if can_cache { Vec::new() } else { Vec::new() };
        let mut caching = can_cache;
        let mut resp = resp;
        let mut finished = false;
        loop {
            match tokio::time::timeout(MEDIA_STALL_TIMEOUT, resp.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    if let Err(e) = socket.write_all(&chunk).await {
                        // WebView2 routinely cancels range requests on seek/probe.
                        return Err(e);
                    }
                    if caching {
                        if cache_buf.len() + chunk.len() <= MAX_CACHED_RESPONSE_BYTES {
                            cache_buf.extend_from_slice(&chunk);
                        } else {
                            caching = false;
                            cache_buf.clear();
                        }
                    }
                }
                Ok(Ok(None)) => {
                    finished = true;
                    break;
                }
                Ok(Err(e)) => {
                    eprintln!("[flow-proxy] stream read error for {token}: {e}");
                    break;
                }
                Err(_) => {
                    eprintln!("[flow-proxy] stream stall timeout for {token}");
                    break;
                }
            }
        }
        if finished && caching && !cache_buf.is_empty() {
            let entry = Arc::new(CachedRange {
                status,
                content_type,
                content_range,
                body: cache_buf,
                cached_at: Instant::now(),
            });
            self.store_cached(cache_key, entry);
        }
        Ok(())
    }

    fn get_cached(&self, key: &str) -> Option<Arc<CachedRange>> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match cache.get(key) {
            Some(v) if v.cached_at.elapsed() < CACHE_TTL => Some(v.clone()),
            Some(_) => {
                cache.remove(key);
                None
            }
            None => None,
        }
    }

    fn store_cached(&self, key: String, entry: Arc<CachedRange>) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|_, v| v.cached_at.elapsed() < CACHE_TTL);
        let mut total: usize = cache.values().map(|v| v.body.len()).sum();
        while total + entry.body.len() > MAX_TOTAL_CACHE_BYTES && !cache.is_empty() {
            if let Some(oldest) = cache.iter().min_by_key(|(_, v)| v.cached_at).map(|(k, _)| k.clone()) {
                if let Some(removed) = cache.remove(&oldest) {
                    total = total.saturating_sub(removed.body.len());
                }
            } else {
                break;
            }
        }
        cache.insert(key, entry);
    }
}

async fn write_cached(socket: &mut TcpStream, entry: &CachedRange) -> std::io::Result<()> {
    let reason = if entry.status == 206 { "Partial Content" } else if entry.status == 200 { "OK" } else { "Error" };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\n",
        entry.status,
        entry.content_type,
        entry.body.len()
    );
    if let Some(cr) = &entry.content_range {
        head.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    socket.write_all(head.as_bytes()).await?;
    socket.write_all(&entry.body).await
}

fn player_html(src: &str, fit: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<style>
  html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; background: #000; overflow: hidden; font-family: system-ui, sans-serif; }}
  video {{ width: 100%; height: 100%; object-fit: {fit}; background: #000; display: block; }}
  #msg {{ position: fixed; inset: 0; display: flex; align-items: center; justify-content: center; color: #bbb; font-size: 14px; pointer-events: none; text-align: center; padding: 24px; }}
</style>
</head>
<body>
  <video id="v" src="{src}" autoplay muted loop playsinline preload="auto"></video>
  <div id="msg">Loading video...</div>
  <script>
    const v = document.getElementById('v');
    const msg = document.getElementById('msg');
    const hideMsg = () => {{ msg.style.display = 'none'; }};
    v.addEventListener('loadeddata', () => {{ hideMsg(); v.play().catch(() => {{}}); }});
    v.addEventListener('playing', hideMsg);
    v.addEventListener('waiting', () => {{ msg.textContent = 'Buffering...'; msg.style.display = 'flex'; }});
    v.addEventListener('error', () => {{
      const code = v.error ? v.error.code : 0;
      const text = v.error ? v.error.message : 'unknown error';
      msg.textContent = 'Video playback error (code ' + code + '): ' + text;
      msg.style.display = 'flex';
    }});
    window.__mochySync = (secs, paused) => {{
      if (Number.isFinite(secs) && Math.abs(v.currentTime - secs) > 0.35 && v.readyState >= 1) v.currentTime = secs;
      if (paused && !v.paused) v.pause();
      if (!paused && v.paused && v.readyState >= 2) v.play().catch(() => {{}});
    }};
    window.__mochyFit = (mode) => {{ v.style.objectFit = mode; }};
  </script>
</body>
</html>"#
    )
}
