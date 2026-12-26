// built-in monochrome lossless flac client, mirroring mochy mobile's MonochromeModule (conductor v2, legacy streamer, and relay forks)

use regex::Regex;
use reqwest::header::{ACCEPT, CONTENT_TYPE, RANGE, RETRY_AFTER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

pub const DEFAULT_SERVER_URL: &str = "https://conductor.monochrome.st";
pub const SITE_URL: &str = "https://monochrome.st";
pub const DONATE_URL: &str = "https://conductor.monochrome.st/donate/?message=From%20Mochy";
pub const CHECK_URL: &str = "https://monochrome.st/challenge";
pub const SESSION_URL: &str = "https://conductor.monochrome.st/session";
pub const PROVIDER_NAME: &str = "Monochrome";

const SESSION_HOSTS: &[&str] = &[
    "conductor.monochrome.st",
    "apiv2.monochrome.st",
    "apiv2n2.monochrome.st",
    "search-api.monochrome.st",
    "tracks.monochrome.st",
    "senl.monochrome.st",
];

const SEARCH_LIMIT: usize = 8;
const MAX_PLAY_ATTEMPTS: usize = 3;
const DEFAULT_RETRY_AFTER_S: u64 = 5;
const MAX_RETRY_AFTER_S: u64 = 300;
const MISS_MEMORY: Duration = Duration::from_secs(30 * 60);
const UNREACHABLE_RETRY: Duration = Duration::from_secs(10 * 60);
const NO_SESSION_SECS: i64 = 40 * 60;
const RENEW_AHEAD_SECS: i64 = 30 * 60;
const MAX_SCRIPTS: usize = 8;
const MAX_CANDIDATES: usize = 8;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const PROBE_RANGE: &str = "bytes=0-41";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Conductor,
    Streamer,
    Relay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Quality {
    #[default]
    Lossless,
    High,
    Low,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Lossless, Quality::High, Quality::Low];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Lossless => "Lossless",
            Quality::High => "High",
            Quality::Low => "Low",
        }
    }

    pub fn conductor_param(self) -> &'static str {
        match self {
            Quality::Lossless => "lossless",
            Quality::High => "high",
            Quality::Low => "low",
        }
    }

    pub fn relay_param(self) -> &'static str {
        match self {
            Quality::Lossless => "flac",
            Quality::High => "high",
            Quality::Low => "low",
        }
    }

    // highest quality first, then lower tiers if the preferred tier isn't available
    pub fn cascade(self) -> &'static [Quality] {
        match self {
            Quality::Lossless => &[Quality::Lossless, Quality::High, Quality::Low],
            Quality::High => &[Quality::High, Quality::Low],
            Quality::Low => &[Quality::Low],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub url: String,
    pub kind: Kind,
    pub name: String,
}

impl Server {
    pub fn default_server() -> Self {
        Self {
            url: DEFAULT_SERVER_URL.to_string(),
            kind: Kind::Conductor,
            name: "conductor.monochrome.st".to_string(),
        }
    }

    pub fn is_built_in(&self) -> bool {
        self.url == DEFAULT_SERVER_URL
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredSession {
    pub value: String,
    pub expires_at: i64,
}

pub const DEFAULT_STREAM_ATTEMPTS: usize = 4;
pub const DEFAULT_DOWNLOAD_ATTEMPTS: usize = 8;
pub const ATTEMPT_PRESETS: &[usize] = &[1, 2, 3, 4, 6, 8, 12];

fn default_stream_attempts() -> usize {
    DEFAULT_STREAM_ATTEMPTS
}

fn default_download_attempts() -> usize {
    DEFAULT_DOWNLOAD_ATTEMPTS
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedState {
    #[serde(default = "default_enabled")]
    enabled: bool,
    #[serde(default)]
    stream_quality: Quality,
    #[serde(default)]
    download_quality: Quality,
    #[serde(default = "default_stream_attempts")]
    stream_attempts: usize,
    #[serde(default = "default_download_attempts")]
    download_attempts: usize,
    #[serde(default)]
    servers: Vec<Server>,
    #[serde(default)]
    session: Option<StoredSession>,
}

fn default_enabled() -> bool {
    true
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            enabled: true,
            stream_quality: Quality::Lossless,
            download_quality: Quality::Lossless,
            stream_attempts: DEFAULT_STREAM_ATTEMPTS,
            download_attempts: DEFAULT_DOWNLOAD_ATTEMPTS,
            servers: Vec::new(),
            session: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TrackQuery {
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub isrc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork: Option<String>,
    pub duration_ms: Option<i64>,
    pub isrc: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlacInfo {
    pub bits_per_sample: u32,
    pub sample_rate: u32,
}

impl FlacInfo {
    pub fn hi_res(&self) -> bool {
        self.bits_per_sample > 16 || self.sample_rate > 48_000
    }

    pub fn short_label(&self) -> &'static str {
        if self.hi_res() { "Hi-Res FLAC" } else { "FLAC" }
    }

    pub fn label(&self) -> String {
        let rate = if self.sample_rate % 1000 == 0 {
            format!("{}", self.sample_rate / 1000)
        } else {
            format!("{:.1}", self.sample_rate as f64 / 1000.0)
        };
        format!("{} · {}-bit / {rate} kHz", self.short_label(), self.bits_per_sample)
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedStream {
    pub url: String,
    pub headers: HashMap<String, String>,
    pub source_label: String,
    pub quality_label: String,
    pub codec: String,
    pub mime: String,
    pub sample_rate_hz: u32,
    pub bits_per_sample: u32,
    pub matched: CatalogTrack,
    pub confidence: f32,
    pub server_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    Disabled,
    NotFound(String),
    NoSession,
    NotFlac,
    RateLimited(u64),
    Unavailable(String),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled => write!(f, "Monochrome is turned off"),
            Self::NotFound(msg) => write!(f, "{msg}"),
            Self::NoSession => write!(f, "Monochrome's quick check hasn't passed yet"),
            Self::NotFlac => write!(f, "Monochrome's stream isn't FLAC"),
            Self::RateLimited(s) => write!(f, "Monochrome is busy, retry in {s}s"),
            Self::Unavailable(msg) => write!(f, "{msg}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerProblem {
    NotALink,
    Unreachable,
    NotAServer,
    AlreadyAdded,
}

impl ServerProblem {
    pub fn message(self) -> &'static str {
        match self {
            Self::NotALink => "That doesn't look like a valid server link.",
            Self::Unreachable => "Couldn't reach that server.",
            Self::NotAServer => "That link doesn't look like a Monochrome server.",
            Self::AlreadyAdded => "That server is already added.",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServerStatus {
    pub server: Server,
    pub built_in: bool,
    pub down_reason: Option<String>,
    pub rate_limit_remaining_s: u64,
}

#[derive(Clone, Debug)]
pub struct StatusSnapshot {
    pub enabled: bool,
    pub stream_quality: Quality,
    pub download_quality: Quality,
    pub stream_attempts: usize,
    pub download_attempts: usize,
    pub servers: Vec<ServerStatus>,
    pub has_live_session: bool,
}

enum OpenOutcome {
    Opened { url: String, head: Vec<u8> },
    NoSession,
    NotAvailable,
    NotFlac,
    RateLimited(u64),
    Failed,
}

struct RuntimeState {
    persisted: PersistedState,
    matches: HashMap<String, CatalogTrack>,
    misses: HashMap<String, Instant>,
    rate_limited_until: HashMap<String, Instant>,
    down: HashMap<String, (String, Instant)>,
}

pub struct MonochromeClient {
    path: PathBuf,
    user_agent: String,
    state: RwLock<RuntimeState>,
}

impl MonochromeClient {
    pub fn open(data_dir: &Path, user_agent: String) -> Self {
        let path = data_dir.join("monochrome.json");
        let persisted = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<PersistedState>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            user_agent,
            state: RwLock::new(RuntimeState {
                persisted,
                matches: HashMap::new(),
                misses: HashMap::new(),
                rate_limited_until: HashMap::new(),
                down: HashMap::new(),
            }),
        }
    }

    pub fn enabled(&self) -> bool {
        self.state.read().map(|s| s.persisted.enabled).unwrap_or(true)
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.enabled = enabled;
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn stream_quality(&self) -> Quality {
        self.state.read().map(|s| s.persisted.stream_quality).unwrap_or_default()
    }

    pub fn set_stream_quality(&self, quality: Quality) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.stream_quality = quality;
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn download_quality(&self) -> Quality {
        self.state.read().map(|s| s.persisted.download_quality).unwrap_or_default()
    }

    pub fn set_download_quality(&self, quality: Quality) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.download_quality = quality;
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn stream_attempts(&self) -> usize {
        self.state
            .read()
            .map(|s| s.persisted.stream_attempts.clamp(1, 20))
            .unwrap_or(DEFAULT_STREAM_ATTEMPTS)
    }

    pub fn set_stream_attempts(&self, attempts: usize) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.stream_attempts = attempts.clamp(1, 20);
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn download_attempts(&self) -> usize {
        self.state
            .read()
            .map(|s| s.persisted.download_attempts.clamp(1, 20))
            .unwrap_or(DEFAULT_DOWNLOAD_ATTEMPTS)
    }

    pub fn set_download_attempts(&self, attempts: usize) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.download_attempts = attempts.clamp(1, 20);
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn status(&self) -> StatusSnapshot {
        let now = now_seconds();
        let Ok(s) = self.state.read() else {
            return StatusSnapshot {
                enabled: true,
                stream_quality: Quality::Lossless,
                download_quality: Quality::Lossless,
                stream_attempts: DEFAULT_STREAM_ATTEMPTS,
                download_attempts: DEFAULT_DOWNLOAD_ATTEMPTS,
                servers: vec![],
                has_live_session: false,
            };
        };
        let all = all_servers(&s.persisted.servers);
        let servers = all.into_iter().map(|server| {
            let built_in = server.is_built_in();
            let down_reason = s.down.get(&server.url).and_then(|(reason, at)| {
                (at.elapsed() < UNREACHABLE_RETRY).then(|| reason.clone())
            });
            let rate_limit_remaining_s = s.rate_limited_until.get(&server.url).map_or(0, |until| {
                let now_i = Instant::now();
                if *until > now_i {
                    (*until - now_i).as_secs().max(1)
                } else {
                    0
                }
            });
            ServerStatus { server, built_in, down_reason, rate_limit_remaining_s }
        }).collect();
        let has_live_session = s.persisted.session.as_ref().is_some_and(|sess| sess.expires_at > now);
        StatusSnapshot {
            enabled: s.persisted.enabled,
            stream_quality: s.persisted.stream_quality,
            download_quality: s.persisted.download_quality,
            stream_attempts: s.persisted.stream_attempts.clamp(1, 20),
            download_attempts: s.persisted.download_attempts.clamp(1, 20),
            servers,
            has_live_session,
        }
    }

    pub fn set_session(&self, value: String, expires_at: Option<i64>) -> Result<(), String> {
        let now = now_seconds();
        let expires = expires_at.filter(|&t| !value.is_empty() && t > now).unwrap_or(now + NO_SESSION_SECS);
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.session = Some(StoredSession { value, expires_at: expires });
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn forget_session(&self) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.session = None;
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub fn needs_session_refresh(&self) -> bool {
        let now = now_seconds();
        let Ok(s) = self.state.read() else { return true };
        match &s.persisted.session {
            Some(sess) => sess.expires_at - RENEW_AHEAD_SECS <= now,
            None => true,
        }
    }

    // trades a cloudflare turnstile token for a conductor session, matching mobile's POST /session
    pub async fn exchange_turnstile_token(&self, http: &reqwest::Client, token: &str) -> Result<StoredSession, String> {
        let resp = http
            .post(SESSION_URL)
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, &self.user_agent)
            .header(CONTENT_TYPE, "application/json")
            .body(json!({ "token": token }).to_string())
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| "Couldn't reach Monochrome session endpoint.".to_string())?;
        if resp.status().as_u16() == 429 {
            self.record_rate_limit(DEFAULT_SERVER_URL, &resp).await;
            return Err("Monochrome asked to slow down on session check.".into());
        }
        if !resp.status().is_success() {
            return Err(format!("Monochrome turned the quick check down ({}).", resp.status().as_u16()));
        }
        let body: Value = resp.json().await.map_err(|_| "Invalid session response.".to_string())?;
        let value = body.get("session").and_then(Value::as_str).unwrap_or("").to_string();
        let now = now_seconds();
        let expires_at = body
            .get("expires")
            .and_then(Value::as_i64)
            .filter(|&t| !value.is_empty() && t > now)
            .unwrap_or(now + NO_SESSION_SECS);
        let session = StoredSession { value, expires_at };
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.session = Some(session.clone());
            s.persisted.clone()
        };
        let _ = self.save(&snapshot);
        Ok(session)
    }

    pub async fn resolve(&self, http: &reqwest::Client, track: &TrackQuery) -> Result<ResolvedStream, ResolveError> {
        self.resolve_with_quality(http, track, self.stream_quality()).await
    }

    pub async fn resolve_with_quality(&self, http: &reqwest::Client, track: &TrackQuery, quality: Quality) -> Result<ResolvedStream, ResolveError> {
        if !self.enabled() {
            return Err(ResolveError::Disabled);
        }
        let servers = self.usable_servers();
        let mut last_err = ResolveError::NotFound("Not on Monochrome".into());
        for server in servers {
            match self.resolve_on(http, &server, track, quality).await {
                Ok(stream) => return Ok(stream),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }

    pub async fn search_catalog(&self, http: &reqwest::Client, query: &str) -> Result<Vec<CatalogTrack>, ResolveError> {
        if !self.enabled() {
            return Err(ResolveError::Disabled);
        }
        let mut saw_no_session = false;
        let mut saw_rate_limit = None;
        for server in self.usable_servers().into_iter().take(2) {
            if self.rate_limit_remaining(&server.url) > 0 {
                saw_rate_limit = Some(self.rate_limit_remaining(&server.url));
                continue;
            }
            let gated = needs_session(&server.url);
            let session = self.live_session().filter(|_| gated);
            if gated && session.is_none() {
                saw_no_session = true;
                continue;
            }
            let url = search_url(&server, query, 25, session.as_deref());
            let Ok(resp) = self.get_search(http, &server, &url).await else { continue };
            if resp.status().as_u16() == 401 && gated {
                let _ = self.forget_session();
                saw_no_session = true;
                continue;
            }
            if resp.status().as_u16() == 429 {
                saw_rate_limit = Some(self.record_rate_limit(&server.url, &resp).await);
                continue;
            }
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    let mut seen = std::collections::HashSet::new();
                    let tracks: Vec<_> = tracks_in(server.kind, &text)
                        .into_iter()
                        .filter(|t| seen.insert(t.id.clone()))
                        .take(25)
                        .collect();
                    return Ok(tracks);
                }
            }
        }
        if saw_no_session {
            Err(ResolveError::NoSession)
        } else if let Some(s) = saw_rate_limit {
            Err(ResolveError::RateLimited(s))
        } else {
            Err(ResolveError::Unavailable("Monochrome catalog is unavailable right now.".into()))
        }
    }

    pub async fn open_track_by_id(&self, http: &reqwest::Client, id: &str, title: &str, artist: &str, album: Option<String>, duration_ms: Option<i64>, quality: Quality) -> Result<ResolvedStream, ResolveError> {
        if !self.enabled() {
            return Err(ResolveError::Disabled);
        }
        let mut last_err = ResolveError::NotFound("Not on Monochrome".into());
        for server in self.usable_servers() {
            let wait_s = self.rate_limit_remaining(&server.url);
            if wait_s > 0 {
                last_err = ResolveError::RateLimited(wait_s);
                continue;
            }
            match self.open_stream(http, &server, id, quality).await {
                OpenOutcome::Opened { url, head } => {
                    let Some(resolved) = build_resolved_stream(
                        url,
                        &head,
                        quality,
                        &self.user_agent,
                        CatalogTrack {
                            id: id.to_string(),
                            title: title.to_string(),
                            artist: artist.to_string(),
                            album: album.clone(),
                            artwork: None,
                            duration_ms,
                            isrc: None,
                        },
                        1.0,
                        &server.name,
                    ) else {
                        last_err = ResolveError::NotFlac;
                        continue;
                    };
                    return Ok(resolved);
                }
                OpenOutcome::NoSession => last_err = ResolveError::NoSession,
                OpenOutcome::NotAvailable => last_err = ResolveError::NotFound("No stream on Monochrome".into()),
                OpenOutcome::NotFlac => last_err = ResolveError::NotFlac,
                OpenOutcome::RateLimited(s) => last_err = ResolveError::RateLimited(s),
                OpenOutcome::Failed => last_err = ResolveError::Unavailable(format!("{} gave no stream", server.name)),
            }
        }
        Err(last_err)
    }

    pub async fn add_server(&self, http: &reqwest::Client, link: &str) -> Result<Server, ServerProblem> {
        let (base, origin) = link_parts(link).ok_or(ServerProblem::NotALink)?;
        let direct_candidates = if base == origin { vec![base] } else { vec![base, origin.clone()] };
        let mut found = None;
        for candidate in direct_candidates {
            if let Some(server) = self.identify(http, &candidate).await {
                found = Some(server);
                break;
            }
        }
        let found = match found {
            Some(server) => server,
            None => {
                let page = http
                    .get(&origin)
                    .header(USER_AGENT, &self.user_agent)
                    .timeout(REQUEST_TIMEOUT)
                    .send()
                    .await
                    .map_err(|_| ServerProblem::Unreachable)?;
                if !page.status().is_success() {
                    return Err(ServerProblem::NotAServer);
                }
                let html = page.text().await.map_err(|_| ServerProblem::Unreachable)?;
                let mut server = self.server_in_site(http, &origin, &html).await.ok_or(ServerProblem::NotAServer)?;
                server.name = host_of(&origin);
                server
            }
        };
        let snapshot = {
            let mut s = self.state.write().map_err(|_| ServerProblem::NotAServer)?;
            if all_servers(&s.persisted.servers).iter().any(|existing| existing.url == found.url) {
                return Err(ServerProblem::AlreadyAdded);
            }
            s.persisted.servers.push(found.clone());
            s.down.remove(&found.url);
            s.persisted.clone()
        };
        let _ = self.save(&snapshot);
        Ok(found)
    }

    pub fn remove_server(&self, url: &str) -> Result<(), String> {
        let snapshot = {
            let mut s = self.state.write().map_err(|_| "State unavailable".to_string())?;
            s.persisted.servers.retain(|srv| srv.url != url);
            s.down.remove(url);
            s.rate_limited_until.remove(url);
            let prefix = format!("{url}|");
            s.matches.retain(|k, _| !k.starts_with(&prefix));
            s.misses.retain(|k, _| !k.starts_with(&prefix));
            s.persisted.clone()
        };
        self.save(&snapshot)
    }

    pub async fn test_reachability(&self, http: &reqwest::Client) -> StatusSnapshot {
        let all = self.state.read().map(|s| all_servers(&s.persisted.servers)).unwrap_or_else(|_| vec![Server::default_server()]);
        for server in all {
            let url = search_url(&server, "test", 1, None);
            match self.get_search(http, &server, &url).await {
                Ok(resp) if resp.status().is_success() => {
                    self.clear_down(&server.url);
                }
                Ok(resp) if resp.status().as_u16() == 429 => {
                    let _ = self.record_rate_limit(&server.url, &resp).await;
                }
                Ok(resp) => {
                    self.mark_down(&server.url, format!("{} didn't answer ({})", server.name, resp.status().as_u16()));
                }
                Err(_) => {
                    self.mark_down(&server.url, format!("{} didn't answer (offline)", server.name));
                }
            }
        }
        self.status()
    }

    fn usable_servers(&self) -> Vec<Server> {
        let Ok(s) = self.state.read() else { return vec![Server::default_server()] };
        let all = all_servers(&s.persisted.servers);
        let usable: Vec<_> = all.iter().filter(|srv| {
            s.down.get(&srv.url).is_none_or(|(_, at)| at.elapsed() >= UNREACHABLE_RETRY)
        }).cloned().collect();
        if usable.is_empty() { all } else { usable }
    }

    async fn resolve_on(&self, http: &reqwest::Client, server: &Server, track: &TrackQuery, quality: Quality) -> Result<ResolvedStream, ResolveError> {
        let wait_s = self.rate_limit_remaining(&server.url);
        if wait_s > 0 {
            return Err(ResolveError::RateLimited(wait_s));
        }
        let key = format!("{}|{}|{}", server.url, track.title, track.artists.join(","));
        if let Ok(s) = self.state.read() {
            if let Some(missed_at) = s.misses.get(&key) {
                if missed_at.elapsed() < MISS_MEMORY {
                    return Err(ResolveError::NotFound("Not on Monochrome".into()));
                }
            }
        }
        let cached = self.state.read().ok().and_then(|s| s.matches.get(&key).cloned());
        let found = match cached {
            Some(row) => row,
            None => {
                let query = format!("{} {}", track.artists.first().map(String::as_str).unwrap_or(""), core_title(&track.title))
                    .trim()
                    .to_string();
                let session = self.live_session().filter(|_| needs_session(&server.url));
                let url = search_url(server, &query, SEARCH_LIMIT, session.as_deref());
                let resp = match self.get_search(http, server, &url).await {
                    Ok(r) => r,
                    Err(_) => {
                        let reason = format!("{} didn't answer", server.name);
                        self.mark_down(&server.url, reason.clone());
                        return Err(ResolveError::Unavailable(reason));
                    }
                };
                if resp.status().as_u16() == 401 && server.kind == Kind::Conductor && needs_session(&server.url) {
                    return Err(ResolveError::NoSession);
                }
                if resp.status().as_u16() == 429 {
                    let wait = self.record_rate_limit(&server.url, &resp).await;
                    return Err(ResolveError::RateLimited(wait));
                }
                if !resp.status().is_success() {
                    return Err(ResolveError::Unavailable(format!("{} answered {}", server.name, resp.status().as_u16())));
                }
                self.clear_down(&server.url);
                let text = resp.text().await.map_err(|_| ResolveError::Unavailable(format!("{} sent an unreadable response", server.name)))?;
                let candidates = tracks_in(server.kind, &text);
                let Some(best) = best_match(track, &candidates) else {
                    if let Ok(mut s) = self.state.write() {
                        s.misses.insert(key, Instant::now());
                    }
                    return Err(ResolveError::NotFound("No matching recording on Monochrome".into()));
                };
                if let Ok(mut s) = self.state.write() {
                    s.matches.insert(key, best.clone());
                }
                best
            }
        };

        let (url, head) = match self.open_stream(http, server, &found.id, quality).await {
            OpenOutcome::Opened { url, head } => (url, head),
            OpenOutcome::NoSession => return Err(ResolveError::NoSession),
            OpenOutcome::NotAvailable => return Err(ResolveError::NotFound("No stream on Monochrome".into())),
            OpenOutcome::NotFlac => return Err(ResolveError::NotFlac),
            OpenOutcome::RateLimited(s) => return Err(ResolveError::RateLimited(s)),
            OpenOutcome::Failed => return Err(ResolveError::Unavailable(format!("{} gave no stream", server.name))),
        };
        let confidence = score_track(track, &found);
        build_resolved_stream(url, &head, quality, &self.user_agent, found, confidence, &server.name)
            .ok_or(ResolveError::NotFlac)
    }

    async fn open_stream(&self, http: &reqwest::Client, server: &Server, id: &str, quality: Quality) -> OpenOutcome {
        match server.kind {
            Kind::Conductor => self.open_conductor(http, server, id, quality).await,
            Kind::Streamer => self.open_streamer(http, server, id).await,
            Kind::Relay => self.open_relay(http, server, id, quality).await,
        }
    }

    // conductor v2: ask /v2/play for a short-lived url, probe bytes 0-41, report async, fail over with failed={rid} up to 3 times
    async fn open_conductor(&self, http: &reqwest::Client, server: &Server, id: &str, quality: Quality) -> OpenOutcome {
        let gated = needs_session(&server.url);
        let session = if gated {
            match self.live_session() {
                Some(s) => Some(s),
                None => return OpenOutcome::NoSession,
            }
        } else {
            None
        };
        let mut failed_rid: Option<String> = None;
        let mut saw_non_flac = false;
        let want_lossless = quality == Quality::Lossless;
        for _ in 0..MAX_PLAY_ATTEMPTS {
            let mut play = format!("{}/v2/play/{}?q={}", server.url, enc(id), quality.conductor_param());
            if let Some(ref rid) = failed_rid {
                play.push_str("&failed=");
                play.push_str(&enc(rid));
            }
            let play_url = with_session(&play, session.as_deref());
            let Ok(resp) = http
                .get(&play_url)
                .header(ACCEPT, "application/json")
                .header(USER_AGENT, &self.user_agent)
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await
            else {
                return OpenOutcome::Failed;
            };
            if resp.status().as_u16() == 401 && gated {
                let _ = self.forget_session();
                return OpenOutcome::NoSession;
            }
            if resp.status().as_u16() == 429 {
                return OpenOutcome::RateLimited(self.record_rate_limit(&server.url, &resp).await);
            }
            if resp.status().as_u16() == 404 {
                return OpenOutcome::NotAvailable;
            }
            if !resp.status().is_success() {
                return OpenOutcome::Failed;
            }
            let Ok(root) = resp.json::<Value>().await else {
                return OpenOutcome::Failed;
            };
            let Some(raw_url) = root.get("url").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                return OpenOutcome::Failed;
            };
            let Some(audio_url) = resolve_url(&server.url, raw_url) else {
                return OpenOutcome::Failed;
            };
            let rid = root.get("rid").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);

            let started = Instant::now();
            let probe = http
                .get(&audio_url)
                .header(USER_AGENT, &self.user_agent)
                .header(RANGE, PROBE_RANGE)
                .timeout(PROBE_TIMEOUT)
                .send()
                .await;
            let elapsed_ms = started.elapsed().as_millis() as u64;

            if let Ok(audio) = probe {
                if audio.status().as_u16() == 429 {
                    let wait = self.record_rate_limit(&server.url, &audio).await;
                    if let Some(ref r) = rid {
                        self.spawn_report(http.clone(), server.url.clone(), r.clone(), false, elapsed_ms, false);
                    }
                    return OpenOutcome::RateLimited(wait);
                }
                if audio.status().is_success() {
                    if let Ok(head) = audio.bytes().await {
                        let is_flac = flac_info(&head).is_some();
                        if is_flac || (!want_lossless && !head.is_empty()) {
                            if let Some(ref r) = rid {
                                self.spawn_report(http.clone(), server.url.clone(), r.clone(), true, elapsed_ms, is_flac);
                            }
                            return OpenOutcome::Opened { url: audio_url, head: head.to_vec() };
                        }
                        saw_non_flac = true;
                    }
                }
            }
            if let Some(r) = rid {
                self.spawn_report(http.clone(), server.url.clone(), r.clone(), false, elapsed_ms, false);
                failed_rid = Some(r);
            } else {
                break;
            }
        }
        if saw_non_flac { OpenOutcome::NotFlac } else { OpenOutcome::Failed }
    }

    async fn open_streamer(&self, http: &reqwest::Client, server: &Server, id: &str) -> OpenOutcome {
        let base = format!("{}/track/{}", server.url, enc(id));
        let gated = needs_session(&server.url);
        let session = if gated {
            match self.live_session() {
                Some(s) => Some(s),
                None => return OpenOutcome::NoSession,
            }
        } else {
            None
        };
        let url = with_session(&base, session.as_deref());
        let Ok(resp) = http
            .get(&url)
            .header(USER_AGENT, &self.user_agent)
            .header(RANGE, PROBE_RANGE)
            .timeout(PROBE_TIMEOUT)
            .send()
            .await
        else {
            return OpenOutcome::Failed;
        };
        if resp.status().as_u16() == 429 {
            return OpenOutcome::RateLimited(self.record_rate_limit(&server.url, &resp).await);
        }
        if resp.status().as_u16() == 401 && gated {
            let _ = self.forget_session();
            return OpenOutcome::NoSession;
        }
        if !resp.status().is_success() {
            return OpenOutcome::Failed;
        }
        match resp.bytes().await {
            Ok(head) => OpenOutcome::Opened { url, head: head.to_vec() },
            Err(_) => OpenOutcome::Failed,
        }
    }

    async fn open_relay(&self, http: &reqwest::Client, server: &Server, id: &str, quality: Quality) -> OpenOutcome {
        let url = format!("{}/s/{}?q={}", server.url, enc(id), quality.relay_param());
        let Ok(resp) = http
            .get(&url)
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, &self.user_agent)
            .header("X-Relay-Client", "relay/2")
            .header(RANGE, PROBE_RANGE)
            .timeout(PROBE_TIMEOUT)
            .send()
            .await
        else {
            return OpenOutcome::Failed;
        };
        if resp.status().as_u16() == 429 {
            return OpenOutcome::RateLimited(self.record_rate_limit(&server.url, &resp).await);
        }
        if !resp.status().is_success() {
            return OpenOutcome::Failed;
        }
        let Some(origin) = origin_of(&server.url) else {
            return OpenOutcome::Failed;
        };
        let Some(link) = resp
            .headers()
            .get("x-relay-stream")
            .and_then(|v| v.to_str().ok())
            .filter(|s| s.starts_with(&format!("{origin}/")))
            .map(str::to_string)
        else {
            return OpenOutcome::Failed;
        };
        match resp.bytes().await {
            Ok(head) => OpenOutcome::Opened { url: link, head: head.to_vec() },
            Err(_) => OpenOutcome::Failed,
        }
    }

    fn spawn_report(&self, http: reqwest::Client, server_url: String, rid: String, ok: bool, ms: u64, lossless: bool) {
        let ua = self.user_agent.clone();
        let url = format!("{server_url}/v2/report/{}", enc(&rid));
        let payload = json!({ "ok": ok, "ms": ms, "lossless": lossless }).to_string();
        tokio::spawn(async move {
            let _ = http
                .post(&url)
                .header(USER_AGENT, ua)
                .header(CONTENT_TYPE, "text/plain")
                .body(payload)
                .timeout(Duration::from_secs(6))
                .send()
                .await;
        });
    }

    async fn get_search(&self, http: &reqwest::Client, server: &Server, url: &str) -> Result<reqwest::Response, reqwest::Error> {
        let mut req = http
            .get(url)
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, &self.user_agent)
            .timeout(REQUEST_TIMEOUT);
        if server.kind == Kind::Relay {
            req = req.header("X-Relay-Client", "relay/2");
        }
        req.send().await
    }

    async fn identify(&self, http: &reqwest::Client, base: &str) -> Option<Server> {
        for kind in [Kind::Conductor, Kind::Streamer, Kind::Relay] {
            let server = Server { url: base.to_string(), kind, name: host_of(base) };
            let url = search_url(&server, "test", 1, None);
            if let Ok(resp) = self.get_search(http, &server, &url).await {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        if answers_search(kind, &text) {
                            return Some(server);
                        }
                    }
                }
            }
        }
        None
    }

    async fn server_in_site(&self, http: &reqwest::Client, origin: &str, html: &str) -> Option<Server> {
        let mut links: Vec<String> = server_link_re().find_iter(html).map(|m| m.as_str().to_string()).collect();
        let mut script_refs = Vec::new();
        for cap in script_src_re().captures_iter(html) {
            if let Some(m) = cap.get(1) {
                script_refs.push(m.as_str().to_string());
            }
        }
        for cap in module_preload_re().captures_iter(html) {
            let href = cap.get(1).or_else(|| cap.get(2)).map(|m| m.as_str());
            if let Some(h) = href {
                script_refs.push(h.to_string());
            }
        }
        let origin_prefix = format!("{origin}/");
        let mut seen_scripts = std::collections::HashSet::new();
        for r in script_refs {
            let Some(full) = resolve_url(origin, &r) else { continue };
            if !full.starts_with(&origin_prefix) || !seen_scripts.insert(full.clone()) {
                continue;
            }
            if seen_scripts.len() > MAX_SCRIPTS {
                break;
            }
            if let Ok(resp) = http.get(&full).header(USER_AGENT, &self.user_agent).timeout(REQUEST_TIMEOUT).send().await {
                if resp.status().is_success() {
                    if let Ok(js) = resp.text().await {
                        links.extend(server_link_re().find_iter(&js).map(|m| m.as_str().to_string()));
                    }
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        let candidates: Vec<_> = links
            .into_iter()
            .filter(|link| {
                let h = host_of(link);
                (h.starts_with("conductor.") || h.starts_with("tracks.") || h.contains("relay")) && seen.insert(link.clone())
            })
            .take(MAX_CANDIDATES)
            .collect();
        for candidate in candidates {
            if let Some(server) = self.identify(http, &candidate).await {
                return Some(server);
            }
        }
        None
    }

    fn live_session(&self) -> Option<String> {
        let now = now_seconds();
        self.state.read().ok()?.persisted.session.as_ref()
            .filter(|sess| sess.expires_at > now)
            .map(|sess| sess.value.clone())
    }

    fn rate_limit_remaining(&self, server_url: &str) -> u64 {
        let Ok(s) = self.state.read() else { return 0 };
        let Some(until) = s.rate_limited_until.get(server_url) else { return 0 };
        let now = Instant::now();
        if *until > now {
            ((*until - now).as_millis() as u64 + 999) / 1000
        } else {
            0
        }
    }

    async fn record_rate_limit(&self, server_url: &str, resp: &reqwest::Response) -> u64 {
        let wait_s = resp
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_RETRY_AFTER_S)
            .clamp(1, MAX_RETRY_AFTER_S);
        let until = Instant::now() + Duration::from_secs(wait_s);
        if let Ok(mut s) = self.state.write() {
            let entry = s.rate_limited_until.entry(server_url.to_string()).or_insert(until);
            if until > *entry {
                *entry = until;
            }
        }
        wait_s
    }

    fn mark_down(&self, server_url: &str, reason: String) {
        if let Ok(mut s) = self.state.write() {
            s.down.insert(server_url.to_string(), (reason, Instant::now()));
        }
    }

    fn clear_down(&self, server_url: &str) {
        if let Ok(mut s) = self.state.write() {
            s.down.remove(server_url);
        }
    }

    fn save(&self, persisted: &PersistedState) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(persisted).map_err(|_| "Couldn't save Monochrome settings.".to_string())?;
        crate::storage::atomic_write(&self.path, &bytes).map_err(|_| "Couldn't save Monochrome settings.".to_string())
    }
}

fn build_resolved_stream(
    url: String,
    head: &[u8],
    quality: Quality,
    user_agent: &str,
    matched: CatalogTrack,
    confidence: f32,
    server_name: &str,
) -> Option<ResolvedStream> {
    let mut headers = HashMap::new();
    headers.insert("User-Agent".to_string(), user_agent.to_string());
    if let Some(info) = flac_info(head) {
        return Some(ResolvedStream {
            url,
            headers,
            source_label: PROVIDER_NAME.to_string(),
            quality_label: info.short_label().to_string(),
            codec: "FLAC".to_string(),
            mime: "audio/flac".to_string(),
            sample_rate_hz: info.sample_rate,
            bits_per_sample: info.bits_per_sample,
            confidence,
            matched,
            server_name: server_name.to_string(),
        });
    }
    if quality == Quality::Lossless {
        return None;
    }
    let (codec, mime) = if head.starts_with(b"OggS") {
        ("Opus", "audio/ogg")
    } else if head.starts_with(b"ID3") || (head.len() >= 2 && head[0] == 0xff && (head[1] & 0xe0) == 0xe0) {
        ("MP3", "audio/mpeg")
    } else {
        ("AAC", "audio/mp4")
    };
    Some(ResolvedStream {
        url,
        headers,
        source_label: PROVIDER_NAME.to_string(),
        quality_label: quality.label().to_string(),
        codec: codec.to_string(),
        mime: mime.to_string(),
        sample_rate_hz: 44_100,
        bits_per_sample: 16,
        confidence,
        matched,
        server_name: server_name.to_string(),
    })
}

fn all_servers(added: &[Server]) -> Vec<Server> {
    let mut out = added.to_vec();
    out.push(Server::default_server());
    out
}

fn search_url(server: &Server, query: &str, limit: usize, session: Option<&str>) -> String {
    let q = enc(query);
    match server.kind {
        Kind::Conductor => with_session(&format!("{}/catalog/search/tracks?q={q}&limit={limit}", server.url), session),
        Kind::Streamer => with_session(&format!("{}/search/tracks?q={q}&limit={limit}", server.url), session),
        Kind::Relay => format!("{}/search?q={q}&n={limit}", server.url),
    }
}

fn needs_session(server_url: &str) -> bool {
    let host = host_of(server_url);
    SESSION_HOSTS.contains(&host.as_str())
}

fn with_session(url: &str, value: Option<&str>) -> String {
    match value {
        Some(v) if !v.is_empty() => {
            let sep = if url.contains('?') { '&' } else { '?' };
            format!("{url}{sep}s={}", enc(v))
        }
        _ => url.to_string(),
    }
}

fn answers_search(kind: Kind, text: &str) -> bool {
    let Ok(root) = serde_json::from_str::<Value>(text) else { return false };
    match kind {
        Kind::Conductor | Kind::Streamer => root.get("tracks").is_some_and(Value::is_array),
        Kind::Relay => root.get("data").is_some_and(Value::is_array),
    }
}

pub fn tracks_in(kind: Kind, text: &str) -> Vec<CatalogTrack> {
    match kind {
        Kind::Conductor | Kind::Streamer => parse_standard_tracks(text),
        Kind::Relay => parse_relay_tracks(text),
    }
}

fn parse_standard_tracks(text: &str) -> Vec<CatalogTrack> {
    let Ok(root) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let Some(tracks) = root.get("tracks").and_then(Value::as_array) else { return Vec::new() };
    tracks.iter().filter_map(|t| {
        if t.get("playable").and_then(Value::as_bool) == Some(false) {
            return None;
        }
        let id = t.get("trackId").or_else(|| t.get("id")).and_then(Value::as_str)?.to_string();
        let title = t.get("title").and_then(Value::as_str)?.to_string();
        let artist_names: Vec<&str> = t.get("artistNames")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).filter(|s| !s.trim().is_empty()).collect())
            .filter(|v: &Vec<&str>| !v.is_empty())
            .unwrap_or_else(|| {
                t.get("artists")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|el| el.get("displayName").or_else(|| el.get("name")).and_then(Value::as_str))
                            .filter(|s| !s.trim().is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            });
        let duration_ms = t.get("duration").and_then(Value::as_i64).map(|d| if d > 10_000 { d } else { d * 1000 });
        Some(CatalogTrack {
            id,
            title,
            artist: artist_names.join(", "),
            album: t.get("albumTitle").or_else(|| t.get("releaseTitle")).and_then(Value::as_str).map(str::to_string),
            artwork: t.get("artwork").or_else(|| t.get("cover")).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
            duration_ms,
            isrc: t.get("isrc").and_then(Value::as_str).map(str::to_string),
        })
    }).collect()
}

fn parse_relay_tracks(text: &str) -> Vec<CatalogTrack> {
    let Ok(root) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let Some(rows) = root.get("data").and_then(Value::as_array) else { return Vec::new() };
    rows.iter().filter_map(|t| {
        let id = t.get("id").and_then(Value::as_str)?.to_string();
        let title = t.get("title").and_then(Value::as_str)?.to_string();
        let raw_artist = t.get("artist").and_then(Value::as_str).unwrap_or("");
        let artist = split_relay_artists(raw_artist);
        let album = t.get("album").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string);
        let duration_ms = t.get("duration").and_then(Value::as_i64).map(|d| if d > 10_000 { d } else { d * 1000 });
        Some(CatalogTrack {
            id,
            title,
            artist,
            album,
            artwork: t.get("cover").or_else(|| t.get("artwork")).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
            duration_ms,
            isrc: t.get("isrc").and_then(Value::as_str).map(str::to_string),
        })
    }).collect()
}

// parses the flac magic marker and STREAMINFO block (bytes 0..26) for bit depth and sample rate
pub fn flac_info(bytes: &[u8]) -> Option<FlacInfo> {
    if bytes.len() < 4 || &bytes[0..4] != b"fLaC" {
        return None;
    }
    if bytes.len() < 26 {
        return Some(FlacInfo { bits_per_sample: 16, sample_rate: 44_100 });
    }
    let b = &bytes[8..26];
    let sample_rate = ((b[10] as u32) << 12) | ((b[11] as u32) << 4) | ((b[12] as u32) >> 4);
    let bits = (((b[12] as u32 & 0x01) << 4) | ((b[13] as u32) >> 4)) + 1;
    if (8_000..=768_000).contains(&sample_rate) && (8..=32).contains(&bits) {
        Some(FlacInfo { bits_per_sample: bits, sample_rate })
    } else {
        Some(FlacInfo { bits_per_sample: 16, sample_rate: 44_100 })
    }
}

fn best_match(query: &TrackQuery, candidates: &[CatalogTrack]) -> Option<CatalogTrack> {
    candidates
        .iter()
        .map(|c| (score_track(query, c), c))
        .filter(|(score, _)| *score >= 0.55)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, c)| c.clone())
}

pub fn score_track(query: &TrackQuery, candidate: &CatalogTrack) -> f32 {
    if let (Some(q_isrc), Some(c_isrc)) = (query.isrc.as_deref(), candidate.isrc.as_deref()) {
        if !q_isrc.is_empty() && q_isrc.eq_ignore_ascii_case(c_isrc) {
            return 1.0;
        }
    }
    let qt = norm(&core_title(&query.title));
    let ct = norm(&core_title(&candidate.title));
    if qt.is_empty() || ct.is_empty() {
        return 0.0;
    }
    let title_score = if qt == ct {
        1.0
    } else if ct.contains(&qt) || qt.contains(&ct) {
        0.82
    } else {
        token_overlap(&qt, &ct) * 0.75
    };
    if title_score < 0.45 {
        return 0.0;
    }
    let qa = norm(&query.artists.join(" "));
    let ca = norm(&candidate.artist);
    let artist_score = if qa.is_empty() || ca.is_empty() {
        0.5
    } else {
        token_overlap(&qa, &ca)
    };
    let duration_score = match (query.duration_ms, candidate.duration_ms) {
        (Some(qd), Some(cd)) if qd > 0 && cd > 0 => {
            let diff_s = (qd - cd).abs() as f32 / 1000.0;
            if diff_s <= 2.5 {
                1.0
            } else if diff_s <= 5.0 {
                0.75
            } else if diff_s <= 12.0 {
                0.35
            } else {
                0.0
            }
        }
        _ => 0.7,
    };
    if duration_score == 0.0 && title_score < 0.95 {
        return 0.0;
    }
    title_score * 0.50 + artist_score * 0.30 + duration_score * 0.20
}

pub fn core_title(title: &str) -> String {
    let stripped = paren_re().replace_all(title, " ");
    let base = stripped.split(" - ").next().unwrap_or(&stripped);
    let trimmed = base.trim();
    if trimmed.is_empty() { title.trim().to_string() } else { trimmed.to_string() }
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn token_overlap(a: &str, b: &str) -> f32 {
    let sa: std::collections::HashSet<_> = a.split_whitespace().collect();
    let sb: std::collections::HashSet<_> = b.split_whitespace().collect();
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let hit = sa.intersection(&sb).count() as f32;
    hit / sa.len().min(sb.len()) as f32
}

fn link_parts(link: &str) -> Option<(String, String)> {
    let trimmed = link.trim().replace(' ', "%20");
    let with_scheme = if trimmed.contains("://") { trimmed } else { format!("https://{trimmed}") };
    let uri = Url::parse(&with_scheme).ok()?;
    if !matches!(uri.scheme(), "https" | "http") {
        return None;
    }
    let host = uri.host_str()?;
    let port = uri.port().map(|p| format!(":{p}")).unwrap_or_default();
    let origin = format!("{}://{host}{port}", uri.scheme());
    let base = format!("{origin}{}", uri.path()).trim_end_matches('/').to_string();
    Some((base, origin))
}

fn resolve_url(base: &str, target: &str) -> Option<String> {
    let base_url = Url::parse(&format!("{}/", base.trim_end_matches('/'))).ok()?;
    base_url.join(target).ok().map(|u| u.to_string())
}

fn host_of(url: &str) -> String {
    Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
}

fn origin_of(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    let host = u.host_str()?;
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{host}{port}", u.scheme()))
}

fn enc(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn now_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

fn paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*[\(\[][^\)\]]*(?:feat|ft\.|prod|official|lyric|video|audio|visualizer)[^\)\]]*[\)\]]").unwrap())
}

fn split_relay_artists(raw: &str) -> String {
    // splits bare `&` between artists while keeping spaced ones like "Simon & Garfunkel"
    let bytes = raw.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'&' {
            let prev_space = i > 0 && bytes[i - 1] == b' ';
            let next_space = i + 1 < bytes.len() && bytes[i + 1] == b' ';
            if !prev_space && !next_space {
                let piece = raw[start..i].trim();
                if !piece.is_empty() {
                    parts.push(piece);
                }
                start = i + 1;
            }
        }
    }
    let tail = raw[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts.join(", ")
}

fn server_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https://[a-z0-9-]+(?:\.[a-z0-9-]+)+").unwrap())
}

fn script_src_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)<script[^>]+src=["']([^"']+)["']"#).unwrap())
}

fn module_preload_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)<link[^>]+rel=["']modulepreload["'][^>]+href=["']([^"']+)["']|<link[^>]+href=["']([^"']+)["'][^>]+rel=["']modulepreload["']"#).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_flac_header(sample_rate: u32, bits_per_sample: u32) -> Vec<u8> {
        let mut h = vec![0u8; 42];
        h[0..4].copy_from_slice(b"fLaC");
        h[4] = 0x80; // last metadata block, type 0 (STREAMINFO)
        h[7] = 34;   // length 34 bytes
        let b = &mut h[8..26];
        b[10] = (sample_rate >> 12) as u8;
        b[11] = ((sample_rate >> 4) & 0xff) as u8;
        let bits_m1 = bits_per_sample - 1;
        b[12] = (((sample_rate & 0x0f) << 4) | ((bits_m1 >> 4) & 0x01)) as u8;
        b[13] = ((bits_m1 & 0x0f) << 4) as u8;
        h
    }

    #[test]
    fn parses_flac_streaminfo_for_cd_and_hires() {
        let cd = flac_info(&make_flac_header(44_100, 16)).unwrap();
        assert!(!cd.hi_res());
        assert_eq!(cd.short_label(), "FLAC");
        assert_eq!(cd.label(), "FLAC · 16-bit / 44.1 kHz");

        let hires = flac_info(&make_flac_header(96_000, 24)).unwrap();
        assert!(hires.hi_res());
        assert_eq!(hires.short_label(), "Hi-Res FLAC");
        assert_eq!(hires.label(), "Hi-Res FLAC · 24-bit / 96 kHz");

        assert!(flac_info(b"ID3\x03\x00\x00").is_none());
    }

    #[test]
    fn parses_conductor_and_relay_search_payloads() {
        let conductor = r#"{"tracks":[{"id":"x:1","trackId":"x:1","title":"Eastside","artistNames":["benny blanco","Halsey","Khalid"],"albumTitle":"FRIENDS KEEP SECRETS","duration":170770,"isrc":"USUM71809132","playable":true},{"id":"x:2","title":"Blocked","playable":false}]}"#;
        let rows = tracks_in(Kind::Conductor, conductor);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Eastside");
        assert_eq!(rows[0].artist, "benny blanco, Halsey, Khalid");
        assert_eq!(rows[0].duration_ms, Some(170_770));

        let relay = r#"{"data":[{"id":"42","title":"Song","artist":"A&B","album":"LP","duration":180},{"id":"43","title":"Bridge","artist":"Simon & Garfunkel","album":"LP","duration":200}]}"#;
        let rrows = tracks_in(Kind::Relay, relay);
        assert_eq!(rrows.len(), 2);
        assert_eq!(rrows[0].artist, "A, B");
        assert_eq!(rrows[0].duration_ms, Some(180_000));
        assert_eq!(rrows[1].artist, "Simon & Garfunkel");
    }

    #[test]
    fn matches_tracks_and_persists_state() {
        let q = TrackQuery {
            title: "Eastside (Official Video)".into(),
            artists: vec!["benny blanco".into(), "Halsey".into()],
            album: None,
            duration_ms: Some(171_000),
            isrc: None,
        };
        let c = CatalogTrack {
            id: "x:1".into(),
            title: "Eastside".into(),
            artist: "benny blanco, Halsey, Khalid".into(),
            album: Some("FRIENDS KEEP SECRETS".into()),
            artwork: None,
            duration_ms: Some(170_770),
            isrc: None,
        };
        assert!(best_match(&q, &[c]).is_some());

        let dir = std::env::temp_dir().join(format!("mochy-mono-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let client = MonochromeClient::open(&dir, "Mochy/test".into());
        assert!(client.enabled());
        client.set_enabled(false).unwrap();
        let reloaded = MonochromeClient::open(&dir, "Mochy/test".into());
        assert!(!reloaded.enabled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn link_parts_forgives_missing_scheme() {
        let (base, origin) = link_parts("conductor.example.com/api/").unwrap();
        assert_eq!(origin, "https://conductor.example.com");
        assert_eq!(base, "https://conductor.example.com/api");
        assert!(link_parts("ftp://example.com").is_none());
    }
}
