// the core crate on a tokio thread of its own, the ui asks for things and picks up the answers between frames without ever waiting on the network

use crate::audio::stream::StreamBuffer;
use crate::downloads::{self, DownloadPlaylist, Downloads, FileTarget};
use crate::imports::Imports;
use crate::module_store;
use mochy_core::integrations::discord::{Activity, Discord, DiscordStatus};
use mochy_core::integrations::scrobble::{self, Accounts, Listen};
use mochy_core::library::{AppSettings, Library, LibrarySnapshot, PendingListen, PlayerSession};
use mochy_core::modules::{self, Module};
use mochy_core::monochrome::{self, MonochromeClient};
use mochy_core::profiles::{self, Check, Registry};
use mochy_core::updater::{self, Prepared, Release};
use mochy_core::link::{DeviceView, LinkHub, LinkStateView, PairingView, PlayerMirror};
use mochy_core::local::LocalMusic;
use mochy_core::lyrics::models::{Lyrics, LyricsProvider, LyricsQuery};
use mochy_core::lyrics::service::LyricsService;
use mochy_core::recommend::genres::{ArtistGenreCache, TrackYearCache, GENRE_CACHE_FILE, YEAR_CACHE_FILE};
use mochy_core::recommend::{self, Recommender, RowKind, Taste};
use mochy_core::recap::YearRecap;
use mochy_core::stats::{ListeningStats, NaiveDate, StatsRange};
use mochy_core::youtube::innertube::InnerTube;
use mochy_core::youtube::models::{ArtistPage, FeedSection, HomePage, MoodSection, NextResult, SearchSuggestions, SongItem, StreamInfo, WatchEndpoint, YTItem};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// id for the local liked songs collection when opened from home or the library tab
#[allow(dead_code)]
pub const LOCAL_LIKED_ID: &str = "local:liked";

// picked covers are cropped to a 720px square like the phone's export size
const PICKED_COVER_SIZE: u32 = 720;
const PICKED_COVER_QUALITY: u8 = 92;

// songs download a megabyte at a time because youtube slows down long open ended reads
const DOWNLOAD_CHUNK: u64 = 1 << 20;
const DOWNLOAD_TRIES: usize = 3;
// how many times a song's link is swapped for a fresh one before giving up on it
const MAX_REFRESHES: usize = 3;
// a phone's song comes over in bigger pieces since the wi-fi has no youtube throttle, and a dropped piece is tried this many times while the phone is looked for again
const LINK_CHUNK: u64 = 4 << 20;
const LINK_TRIES: usize = 6;
const STREAM_TIMEOUT: Duration = Duration::from_secs(25);
const MONOCHROME_TIMEOUT: Duration = Duration::from_secs(12);
const MONOCHROME_STREAM_ATTEMPTS: usize = 4;
const MONOCHROME_DOWNLOAD_ATTEMPTS: usize = 8;
const IMAGE_TIMEOUT: Duration = Duration::from_secs(15);

// pixels ready for the gpu, premultiplied rgba plus colour stats worked out off the main thread
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub grid: Vec<f32>,
    pub glare: Option<f32>,
    pub theme: Option<[f32; 3]>,
}

// where the playing audio stream comes from and its container metadata for the stream info sheet
#[derive(Clone, Debug, Default)]
pub struct StreamMeta {
    pub provider: String,
    pub codec: String,
    pub mime: Option<String>,
    pub sample_rate: Option<i64>,
    pub bitrate: Option<i64>,
    pub loudness_db: Option<f64>,
    pub file_size: Option<u64>,
    pub media_id: String,
    // the paired phone a song streams from, named in the stream info
    pub device: Option<String>,
}

// a song ready to play, with its bytes arriving in the background and what youtube says about it
pub struct Playable {
    pub buffer: Arc<StreamBuffer>,
    pub duration: Option<f64>,
    pub loudness_db: Option<f64>,
    pub meta: StreamMeta,
}

// an album or a playlist, the way their page shows it
#[derive(Clone, Default)]
pub struct Collection {
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    // raw style key (gt, gb, bl, bd) or custom picked image path for generated/custom playlist covers
    pub cover_choice: Option<String>,
    pub description: Option<String>,
    pub creator: Option<String>,
    pub created_at: Option<i64>,
    pub is_pinned: bool,
    pub device_name: Option<String>,
    pub songs: Vec<SongItem>,
    pub continuation: Option<String>,
}

// which album or playlist to open, the id is youtube's browse id for albums and the playlist id for playlists
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionId {
    Album(String),
    Playlist(String),
}

// storage numbers shown in settings -> storage
#[derive(Clone, Copy, Debug, Default)]
pub struct StorageStats {
    pub library_bytes: u64,
    pub local_tracks: usize,
    pub local_bytes: u64,
    pub covers_bytes: u64,
}

pub enum Reply {
    // the queue, song and second left playing last time, sent once at startup
    Session(Option<PlayerSession>),
    Home(Result<HomePage, String>),
    // one kind of home's recommendation rows, sent as soon as it's ready rather than waiting on the slowest
    Recommended(RowKind, Vec<FeedSection>),
    // a picture picked for the playlist sheet's cover
    PickedPicture(PathBuf),
    PickedFont(PathBuf),
    // live shows and music videos off the pages of the artists played most
    ArtistVideos { live: Vec<SongItem>, music: Vec<SongItem> },
    Collection { id: CollectionId, result: Result<Collection, String> },
    PlaylistMore { id: String, result: Result<(Vec<SongItem>, Option<String>), String> },
    PlaylistAnalytics(Box<mochy_core::playlist_analytics::PlaylistAnalytics>),
    Image { key: String, pixels: Option<Pixels> },
    // the lyrics found, and every source that answered, for the source picker
    Lyrics { song_id: String, lyrics: Option<Lyrics>, picked: Option<LyricsProvider> },
    ImportedLyrics { song: SongItem, lyrics: Lyrics },
    TranslatedLyrics { song_id: String, language: &'static str, lyrics: Option<Lyrics> },
    // which sources have lyrics for a song and how well timed they are (3 word, 2 line, 1 plain)
    LyricsScan { song_id: String, found: Vec<(LyricsProvider, i32)> },
    Canvas { song_id: String, clip: Option<PathBuf> },
    CollectionCanvas { key: String, clip: Option<PathBuf> },
    Stream { song_id: String, handoff: Option<String>, result: Result<Playable, String> },
    // the playing song from the source picked for it by hand
    PlayFrom { song_id: String, from: String, result: Result<Playable, String> },
    Next { song_id: String, result: Result<NextResult, String> },
    // more songs for autoplay, carrying on the radio that seed started
    More { seed: String, result: Result<NextResult, String> },
    Settings(AppSettings),
    Storage(StorageStats),
    Toast(String),
    // the same for something that went well
    Cheer(String),
    // every speaker this computer has, for the device output page
    Outputs(Vec<crate::audio::OutputChoice>),
    Integration(IntegrationNews),
    Update(UpdateNews),
    Search { query: String, filter: Option<String>, result: Result<SearchOutcome, String> },
    SearchMore { query: String, filter: String, result: Result<(Vec<YTItem>, Option<String>), String> },
    SearchSuggestions { query: String, suggestions: SearchSuggestions },
    Moods(Result<Vec<MoodSection>, String>),
    Category { browse_id: String, result: Result<Vec<YTItem>, String> },
    MoodCovers { browse_id: String, params: Option<String>, covers: Vec<String> },
    Artist { id: String, result: Result<ArtistData, String> },
    ArtistEditorial { id: String, apple: Option<crate::canvas::ArtistEditorial> },
    ArtistAvatars(Vec<(String, String)>),
    Profiles(ProfileNews),
    Modules(Vec<Module>),
    ModuleCatalog(Result<Vec<modules::CatalogEntry>, String>),
    MonochromeStatus(monochrome::StatusSnapshot),
    ModuleChecked { id: String, result: Result<String, String> },
    // a look's own copy is ready, so its page can open
    ModuleCopied(String),
    McpStatus(mochy_core::mcp::McpStatus),
    ArtistClip { id: String, clip: Option<PathBuf> },
    SongAbout { song_id: String, about: mochy_core::song_about::SongAbout },
    VideoStream { song_id: String, stream: Option<mochy_core::youtube::models::VideoStreamInfo> },
    FlowVideoUrl { song_id: String, url: String, width: u32, height: u32 },
    VideoChoices { song_id: String, videos: Vec<SongItem> },
    LocalTracks { tracks: Vec<mochy_core::local::LocalTrack>, scanning: bool },
    ResetReady,
}

// what came back from the profile list, either the list after a change, a passcode check, or a problem
pub enum ProfileNews {
    Changed(Registry),
    Checked { id: String, result: Check },
    Failed(String),
}

// changes to the profile list, passcodes are hashed slowly on purpose so all of it runs off the ui thread
pub enum ProfileEdit {
    Create(String),
    Rename { id: String, name: String },
    Delete(String),
    Passcode { id: String, code: Option<String> },
    Check { id: String, code: String },
}

// what a search found, the top answer and sections for all, or one flat list with continuation for a filter
#[derive(Clone, Default)]
pub struct SearchOutcome {
    pub top: Option<YTItem>,
    pub sections: Vec<FeedSection>,
    pub items: Vec<YTItem>,
    pub corrected_query: Option<String>,
    pub did_you_mean: Option<String>,
    pub continuation: Option<String>,
}

// an artist's page from youtube, with apple music's banner, bio and moving picture when it has them
#[derive(Clone)]
pub struct ArtistData {
    pub page: ArtistPage,
    pub apple: Option<crate::canvas::ArtistEditorial>,
}

// what github said about updates, and how a download is going
pub enum UpdateNews {
    Available(Release),
    UpToDate { manual: bool },
    CheckFailed { message: String, manual: bool },
    Progress(f32),
    Ready(Prepared),
    Failed(String),
}

// what came back from the scrobble sites and their sign-ins
pub enum IntegrationNews {
    LastfmSignedIn { user: String, session: String },
    LastfmFailed(String),
    ListenbrainzChecked(Result<String, String>),
    ScrobbleFailed(String),
}

// changes to the playlists made on this computer
pub enum PlaylistEdit {
    // songs into one of yours, one from a song's sheet or a whole album or playlist
    AddAll { songs: Vec<SongItem>, playlist_id: String, name: String },
    // songs restored from the 7-second undo banner
    Restore { songs: Vec<SongItem>, playlist_id: String, name: String },
    Remove { song_id: String, playlist_id: String },
    // a song dragged onto another's spot in one of yours
    Move { playlist_id: String, song_id: String, onto: String },
    // a new playlist of yours, with its cover and the songs it was made for already in it
    Create { id: String, name: String, description: Option<String>, cover: Option<CoverPick>, songs: Vec<SongItem> },
    // a new name and description, and a new cover when one was picked
    Edit { id: String, name: String, description: Option<String>, cover: Option<CoverPick> },
    Delete(String),
    TogglePin(String),
    // a device's playlist shown among your own playlists and in the sidebar, or taken back out
    ToggleInMine(String),
}

// a playlist cover chosen in its sheet, one of the drawn styles by its key, or a picture on disk still to be cropped
#[derive(Clone, Debug)]
pub enum CoverPick {
    Style(String),
    Picture(PathBuf),
}

// which lyrics to fetch, the usual (a remembered pick or the best source), a fresh automatic search, or one source in particular
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricsPick {
    Usual,
    Auto,
    Provider(LyricsProvider),
}

// library answers travel on their own channel so the shell can read them alongside network replies
#[allow(dead_code)]
pub enum LibraryReply {
    Snapshot(LibrarySnapshot),
    Stats {
        stats: ListeningStats,
        available: HashSet<StatsRange>,
        first_day: Option<NaiveDate>,
    },
    StatsGenres(HashMap<String, String>),
    StatsYears(HashMap<String, i32>),
    YearRecap(YearRecap),
    ExportDone(String),
    CoverError(String),
}

// mochy link and remote playback events coming back from the background hub
#[allow(dead_code)]
pub enum LinkReply {
    State(LinkStateView),
    Command(Value),
    Toast(String),
    PairResult(Result<DeviceView, String>),
    PairingResult(Result<PairingView, String>),
    SyncResult { id: String, result: Result<String, String> },
    RemoteError(String),
    // a device finished pairing with this computer, whichever side started it
    Paired { id: String, name: String },
}

enum Request {
    Home,
    Recommend { hide_explicit: bool },
    Image { key: String, url: String, width: u32, height: u32, blur: f32, fit: bool },
    Lyrics(SongItem, LyricsPick),
    ImportLyrics(SongItem),
    TranslateLyrics(SongItem, &'static str),
    LyricsScan(SongItem),
    SetLyricsOffset { song_id: String, offset_ms: i32 },
    Canvas { song: SongItem, high_quality: bool },
    CollectionCanvas { key: String, title: String, artist: String, is_album: bool, first_song: Option<SongItem>, high_quality: bool },
    Stream { song: SongItem, high_quality: bool, fresh: bool, handoff: Option<String> },
    PlayFrom { song: SongItem, module: Module, high_quality: bool },
    DownloadSong { song: SongItem, high_quality: bool },
    DownloadVideoOnly { song: SongItem },
    PickLocalVideo { song_id: String },
    PickFont,
    DownloadPlaylist { playlist: DownloadPlaylist, continuation: Option<String>, high_quality: bool },
    RetryDownloadLyrics(Option<String>),
    SaveDownloadCovers,
    UngroupDownload(String),
    DeleteDownloadPlaylist(String),
    RemoveDownload { id: String, cancel: bool },
    OpenDownloadsFolder(Option<String>),
    PickDownloadsFolder,
    SetDownloadsFolder(Option<String>),
    SaveDevicePlaylistLocal { title: String, cover: Option<String>, songs: Vec<SongItem>, update_id: Option<String> },
    // songs keep failing, so playback's connections and youtube session start over
    Recover,
    Next(String),
    More { seed: String, continuation: Option<String> },
    Collection(CollectionId),
    PlaylistMore { id: String, token: String },
    PlaylistAnalytics {
        id: String,
        songs: Vec<SongItem>,
        created_at: Option<i64>,
        rank: usize,
        total_ranked: usize,
        tier: String,
    },
    RecordPlaylistVisit(String),
    RecordPlaylistPlay(String),
    ExportPlaylist {
        title: String,
        songs: Vec<SongItem>,
        format: String, // "m3u" or "pls" or "csv"
    },
    ImportPlaylist,
    Library,
    Stats(StatsRange),
    StatsGenres(Vec<String>),
    StatsYears(Vec<(String, String, String)>),
    YearRecap(i32),
    ExportHistoryCsv,
    ExportHistoryJson,
    SetPlaylistCover { playlist_id: String, cover: Option<String> },
    PickPlaylistCover { playlist_id: String },
    PickPicture,
    Outputs,
    // a song living on a paired phone, copied into this computer's music folder
    SaveFromDevice(SongItem),
    ToggleLike(SongItem),
    Playlist(PlaylistEdit),
    RecordPlay { song: SongItem, at: i64 },
    SaveSession(PlayerSession),
    RecordListen { song: SongItem, started_ms: i64, listened_ms: i64 },
    CheckpointListen(PendingListen),
    GetSettings,
    UpdateSettings(AppSettings),
    StorageStats,
    ClearCache,
    ResetApp,
    ExportUserData,
    ImportUserData,
    PickMusicFolder,
    PickLocalFiles,
    ScanOsLocal,
    LocalTracks,
    RemoveLocalFolder(String),
    RemoveLocalFile(String),
    RescanLocal,
    LinkState,
    LinkOpenPairing,
    LinkClosePairing,
    LinkPair { peer_id: Option<String>, address: Option<String>, code: String },
    LinkUpdateDevice { id: String, patch: Value },
    LinkUnlink(String),
    LinkSync(String),
    LinkSyncProfile(String),
    LinkRemoteStart(String),
    LinkRemoteStop,
    LinkRemoteWatch(bool),
    LinkRemoteCommand { action: String, position: Option<f64>, value: Option<Value> },
    LinkRemoteQueue { action: String, index: i64 },
    LinkRemotePlay { songs: Vec<SongItem>, index: usize, position: f64, mode: String, title: Option<String> },
    LinkHandOver { id: String, songs: Vec<SongItem>, index: usize, position: f64, paused: bool },
    LinkTakeOver(String),
    LinkUpdatePlayer(PlayerMirror),
    NowPlaying(Accounts, Listen),
    Scrobble(Accounts, Listen),
    LastfmConnect { key: String, secret: String },
    ListenbrainzCheck(String),
    CheckUpdate { previews: bool, manual: bool },
    Search { query: String, filter: Option<String>, hide_explicit: bool },
    SearchMore { query: String, filter: String, token: String, hide_explicit: bool },
    SearchSuggestions { query: String, hide_explicit: bool },
    Moods,
    Category { browse_id: String, params: Option<String> },
    MoodCovers { browse_id: String, params: Option<String> },
    Artist(String),
    ArtistEditorial { id: String, name: String },
    ArtistAvatars(Vec<(Option<String>, String)>),
    Profile(ProfileEdit),
    Modules,
    ModuleCatalog,
    ModuleAdd(String),
    ModulePickFile,
    ModuleSave(Module),
    ModuleRemove(String),
    MonochromeStatus,
    MonochromeSetEnabled(bool),
    MonochromeAddServer(String),
    MonochromeRemoveServer(String),
    MonochromeSetStreamQuality(monochrome::Quality),
    MonochromeSetDownloadQuality(monochrome::Quality),
    MonochromeSetStreamAttempts(usize),
    MonochromeSetDownloadAttempts(usize),
    MonochromeTest,
    MonochromeCheck,
    ModuleSort(Vec<String>),
    ModuleCheck(Module),
    ModuleCopy(String),
    ModuleShare(Module),
    ArtistClip { id: String, url: String, high_quality: bool },
    SongAbout(SongItem),
    VideoStream { song: SongItem, high_quality: bool },
    VideoStreamCapped { song: SongItem, max_height: u32 },
    VideoStreamForId { song_id: String, video_id: String, max_height: u32 },
    SearchVideos { song_id: String, query: String },
    DownloadUpdate(Release),
    McpRestart,
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Backend {
    pub(crate) downloads: Arc<Downloads>,
    // files, accounts and the sync with youtube music
    pub imports: Imports,
    requests: tokio::sync::mpsc::UnboundedSender<Request>,
    discord: Discord,
    replies: mpsc::Receiver<Reply>,
    library_replies: mpsc::Receiver<LibraryReply>,
    link_replies: mpsc::Receiver<LinkReply>,
    mcp_commands: mpsc::Receiver<crate::mcp::McpCommand>,
}

impl Backend {
    // wake is called whenever an answer lands, so an idle window knows to draw it
    pub fn start(wake: Wake) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(6)
            .enable_all()
            .thread_name("mochy-core")
            .build()
            .map_err(|e| format!("Couldn't start the background worker ({e})."))?;
        let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel::<Request>();
        let (outgoing, replies) = mpsc::channel();
        let (lib_outgoing, library_replies) = mpsc::channel();
        let (link_outgoing, link_replies) = mpsc::channel();
        let (mcp_tx, mcp_commands) = mpsc::channel();
        let req_loop = requests.clone();
        // finish a pending full app reset before opening any profile, library, or download store
        let base_dir = profiles::base_dir();
        if base_dir.join(".mochy-reset").exists() {
            if let Ok(entries) = std::fs::read_dir(&base_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    // keep the live single-instance lock & loopback address files intact
                    if name == "instance.lock" || name == "instance.addr" {
                        continue;
                    }
                    let path = entry.path();
                    if path.is_dir() {
                        let _ = std::fs::remove_dir_all(&path);
                    } else {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
            let _ = std::fs::remove_file(base_dir.join(".mochy-reset"));
        }
        let profile_dir = profiles::active_data_dir();
        // Read once before the first frame. A standalone build has no installer seed.
        let path = profile_dir.join("Library.json");
        let library = Library::open(path.clone());
        #[cfg(windows)]
        if let Some(seed) = std::env::current_exe().ok()
            .and_then(|exe| std::fs::read_to_string(exe.with_file_name("Mochy.locale")).ok())
        {
            let mut settings = runtime.block_on(library.get_settings());
            let key = "/behavior/language";
            if !path.exists() && settings.prefs.pointer(key).is_none()
                && matches!(seed.trim(), "es" | "en" | "ko" | "fr" | "pt-BR")
            {
                settings.prefs["behavior"]["language"] = serde_json::json!(seed.trim());
                runtime.block_on(library.update_settings(settings.clone()))?;
            }
            crate::i18n::set_choice(settings.prefs.pointer(key).and_then(Value::as_str).unwrap_or("system"));
        }
        let downloads = Arc::new(Downloads::new(&profile_dir));
        {
            let s = runtime.block_on(library.get_settings());
            if let Some(custom) = s.prefs.pointer("/downloads/folder").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                downloads.set_root(Some(PathBuf::from(custom)));
            }
        }
        let download_store = downloads.clone();
        let ask_again = requests.clone();
        let refresh = Box::new(move || {
            let _ = ask_again.send(Request::Library);
            let _ = ask_again.send(Request::GetSettings);
        });
        let imports = Imports::new(library.clone(), runtime.handle().clone(), wake.clone(), refresh);
        let likes = imports.clone();
        std::thread::Builder::new()
            .name("mochy-backend".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let innertube = InnerTube::new();
                    let flow_proxy = mochy_core::youtube::flow_proxy::FlowProxy::start(innertube.http.clone()).await.ok();
                    let lyrics = LyricsService::new(innertube.clone());
                    let recommender = Recommender::new(innertube.clone());

                    download_store.load_saved();
                    let local = LocalMusic::new(&library.data_dir());
                    let genre_cache = Arc::new(ArtistGenreCache::open(library.data_dir().join(GENRE_CACHE_FILE)));
                    let year_cache = Arc::new(TrackYearCache::open(library.data_dir().join(YEAR_CACHE_FILE)));
                    let mods = Arc::new(tokio::sync::RwLock::new(modules::load(&library.data_dir())));
                    let mono_ua = format!("Mochy/{} ({})", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
                    let monochrome = Arc::new(MonochromeClient::open(&library.data_dir(), mono_ua));
                    // which source each song was switched to by hand, so it stays there when it's played again
                    let picks: Arc<Mutex<HashMap<String, String>>> = Arc::default();
                    let link = LinkHub::new(library.clone(), local.clone());
                    // caps concurrent cover decodes so startup shelves never pile up dozens of decoded bitmaps in ram
                    let image_gate = Arc::new(tokio::sync::Semaphore::new(4));
                    // caps concurrent mood category cover prefetches to avoid YouTube rate-limiting
                    let mood_gate = Arc::new(tokio::sync::Semaphore::new(3));
                    let download_gate = Arc::new(tokio::sync::Semaphore::new(2));
                    let lyrics_batch = Arc::new(tokio::sync::Semaphore::new(1));
                    let cover_batch = Arc::new(tokio::sync::Semaphore::new(1));
                    let cover_gate = Arc::new(tokio::sync::Semaphore::new(4));

                    // start mochy link in the background so pairing, mDNS, remote control and library sync stay live
                    let ev_link = link_outgoing.clone();
                    let ev_wake = wake.clone();
                    let ev_req = req_loop.clone();
                    let ev_lib = lib_outgoing.clone();
                    let lib_for_ev = library.clone();
                    link.start(env!("CARGO_PKG_VERSION"), move |event, payload| {
                        match event {
                            "link://changed" | "link://remote" | "link://controller" => {
                                let _ = ev_req.send(Request::LinkState);
                            }
                            "link://paired" => {
                                let _ = ev_req.send(Request::LinkState);
                                let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                if !id.is_empty() && ev_link.send(LinkReply::Paired { id, name }).is_ok() {
                                    ev_wake();
                                }
                            }
                            "link://command" => {
                                if ev_link.send(LinkReply::Command(payload)).is_ok() {
                                    ev_wake();
                                }
                            }
                            "link://toast" => {
                                if let Some(msg) = payload.as_str().or_else(|| payload.get("message").and_then(|v| v.as_str())) {
                                    if ev_link.send(LinkReply::Toast(msg.to_string())).is_ok() {
                                        ev_wake();
                                    }
                                }
                            }
                            "library://changed" => {
                                let _ = ev_req.send(Request::Library);
                            }
                            "settings://changed" => {
                                let _ = ev_req.send(Request::GetSettings);
                            }
                            "link://unreachable" => {
                                // a phone answers this computer but can't call it: check the firewall and put it right
                                let (tell, wake) = (ev_link.clone(), ev_wake.clone());
                                std::thread::spawn(move || {
                                    let outcome = crate::firewall::ensure(true);
                                    if let Some(msg) = crate::firewall::message(outcome, true) {
                                        if tell.send(LinkReply::Toast(msg.into())).is_ok() {
                                            wake();
                                        }
                                    }
                                });
                            }
                            "link://log" => {
                                if let Some(line) = payload.as_str() {
                                    crate::diag::log(line);
                                }
                            }
                            "link://synced" => {
                                if let Some(id) = payload.get("id").and_then(|v| v.as_str()).map(str::to_string) {
                                    let ok = payload.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                                    let result = if ok {
                                        Ok(payload.get("message").and_then(|v| v.as_str()).unwrap_or_default().to_string())
                                    } else {
                                        Err(payload.get("error").and_then(|v| v.as_str()).unwrap_or("Sync failed").to_string())
                                    };
                                    let _ = ev_link.send(LinkReply::SyncResult { id, result });
                                    let _ = ev_req.send(Request::LinkState);
                                    ev_wake();
                                }
                            }
                            _ => {}
                        }
                        let _ = (&ev_lib, &lib_for_ev);
                    })
                    .await;
                    link.window_shown();
                    if library.needs_recovery() {
                        let _ = outgoing.send(Reply::Toast("Couldn't open the library. The original will be backed up before saving.".into()));
                        wake();
                    }
                    // a song the app was closed in the middle of last time counts now, and goes to the paired devices with the next sync
                    if let Err(message) = library.finish_pending_listen().await {
                        let _ = outgoing.send(Reply::Toast(message));
                        wake();
                    }

                    // phones reach this computer only once windows firewall lets this exe take calls, asked once per exe
                    {
                        let (tell, wake) = (link_outgoing.clone(), wake.clone());
                        std::thread::spawn(move || {
                            let outcome = crate::firewall::ensure(false);
                            if let Some(msg) = crate::firewall::message(outcome, false) {
                                if tell.send(LinkReply::Toast(msg.into())).is_ok() {
                                    wake();
                                }
                            }
                        });
                    }

                    // send initial settings and link state right away
                    let initial_settings = library.get_settings().await;
                    let mcp_host = Arc::new(tokio::sync::Mutex::new(crate::mcp::McpHost::new(
                        innertube.clone(),
                        library.clone(),
                        mcp_tx.clone(),
                        outgoing.clone(),
                        wake.clone(),
                    )));
                    mcp_host.lock().await.sync(crate::mcp::mcp_enabled(&initial_settings)).await;
                    let _ = outgoing.send(Reply::Settings(initial_settings.clone()));
                    let _ = outgoing.send(Reply::Session(library.get_session().await));
                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                    wake();

                    // rescan local music folders and imported files in the background without blocking startup
                    {
                        let local_bg = local.clone();
                        let folders = initial_settings.shared_folders.clone();
                        let files = initial_settings.local_files.clone();
                        let out_bg = outgoing.clone();
                        let wk_bg = wake.clone();
                        let req_bg = req_loop.clone();
                        tokio::spawn(async move {
                            if !folders.is_empty() || !files.is_empty() {
                                local_bg.rescan(folders, files).await;
                                let _ = out_bg.send(Reply::LocalTracks { tracks: local_bg.all().await, scanning: false });
                                wk_bg();
                                let _ = req_bg.send(Request::LinkState);
                            }
                        });
                    }

                    likes.resume();
                    while let Some(request) = incoming.recv().await {
                        let likes = likes.clone();
                        let downloads = download_store.clone();
                        let download_gate = download_gate.clone();
                        let lyrics_batch = lyrics_batch.clone();
                        let cover_batch = cover_batch.clone();
                        let cover_gate = cover_gate.clone();
                        let requests = req_loop.clone();
                        let mods = mods.clone();
                        let monochrome = monochrome.clone();
                        let picks = picks.clone();
                        let recommender = recommender.clone();
                        let genre_cache = genre_cache.clone();
                        let year_cache = year_cache.clone();
                        let image_gate = image_gate.clone();
                        let mood_gate = mood_gate.clone();
                        let mcp_host = mcp_host.clone();
                        let flow_proxy = flow_proxy.clone();
                        let (innertube, lyrics, library, local, link, outgoing, lib_outgoing, link_outgoing, wake) = (
                            innertube.clone(),
                            lyrics.clone(),
                            library.clone(),
                            local.clone(),
                            link.clone(),
                            outgoing.clone(),
                            lib_outgoing.clone(),
                            link_outgoing.clone(),
                            wake.clone(),
                        );
                        tokio::spawn(async move {
                            let result = async { Ok::<_, String>(match request {
                                Request::Home => Some(Reply::Home(innertube.home(None).await)),
                                Request::Recommend { hide_explicit } => {
                                    recommend(&recommender, &library, hide_explicit, &outgoing, &wake).await;
                                    None
                                }
                                Request::Image { key, url, width, height, blur, fit } => {
                                    let _permit = image_gate.acquire_owned().await.ok();
                                    let pixels = match own_art(&link, &local, &downloads, &url).await {
                                        Some(Some(bytes)) => tokio::task::spawn_blocking(move || cover_pixels(&bytes, width, height, blur, false, fit)).await.ok().flatten(),
                                        Some(None) => None,
                                        None => fetch_image(&innertube, url, width, height, blur, fit).await,
                                    };
                                    Some(Reply::Image { key, pixels })
                                }
                                Request::Lyrics(song, pick) => {
                                    let song_id = song.id.clone();
                                    let query = LyricsQuery::from_song(&song, None, None);
                                    let saved = (pick == LyricsPick::Usual).then(|| downloads.manual_lyrics(&song).or_else(|| downloads.lyrics(&song))).flatten();
                                    let (mut best, mut picked) = match pick {
                                        LyricsPick::Provider(p) => {
                                            let found = lyrics.all_candidates(query, &[p]).await.into_iter().next().map(|c| c.lyrics);
                                            if let Some(l) = found.clone() {
                                                lyrics.choose(l, &song_id).await;
                                            }
                                            (found, Some(p))
                                        }
                                        LyricsPick::Usual if saved.is_some() => (saved, None),
                                        LyricsPick::Auto | LyricsPick::Usual => {
                                            if matches!(pick, LyricsPick::Auto) {
                                                lyrics.forget(&song_id).await;
                                            }
                                            // a sidecar .lrc beside a local audio file wins before hitting network providers
                                            let mut from_local = None;
                                            if song.source.as_deref() == Some("local") {
                                                if let Some(lrc) = local.sidecar_lyrics(&song_id).await {
                                                    if let Some(mut parsed) = mochy_core::lyrics::parser::LyricsParser::parse(&lrc, LyricsProvider::Module) {
                                                        parsed.provider_name = "Local .lrc".into();
                                                        from_local = Some(parsed);
                                                    }
                                                }
                                            }
                                            let found = match from_local {
                                                Some(found) => Some(found),
                                                None => usual_lyrics(&song, &innertube, &lyrics, &library, &mods, false).await,
                                            };
                                            (found, None)
                                        }
                                    };
                                    if pick == LyricsPick::Usual {
                                        if let Some(manual) = downloads.manual_lyrics(&song) {
                                            best = Some(manual);
                                            picked = Some(LyricsProvider::Module);
                                        }
                                    }
                                    if let Some(ref mut found) = best {
                                        if pick != LyricsPick::Usual || downloads.ready_without_lyrics(&song) {
                                            if let Err(error) = downloads.save_lyrics(&song, found, pick == LyricsPick::Usual) {
                                                crate::diag::log(&format!("Couldn't save offline lyrics for {song_id}: {error}"));
                                            }
                                        }
                                        let hangul = crate::shell::romanize::HANGUL.load(std::sync::atomic::Ordering::Relaxed);
                                        crate::shell::romanize::populate_romanisation(found, hangul, crate::i18n::korean()).await;
                                    }
                                    Some(Reply::Lyrics { song_id, lyrics: best, picked })
                                }
                                Request::ImportLyrics(song) => {
                                    let Some(path) = crate::system::pick_file(crate::i18n::tr_str("Import lyrics"), crate::i18n::tr_str("Lyrics files"), &["lrc", "txt"]).await else {
                                        return Ok(None);
                                    };
                                    let result = tokio::task::spawn_blocking(move || read_manual_lyrics(&path)).await
                                        .unwrap_or_else(|_| Err("Couldn't read this lyrics file."));
                                    match result {
                                        Ok(mut lyrics) => {
                                            if let Err(error) = downloads.save_manual_lyrics(&song, lyrics.clone()) {
                                                crate::diag::log(&format!("Couldn't save imported lyrics: {error}"));
                                                Some(Reply::Toast("Couldn't save these lyrics.".into()))
                                            } else {
                                                let hangul = crate::shell::romanize::HANGUL.load(std::sync::atomic::Ordering::Relaxed);
                                                crate::shell::romanize::populate_romanisation(&mut lyrics, hangul, crate::i18n::korean()).await;
                                                Some(Reply::ImportedLyrics { song, lyrics })
                                            }
                                        }
                                        Err(message) => Some(Reply::Toast(message.into())),
                                    }
                                }
                                Request::TranslateLyrics(song, language) => {
                                    let song_id = song.id.clone();
                                    let source = downloads::original_song(song);
                                    let available = source.source.is_none() && source.id.len() == 11
                                        && source.id.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-');
                                    let mut translated = None;
                                    if available {
                                        translated = downloads.translated_lyrics(&source.id, language);
                                        if translated.is_none() {
                                            translated = innertube.translated_caption_lyrics(&source.id, language).await.ok().flatten()
                                                .and_then(|raw| mochy_core::lyrics::parser::LyricsParser::parse(&raw, LyricsProvider::YouTubeCaptions));
                                            if let Some(lyrics) = &translated {
                                                let _ = downloads.cache_translation(&source.id, language, lyrics);
                                            }
                                        }
                                    }
                                    Some(Reply::TranslatedLyrics { song_id, language, lyrics: translated })
                                }
                                Request::LyricsScan(song) => {
                                    let song_id = song.id.clone();
                                    let providers = library.get_settings().await.ordered_enabled_providers();
                                    let all = lyrics.all_candidates(LyricsQuery::from_song(&song, None, None), &providers).await;
                                    Some(Reply::LyricsScan { song_id, found: all.iter().map(|c| (c.provider, c.lyrics.sync_raw)).collect() })
                                }
                                Request::SetLyricsOffset { song_id, offset_ms } => {
                                    library.set_lyrics_offset(&song_id, offset_ms).await?;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::Canvas { song, high_quality } => {
                                    let clip = crate::canvas::song_clip(&innertube.http, &song, high_quality).await;
                                    Some(Reply::Canvas { song_id: song.id, clip })
                                }
                                Request::CollectionCanvas { key, title, artist, is_album, first_song, high_quality } => {
                                    let clip = crate::canvas::collection_clip(&innertube.http, &key, &title, &artist, is_album, first_song.as_ref(), high_quality).await;
                                    Some(Reply::CollectionCanvas { key, clip })
                                }
                                Request::Stream { song, high_quality, fresh, handoff } => {
                                    let song_id = song.id.clone();
                                    let pick = picks.lock().ok().and_then(|picks| picks.get(&song_id).cloned());
                                    if let Some(playable) = downloads.playable(&song).filter(|_| pick.is_none()) {
                                        return Ok(Some(Reply::Stream { song_id, handoff, result: Ok(playable) }));
                                    }
                                    if song.source.as_deref() == Some(downloads::SOURCE) {
                                        let result = Err("This download is no longer available.".into());
                                        return Ok(Some(Reply::Stream { song_id, handoff, result }));
                                    }
                                    if fresh {
                                        innertube.invalidate_stream(&song_id).await;
                                    }
                                    // sources above youtube music get the first go, and the ones under it step in when youtube can't play a song
                                    let (first, last) = match song.source {
                                        None => modules::around_youtube(&mods.read().await, pick.as_deref()),
                                        Some(_) => Default::default(),
                                    };
                                    let mut result = linked_or_local(&link, &local, &downloads, &song).await;
                                    if song.source.as_deref() == Some("monochrome") && result.is_none() {
                                        let mono_id = song.id.strip_prefix("mono:").unwrap_or(&song.id).to_string();
                                        let artist = song.artist_names();
                                        let album = song.album.as_ref().map(|a| a.name.clone());
                                        let duration_ms = song.duration.map(|s| s * 1000);
                                        let quality = monochrome.stream_quality();
                                        match resolve_monochrome_exact_with_retries(
                                            &innertube.http,
                                            &monochrome,
                                            &mono_id,
                                            &song.title,
                                            &artist,
                                            album,
                                            duration_ms,
                                            quality,
                                            monochrome.stream_attempts(),
                                            &outgoing,
                                            "Streaming",
                                        )
                                        .await
                                        {
                                            Ok(resolved) => {
                                                let _ = outgoing.send(Reply::Toast(format!("Playing from {} ({}).", resolved.source_label, resolved.quality_label)));
                                                result = Some(Ok(start_monochrome_stream(&innertube, &song_id, resolved)));
                                            }
                                            Err(err) => {
                                                result = Some(Err(format!("Monochrome couldn't play this song: {err}")));
                                            }
                                        }
                                    } else if song.source.is_none() && result.is_none() {
                                        if monochrome.enabled() {
                                            let quality = monochrome.stream_quality();
                                            match resolve_monochrome_with_retries(
                                                &innertube.http,
                                                &monochrome,
                                                &monochrome_query(&song),
                                                quality,
                                                monochrome.stream_attempts(),
                                                &outgoing,
                                                "Streaming",
                                            )
                                            .await
                                            {
                                                Ok(resolved) => {
                                                    let show_toast = library.get_settings().await.prefs.pointer("/advanced/showStreamSourceToast").and_then(Value::as_bool) == Some(true);
                                                    if show_toast {
                                                        let _ = outgoing.send(Reply::Toast(format!("Playing from {} ({}).", resolved.source_label, resolved.quality_label)));
                                                    }
                                                    result = Some(Ok(start_monochrome_stream(&innertube, &song_id, resolved)));
                                                }
                                                Err(err) => {
                                                    crate::diag::log(&format!("monochrome stream failed for {song_id}: {err}"));
                                                }
                                            }
                                        }
                                        if result.is_none() {
                                            result = module_stream(&innertube, &library, &outgoing, &first, &song).await.map(Ok);
                                        }
                                    }
                                    let mut result = match result {
                                        Some(found) => found,
                                        None => start_stream(&innertube, &song_id, high_quality).await,
                                    };
                                    if result.is_err() {
                                        if let Some(found) = module_stream(&innertube, &library, &outgoing, &last, &song).await {
                                            result = Ok(found);
                                        }
                                    }
                                    Some(Reply::Stream { song_id, handoff, result })
                                }
                                Request::PlayFrom { song, module, high_quality } => {
                                    let result = play_from(&innertube, &monochrome, &outgoing, &module, &song, high_quality).await;
                                    if let (Ok(_), Ok(mut picks)) = (&result, picks.lock()) {
                                        picks.insert(song.id.clone(), module.id.clone());
                                    }
                                    Some(Reply::PlayFrom { song_id: song.id, from: module.id, result })
                                }
                                Request::PickLocalVideo { song_id } => {
                                    let Some(path) = crate::system::pick_file("Choose video file", "Video files", &["mp4", "m4v", "mov"]).await else {
                                        return Ok(None);
                                    };
                                    let len = std::fs::metadata(&path).ok().map(|m| m.len());
                                    let stream = mochy_core::youtube::models::VideoStreamInfo {
                                        video_id: song_id.clone(),
                                        url: format!("file://{}", path.to_string_lossy()),
                                        width: 0,
                                        height: 0,
                                        fps: 30,
                                        init_range: None,
                                        index_range: None,
                                        content_length: len,
                                        duration: None,
                                        headers: std::collections::HashMap::new(),
                                    };
                                    // Persist reference into track folder video.json if song is downloaded
                                    let dir = downloads.track_dir(&song_id);
                                    if dir.is_dir() {
                                        let dest_name = path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_else(|| "video.mp4".to_string());
                                        let dest = dir.join(&dest_name);
                                        if dest != path {
                                            let _ = std::fs::copy(&path, &dest);
                                        }
                                        let meta = serde_json::json!({
                                            "fileName": dest_name,
                                            "videoId": song_id,
                                            "width": 0,
                                            "height": 0,
                                            "fps": 30,
                                            "bytes": len.unwrap_or(0),
                                        });
                                        if let Ok(encoded) = serde_json::to_vec(&meta) {
                                            let _ = std::fs::write(dir.join("video.json"), encoded);
                                        }
                                    }
                                    Some(Reply::VideoStream { song_id, stream: Some(stream) })
                                }
                                Request::DownloadVideoOnly { song } => {
                                    let song = downloads::original_song(song);
                                    if let Some(generation) = downloads.video_generation(&song.id) {
                                        let app_settings = library.get_settings().await;
                                        let vid_max_h = crate::shell::settings_prefs::downloads_video_max_height(&app_settings);
                                        let saved_vid_link = app_settings
                                            .prefs
                                            .pointer(&format!("/nowPlaying/videoLinks/{}", song.id))
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string);
                                        let vid_year = year_cache
                                            .look_up(&innertube.http, &[(song.id.clone(), song.artist_names(), song.title.clone())])
                                            .await
                                            .get(&song.id)
                                            .map(|y| y.to_string());
                                        if let Some(staged) = download_linked_video(
                                            &innertube,
                                            &downloads,
                                            &song,
                                            generation,
                                            saved_vid_link.as_deref(),
                                            vid_max_h,
                                            vid_year.as_deref(),
                                            &wake,
                                        )
                                        .await
                                        {
                                            commit_linked_video(&downloads, &song.id, generation, staged);
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::DownloadSong { song, high_quality } => {
                                    let song = downloads::original_song(song);
                                    if let Some((generation, cancelled)) = downloads.begin(song.clone()) {
                                        let app_settings = library.get_settings().await;
                                        let save_video = crate::shell::settings_prefs::downloads_save_video(&app_settings);
                                        let vid_max_h = crate::shell::settings_prefs::downloads_video_max_height(&app_settings);
                                        let saved_vid_link = app_settings
                                            .prefs
                                            .pointer(&format!("/nowPlaying/videoLinks/{}", song.id))
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string);
                                        let vid_year = year_cache
                                            .look_up(&innertube.http, &[(song.id.clone(), song.artist_names(), song.title.clone())])
                                            .await
                                            .get(&song.id)
                                            .map(|y| y.to_string());
                                        wake();
                                        let dl_ref = &downloads;
                                        let it_ref = &innertube;
                                        let wake_ref = &wake;
                                        let song_ref = &song;
                                        let done = tokio::select! {
                                            _ = cancelled => None,
                                            result = async {
                                                let _permit = download_gate.acquire().await.map_err(|e| e.to_string())?;
                                                let lyrics = usual_lyrics(song_ref, it_ref, &lyrics, &library, &mods, false);
                                                let cover = download_song_cover(it_ref, song_ref, &cover_gate);
                                                let video_fut = async {
                                                    if !save_video {
                                                        return None;
                                                    }
                                                    if saved_vid_link.as_deref() == Some("none") {
                                                        return None;
                                                    }
                                                    download_linked_video(
                                                        it_ref,
                                                        dl_ref,
                                                        song_ref,
                                                        generation,
                                                        saved_vid_link.as_deref(),
                                                        vid_max_h,
                                                        vid_year.as_deref(),
                                                        wake_ref,
                                                    )
                                                    .await
                                                };
                                                let (audio_res, video_done) = tokio::join!(
                                                    save_download(it_ref, dl_ref, &monochrome, &mods, &outgoing, song_ref, generation, high_quality, wake_ref, lyrics, cover),
                                                    video_fut,
                                                );
                                                if audio_res.is_ok() {
                                                    if let Some(staged) = video_done {
                                                        commit_linked_video(dl_ref, &song_ref.id, generation, staged);
                                                        wake_ref();
                                                    }
                                                } else if let Some(staged) = video_done {
                                                    let _ = std::fs::remove_file(staged.tmp_path);
                                                }
                                                audio_res
                                            } => Some(result),
                                        };
                                        if let Some(Err(error)) = done {
                                            downloads.fail(&song.id, generation, error);
                                        }
                                        wake();
                                    } else if downloads.ready_without_lyrics(&song) {
                                        let _permit = download_gate.acquire().await.map_err(|e| e.to_string())?;
                                        if downloads.ready_without_lyrics(&song) {
                                            if let Some(found) = usual_lyrics(&song, &innertube, &lyrics, &library, &mods, false).await {
                                                if let Err(error) = downloads.save_lyrics(&song, &found, true) {
                                                    crate::diag::log(&format!("Couldn't save offline lyrics for {}: {error}", song.id));
                                                }
                                                wake();
                                            }
                                        }
                                    }
                                    None
                                }
                                Request::DownloadPlaylist { mut playlist, continuation, high_quality } => {
                                    if !append_playlist_pages(&innertube, &mut playlist.songs, continuation).await {
                                        Some(Reply::Toast("Couldn't load the whole playlist. Try again.".into()))
                                    } else {
                                        for song in &mut playlist.songs {
                                            if song.source.as_deref() == Some(downloads::SOURCE) {
                                                song.source = None;
                                            }
                                        }
                                        let id = playlist.id.clone();
                                        let art = playlist.cover.clone();
                                        let mut queued = std::collections::HashSet::new();
                                        let supported: Vec<_> = playlist.songs.iter()
                                            .filter(|song| downloads::supported(song) && queued.insert(song.id.clone())).cloned().collect();
                                        if supported.is_empty() {
                                            Some(Reply::Toast("This playlist has no downloadable songs.".into()))
                                        } else if downloads.update_playlist(&id, Some(playlist)).is_err() {
                                            Some(Reply::Toast("Couldn't save this playlist in Downloads.".into()))
                                        } else {
                                            for song in supported {
                                                let _ = requests.send(Request::DownloadSong { song, high_quality });
                                            }
                                            wake();
                                            if let Some(url) = art {
                                                if let Some(bytes) = download_cover(&innertube, &url, &cover_gate).await {
                                                    if downloads.save_playlist_cover(&id, &bytes).is_ok() {
                                                        wake();
                                                    }
                                                }
                                            }
                                            None
                                        }
                                    }
                                }
                                Request::RetryDownloadLyrics(id) => {
                                    let Ok(_batch) = lyrics_batch.try_acquire() else {
                                        return Ok(Some(Reply::Toast("Already looking for missing lyrics…".into())));
                                    };
                                    let tracks: Vec<_> = downloads.rows().into_iter().filter(|track| {
                                        matches!(track.status, downloads::Status::Ready { .. }) && !track.has_lyrics
                                            && id.as_ref().is_none_or(|id| track.song.id == *id)
                                    }).map(|track| track.song).collect();
                                    let total = tracks.len();
                                    let mut saved = 0;
                                    for song in tracks {
                                        let _permit = download_gate.acquire().await.map_err(|e| e.to_string())?;
                                        if downloads.ready_without_lyrics(&song) {
                                            let found = usual_lyrics(&song, &innertube, &lyrics, &library, &mods, true).await;
                                            if let Some(found) = found {
                                                match downloads.save_lyrics(&song, &found, true) {
                                                    Ok(true) => { saved += 1; wake(); }
                                                    Ok(false) => {}
                                                    Err(error) => crate::diag::log(&format!("Couldn't save offline lyrics for {}: {error}", song.id)),
                                                }
                                            } else {
                                                crate::diag::log(&format!("No lyrics found after retry for {}", song.id));
                                            }
                                        }
                                    }
                                    Some(Reply::Toast(format!("Saved lyrics for {saved} of {total} songs.")))
                                }
                                Request::SaveDownloadCovers => {
                                    let Ok(_batch) = cover_batch.try_acquire() else {
                                        return Ok(Some(Reply::Toast("Already saving missing covers…".into())));
                                    };
                                    let (saved, total) = save_missing_covers(&downloads, &innertube, &library, &cover_gate, &wake).await;
                                    Some(Reply::Toast(format!("Saved {saved} of {total} missing covers.")))
                                }
                                Request::UngroupDownload(id) => {
                                    let result = downloads.update_playlist(&id, None);
                                    wake();
                                    result.err().map(|_| Reply::Toast("Couldn't update downloaded playlists.".into()))
                                }
                                Request::DeleteDownloadPlaylist(id) => {
                                    let target = downloads.playlists().into_iter().find(|p| p.id == id);
                                    if let Some(playlist) = target {
                                        for song in &playlist.songs {
                                            let _ = downloads.cancel_or_delete(&song.id, false);
                                            let _ = downloads.cancel_or_delete(&song.id, true);
                                        }
                                    }
                                    let result = downloads.update_playlist(&id, None);
                                    wake();
                                    match result {
                                        Ok(()) => Some(Reply::Toast("Deleted downloaded playlist and songs.".into())),
                                        Err(_) => Some(Reply::Toast("Couldn't delete downloaded playlist.".into())),
                                    }
                                }
                                Request::OpenDownloadsFolder(song_id) => {
                                    let path = match song_id {
                                        Some(id) => {
                                            let dir = downloads.track_dir(&id);
                                            if dir.exists() { dir } else { downloads.root() }
                                        }
                                        None => downloads.root(),
                                    };
                                    let _ = std::fs::create_dir_all(&path);
                                    open_dir(&path);
                                    None
                                }
                                Request::PickDownloadsFolder => {
                                    if let Some(folder) = crate::system::pick_folder("Choose downloads folder").await {
                                        let path_str = folder.to_string_lossy().into_owned();
                                        let mut s = library.get_settings().await;
                                        s.prefs["downloads"]["folder"] = serde_json::json!(path_str);
                                        let saved = library.update_settings(s).await?;
                                        downloads.set_root(Some(folder));
                                        downloads.load_saved();
                                        let _ = outgoing.send(Reply::Settings(saved));
                                        let _ = outgoing.send(Reply::Toast("Downloads folder updated.".into()));
                                        wake();
                                    }
                                    None
                                }
                                Request::SetDownloadsFolder(folder) => {
                                    downloads.set_root(folder.map(PathBuf::from));
                                    downloads.load_saved();
                                    wake();
                                    Some(Reply::Toast("Downloads folder reset to default.".into()))
                                }
                                Request::SaveDevicePlaylistLocal { title, cover, songs, update_id } => {
                                    let now_ms = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_millis() as i64)
                                        .unwrap_or(0);
                                    let id = update_id.unwrap_or_else(|| format!("local-{now_ms}"));
                                    let is_new = !library.snapshot().await.playlists.iter().any(|p| p.id == id);
                                    if is_new {
                                        library.create_playlist(id.clone(), title.clone(), None, cover).await?;
                                    }
                                    let clean: Vec<SongItem> = songs.into_iter().map(downloads::original_song).collect();
                                    if !clean.is_empty() {
                                        library.add_all_to_playlist(clean, &id).await?;
                                    }
                                    let snap = library.snapshot().await;
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(snap));
                                    wake();
                                    Some(Reply::Toast(if is_new {
                                        format!("Saved \u{201c}{title}\u{201d} to your playlists.")
                                    } else {
                                        format!("Updated \u{201c}{title}\u{201d}.")
                                    }))
                                }
                                Request::RemoveDownload { id, cancel } => {
                                    let result = downloads.cancel_or_delete(&id, cancel);
                                    wake();
                                    result.err().map(|_| Reply::Toast("Couldn't remove this download.".into()))
                                }
                                Request::Recover => {
                                    innertube.recover().await;
                                    None
                                }
                                Request::Collection(id) => {
                                    let result = load_collection(&innertube, &library, &id).await;
                                    Some(Reply::Collection { id, result })
                                }
                                Request::PlaylistMore { id, token } => {
                                    let result = innertube.playlist_continuation(&token).await.map_err(|e| e.to_string());
                                    Some(Reply::PlaylistMore { id, result })
                                }
                                Request::PlaylistAnalytics { id, songs, created_at, rank, total_ranked, tier } => {
                                    let data = library.compute_playlist_analytics(&id, &songs, created_at, rank, total_ranked, tier).await;
                                    Some(Reply::PlaylistAnalytics(Box::new(data)))
                                }
                                Request::RecordPlaylistVisit(pid) => {
                                    let _ = library.record_playlist_visit(&pid).await;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::RecordPlaylistPlay(pid) => {
                                    let _ = library.record_playlist_play(&pid).await;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::ExportPlaylist { title, songs, format } => {
                                    let safe_name: String = title
                                        .chars()
                                        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
                                        .collect();
                                    let base = safe_name.trim();
                                    let stem = if base.is_empty() { "playlist" } else { base };
                                    let (ext, kind) = if format.eq_ignore_ascii_case("pls") {
                                        ("pls", "PLS Playlist")
                                    } else if format.eq_ignore_ascii_case("csv") {
                                        ("csv", "CSV Spreadsheet")
                                    } else {
                                        ("m3u8", "M3U8 Playlist")
                                    };
                                    let suggested = format!("{stem}.{ext}");
                                    let Some(dest) = crate::system::save_file("Export playlist", &suggested, kind, &[ext]).await else {
                                        return Ok(None);
                                    };
                                    let msg = match write_playlist_export(&downloads, &dest, &songs, ext) {
                                        Ok(()) => format!("Exported to {}", dest.file_name().unwrap_or_default().to_string_lossy()),
                                        Err(e) => format!("Export failed: {e}"),
                                    };
                                    Some(Reply::Toast(msg))
                                }
                                Request::ImportPlaylist => {
                                    let Some(file) = crate::system::pick_file(
                                        "Import playlist",
                                        "Playlist files",
                                        &["m3u", "m3u8", "pls", "csv"],
                                    ).await else {
                                        return Ok(None);
                                    };
                                    let name = file
                                        .file_stem()
                                        .map(|s| s.to_string_lossy().trim().to_string())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| "Imported playlist".into());
                                    let text = std::fs::read_to_string(&file).map_err(|e| format!("Couldn't read file: {e}"))?;
                                    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                                    let songs = parse_imported_playlist(&text, &ext);
                                    if songs.is_empty() {
                                        return Ok(Some(Reply::Toast("No playable tracks found in that file.".into())));
                                    }
                                    let count = songs.len();
                                    let pid = mochy_core::library::new_playlist_id();
                                    library.create_playlist(pid.clone(), name.clone(), None, None).await?;
                                    library.add_all_to_playlist(songs, &pid).await?;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    Some(Reply::Toast(format!("Imported \u{201c}{name}\u{201d} ({count} tracks).")))
                                }
                                // youtube music's own radio for the song, the queue that plays after a single pick
                                Request::Next(song_id) => {
                                    let endpoint = WatchEndpoint {
                                        video_id: Some(song_id.clone()),
                                        playlist_id: Some(format!("RDAMVM{song_id}")),
                                        params: Some("wAEB".into()),
                                        index: None,
                                    };
                                    Some(Reply::Next { result: innertube.next(endpoint, None).await, song_id })
                                }
                                // the radio's next page when there is one, otherwise a fresh radio from the queue's last song
                                Request::More { seed, continuation } => {
                                    let endpoint = WatchEndpoint {
                                        video_id: Some(seed.clone()),
                                        playlist_id: Some(format!("RDAMVM{seed}")),
                                        params: Some("wAEB".into()),
                                        index: None,
                                    };
                                    Some(Reply::More { result: innertube.next(endpoint, continuation).await, seed })
                                }
                                Request::Library => {
                                    library.reload().await;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::Stats(range) => {
                                    let stats = library.stats(range).await;
                                    let available = library.available_stat_periods(range.kind).await;
                                    let first_day = library.first_play_date().await;
                                    if lib_outgoing.send(LibraryReply::Stats { stats, available, first_day }).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::StatsGenres(artist_names) => {
                                    let client = reqwest::Client::new();
                                    let known = genre_cache.look_up(&client, &artist_names).await;
                                    if lib_outgoing.send(LibraryReply::StatsGenres(known)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::StatsYears(tracks) => {
                                    let client = reqwest::Client::new();
                                    let known = year_cache.look_up(&client, &tracks).await;
                                    if lib_outgoing.send(LibraryReply::StatsYears(known)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::YearRecap(year) => {
                                    let recap = library.year_recap(year).await;
                                    if lib_outgoing.send(LibraryReply::YearRecap(recap)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::ExportHistoryCsv | Request::ExportHistoryJson => {
                                    let is_csv = matches!(request, Request::ExportHistoryCsv);
                                    let (count, content) = if is_csv {
                                        library.export_history_csv().await
                                    } else {
                                        library.export_history_json().await
                                    };
                                    let ext = if is_csv { "csv" } else { "json" };
                                    let date = mochy_core::stats::today_local().to_string();
                                    let name = format!("mochy-history-{date}.{ext}");
                                    let base = std::env::var_os("USERPROFILE")
                                        .map(|p| PathBuf::from(p).join("Downloads"))
                                        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Downloads")))
                                        .filter(|p| p.is_dir())
                                        .unwrap_or_else(|| library.data_dir());
                                    let dest = base.join(&name);
                                    let msg = match std::fs::write(&dest, content.as_bytes()) {
                                        Ok(()) => format!("Exported {count} plays to {}", dest.display()),
                                        Err(e) => format!("Export failed: {e}"),
                                    };
                                    if lib_outgoing.send(LibraryReply::ExportDone(msg)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::SetPlaylistCover { playlist_id, cover } => {
                                    library.reload().await;
                                    library.set_playlist_cover(&playlist_id, cover).await?;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::SaveFromDevice(song) => {
                                    let device = song.source.as_deref().and_then(|s| s.strip_prefix("link:")).unwrap_or_default().to_string();
                                    let note = link.save_file(&device, &song).await.unwrap_or_else(|e| e);
                                    // the music folder may have just been made and added, and the shell's copy of the settings has to know
                                    let _ = outgoing.send(Reply::Settings(library.get_settings().await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    Some(Reply::Toast(note))
                                }
                                Request::Outputs => tokio::task::spawn_blocking(crate::audio::output_devices).await.ok().map(Reply::Outputs),
                                Request::PickPicture => {
                                    let picked = crate::system::pick_file("Choose a playlist cover", "Pictures", &["png", "jpg", "jpeg", "webp"]).await;
                                    picked.map(Reply::PickedPicture)
                                }
                                Request::PickFont => {
                                    let picked = crate::system::pick_file("Choose subtitle font", "Font files", &["ttf", "otf", "ttc"]).await;
                                    picked.map(Reply::PickedFont)
                                }
                                Request::PickPlaylistCover { playlist_id } => {
                                    pick_and_save_cover(&library, &playlist_id, &lib_outgoing, &wake).await;
                                    None
                                }
                                Request::Playlist(edit) => {
                                    let note = match edit {
                                        PlaylistEdit::AddAll { songs, playlist_id, name } => {
                                            let count = songs.len();
                                            library.add_all_to_playlist(songs.into_iter().map(downloads::original_song).collect(), &playlist_id).await?;
                                            Some(if count == 1 { format!("Added to {name}.") } else { format!("Added {count} songs to {name}.") })
                                        }
                                        PlaylistEdit::Restore { songs, playlist_id, name } => {
                                            let count = songs.len();
                                            let first = songs.first().map(|s| s.title.clone()).unwrap_or_default();
                                            library.add_all_to_playlist(songs.into_iter().map(downloads::original_song).collect(), &playlist_id).await?;
                                            Some(if count == 1 {
                                                format!("Restored \u{201c}{first}\u{201d} to the {name} playlist.")
                                            } else {
                                                format!("Restored {count} tracks to the {name} playlist.")
                                            })
                                        }
                                        PlaylistEdit::Remove { song_id, playlist_id } => {
                                            let pname = library
                                                .snapshot()
                                                .await
                                                .playlists
                                                .into_iter()
                                                .find(|p| p.id == playlist_id)
                                                .map(|p| p.name);
                                            library.remove_from_playlist(&song_id, &playlist_id).await?;
                                            Some(match pname {
                                                Some(name) => format!("Taken out of the {name} playlist."),
                                                None => "Taken out of the playlist.".to_string(),
                                            })
                                        }
                                        PlaylistEdit::Move { playlist_id, song_id, onto } => {
                                            library.move_in_playlist(&playlist_id, &song_id, &onto).await?;
                                            None
                                        }
                                        PlaylistEdit::Edit { id, name, description, cover } => {
                                            library.edit_playlist(&id, name, description).await?;
                                            match cover {
                                                Some(pick) => apply_cover(&library, &id, pick).await,
                                                None => None,
                                            }
                                        }
                                        PlaylistEdit::Create { id, name, description, cover, songs } => {
                                            library.create_playlist(id.clone(), name.clone(), description, None).await?;
                                            if !songs.is_empty() {
                                                library.add_all_to_playlist(songs.into_iter().map(downloads::original_song).collect(), &id).await?;
                                            }
                                            let trouble = match cover {
                                                Some(pick) => apply_cover(&library, &id, pick).await,
                                                None => None,
                                            };
                                            trouble.or_else(|| Some(format!("Made \u{201c}{name}\u{201d}.")))
                                        }
                                        PlaylistEdit::Delete(id) => {
                                            library.delete_playlist(&id).await?;
                                            Some("Playlist deleted.".to_string())
                                        }
                                        PlaylistEdit::TogglePin(id) => {
                                            library.toggle_pin(&id).await?;
                                            None
                                        }
                                        PlaylistEdit::ToggleInMine(id) => Some(if library.toggle_in_my_playlists(&id).await? {
                                            "Added to your playlists.".to_string()
                                        } else {
                                            "Removed from your playlists. It stays in From devices.".to_string()
                                        }),
                                    };
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    note.map(Reply::Toast)
                                }
                                Request::ToggleLike(song) => {
                                    let song = downloads::original_song(song);
                                    let is_liked = library.toggle_like(song.clone()).await?;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    likes.liked(&song, is_liked).await;
                                    None
                                }
                                Request::RecordPlay { song, at } => {
                                    library.record_play(downloads::original_song(song), at).await?;
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    None
                                }
                                Request::CheckpointListen(mut pending) => {
                                    pending.song = downloads::original_song(pending.song);
                                    library.checkpoint_listen(&pending);
                                    None
                                }
                                Request::SaveSession(session) => {
                                    library.save_session(session).await?;
                                    None
                                }
                                Request::RecordListen { song, started_ms, listened_ms } => {
                                    library.record_listen(downloads::original_song(song), started_ms, listened_ms).await?;
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    None
                                }
                                Request::GetSettings => Some(Reply::Settings(library.get_settings().await)),
                                Request::UpdateSettings(settings) => {
                                    let prev = library.get_settings().await;
                                    let saved = library.update_settings(settings).await?;
                                    // a phone this computer steers takes the change too, without holding up the save
                                    let hub = link.clone();
                                    tokio::spawn(async move { hub.follow_settings().await });
                                    if saved.shared_folders != prev.shared_folders || saved.local_files != prev.local_files {
                                        local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                        let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                        let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    }
                                    mcp_host.lock().await.sync(crate::mcp::mcp_enabled(&saved)).await;
                                    Some(Reply::Settings(saved))
                                }
                                Request::StorageStats => Some(Reply::Storage(compute_storage(&library, &local).await)),
                                Request::ClearCache => {
                                    let cleared = clear_covers_cache(&library);
                                    let stats = compute_storage(&library, &local).await;
                                    let _ = outgoing.send(Reply::Storage(stats));
                                    Some(Reply::Toast(if cleared > 0 {
                                        format!("Cleared cached files ({} freed).", format_bytes(cleared))
                                    } else {
                                        "Cache is already clean.".into()
                                    }))
                                }
                                Request::ResetApp => {
                                    let base_dir = profiles::base_dir();
                                    let marker = base_dir.join(".mochy-reset");
                                    match std::fs::create_dir_all(&base_dir).and_then(|_| std::fs::write(&marker, b"reset")) {
                                        Ok(()) => Some(Reply::ResetReady),
                                        Err(e) => Some(Reply::Toast(format!("Couldn't prepare app reset ({e})."))),
                                    }
                                }
                                Request::ExportUserData => {
                                    export_user_data(&library, &outgoing, &wake).await;
                                    None
                                }
                                Request::ImportUserData => {
                                    import_user_data(&library, &outgoing, &lib_outgoing, &wake).await;
                                    None
                                }
                                Request::LocalTracks => {
                                    let s = library.get_settings().await;
                                    let include_dl = s.prefs.pointer("/downloads/includeInLocal").and_then(Value::as_bool).unwrap_or(false);
                                    let mut tracks = local.all().await;
                                    if include_dl {
                                        merge_downloads_into_local(&mut tracks, &downloads);
                                    }
                                    Some(Reply::LocalTracks { tracks, scanning: false })
                                }
                                Request::PickMusicFolder => {
                                    if let Some(folder) = crate::system::pick_folder("Add a music folder").await {
                                        let path = folder.to_string_lossy().into_owned();
                                        let mut s = library.get_settings().await;
                                        if !s.shared_folders.contains(&path) {
                                            s.shared_folders.push(path);
                                            let saved = library.update_settings(s).await?;
                                            let _ = outgoing.send(Reply::Settings(saved.clone()));
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                            wake();
                                            let count = local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                            let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                            let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                            let _ = outgoing.send(Reply::Toast(format!("Indexed {count} local tracks.")));
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::PickLocalFiles => {
                                    let picked = crate::system::pick_files("Import audio files (plays straight from disk)", "Audio files", mochy_core::local::AUDIO).await;
                                    if !picked.is_empty() {
                                        let mut s = library.get_settings().await;
                                        let mut added = 0usize;
                                        for p in picked {
                                            let path = p.to_string_lossy().into_owned();
                                            if !s.local_files.contains(&path) {
                                                s.local_files.push(path);
                                                added += 1;
                                            }
                                        }
                                        if added > 0 {
                                            let saved = library.update_settings(s).await?;
                                            let _ = outgoing.send(Reply::Settings(saved.clone()));
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                            wake();
                                            local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                            let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                            let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                            let msg = if added == 1 { "Imported 1 song in-place.".into() } else { format!("Imported {added} songs in-place.") };
                                            let _ = outgoing.send(Reply::Toast(msg));
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::ScanOsLocal => {
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                    let _ = outgoing.send(Reply::Toast("Scanning your device for music...".into()));
                                    wake();
                                    let mut s = library.get_settings().await;
                                    let (found_folders, count) = local.scan_os(s.shared_folders.clone(), s.local_files.clone()).await;
                                    let mut new_folders = 0usize;
                                    for f in found_folders {
                                        if !s.shared_folders.contains(&f) {
                                            s.shared_folders.push(f);
                                            new_folders += 1;
                                        }
                                    }
                                    if new_folders > 0 {
                                        let saved = match library.update_settings(s).await {
                                            Ok(saved) => saved,
                                            Err(error) => {
                                                let previous = library.get_settings().await;
                                                local.rescan(previous.shared_folders, previous.local_files).await;
                                                let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                                return Err(error);
                                            }
                                        };
                                        let _ = outgoing.send(Reply::Settings(saved));
                                    }
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    Some(Reply::Toast(format!("Found {count} local songs.")))
                                }
                                Request::RemoveLocalFolder(folder) => {
                                    let mut s = library.get_settings().await;
                                    s.shared_folders.retain(|f| f != &folder);
                                    let saved = library.update_settings(s).await?;
                                    let _ = outgoing.send(Reply::Settings(saved.clone()));
                                    local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::RemoveLocalFile(file) => {
                                    let mut s = library.get_settings().await;
                                    s.local_files.retain(|f| f != &file);
                                    let saved = library.update_settings(s).await?;
                                    let _ = outgoing.send(Reply::Settings(saved.clone()));
                                    local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::RescanLocal => {
                                    let s = library.get_settings().await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                    wake();
                                    let count = local.rescan(s.shared_folders, s.local_files).await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    Some(Reply::Toast(format!("Indexed {count} local tracks.")))
                                }
                                Request::LinkState => {
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkOpenPairing => {
                                    let res = link.open_pairing().await;
                                    let _ = link_outgoing.send(LinkReply::PairingResult(res));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkClosePairing => {
                                    link.close_pairing().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkPair { peer_id, address, code } => {
                                    let res = link.pair(peer_id, address, code).await;
                                    let _ = link_outgoing.send(LinkReply::PairResult(res));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkUpdateDevice { id, patch } => {
                                    link.update_device(&id, patch).await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkUnlink(id) => {
                                    link.unlink(&id).await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkSync(id) => {
                                    let result = link.sync(&id).await;
                                    let _ = link_outgoing.send(LinkReply::SyncResult { id, result });
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    wake();
                                    None
                                }
                                Request::LinkSyncProfile(id) => {
                                    let _ = link.sync_profile_from_device(&id).await;
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkRemoteStart(id) => {
                                    if let Err(e) = link.remote_start(&id).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkRemoteStop => {
                                    link.remote_stop().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkRemoteWatch(open) => {
                                    link.remote_watch(open);
                                    if open {
                                        link.poll_remote().await;
                                        if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::LinkRemoteCommand { action, position, value } => {
                                    let mut body = json!({ "action": action });
                                    if let Some(pos) = position {
                                        body["position"] = json!((pos * 1000.0).round() as i64);
                                    }
                                    if let Some(value) = value {
                                        body["value"] = value;
                                    }
                                    if let Err(e) = link.remote_call("/control", Some(body)).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    link.poll_remote().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkRemoteQueue { action, index } => {
                                    let path = if action == "remove" { "/remove" } else { "/jump" };
                                    if let Err(e) = link.remote_call(path, Some(json!({ "index": index }))).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    link.poll_remote().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkHandOver { id, songs, index, position, paused } => {
                                    let has_song = !songs.is_empty();
                                    let result = match link.hand_over(&id, songs, index, position, paused).await {
                                        Ok(name) if has_song => LinkReply::Toast(format!("Playing on {name}.")),
                                        Ok(name) => LinkReply::Toast(format!("Controlling {name}")),
                                        Err(error) => LinkReply::RemoteError(error),
                                    };
                                    let _ = link_outgoing.send(result);
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkTakeOver(id) => {
                                    let result = match link.take_over(&id).await {
                                        Ok(_) => LinkReply::Toast("Back to playing on this computer.".into()),
                                        Err(error) => LinkReply::RemoteError(error),
                                    };
                                    let _ = link_outgoing.send(result);
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkRemotePlay { songs, index, position, mode, title } => {
                                    if let Err(e) = link.remote_play(songs, index, position, &mode, title).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    link.poll_remote().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkUpdatePlayer(mirror) => {
                                    link.update_player(mirror).await;
                                    None
                                }
                                Request::NowPlaying(accounts, listen) => {
                                    scrobble::now_playing(&innertube.http, &accounts, &listen).await;
                                    None
                                }
                                Request::Scrobble(accounts, listen) => match scrobble::scrobble(&innertube.http, &accounts, &listen).await {
                                    Ok(()) => None,
                                    Err(site) => Some(Reply::Integration(IntegrationNews::ScrobbleFailed(site))),
                                },
                                Request::LastfmConnect { key, secret } => Some(Reply::Integration(lastfm_sign_in(&innertube.http, &key, &secret).await)),
                                Request::Search { query, filter, hide_explicit } => {
                                    let result = match filter.as_deref() {
                                        None => innertube.search_summary(&query).await.map(|s| {
                                            let top = s.top.filter(|item| !hide_explicit || !is_explicit_item(item));
                                            let sections = s
                                                .sections
                                                .into_iter()
                                                .filter_map(|mut sec| {
                                                    sec.items = strip_explicit(sec.items, hide_explicit);
                                                    (!sec.items.is_empty()).then_some(sec)
                                                })
                                                .collect();
                                            SearchOutcome {
                                                top,
                                                sections,
                                                items: Vec::new(),
                                                corrected_query: s.corrected_query,
                                                did_you_mean: s.did_you_mean,
                                                continuation: None,
                                            }
                                        }).map_err(|_| "Couldn't search right now. Check your connection and try again.".to_string()),
                                        Some("monochrome") => {
                                            if !monochrome.enabled() {
                                                Err("Monochrome is turned off. Enable it in Settings → Modules.".to_string())
                                            } else {
                                                let rows = match monochrome.search_catalog(&innertube.http, &query).await {
                                                    Ok(r) => Ok(r),
                                                    Err(monochrome::ResolveError::NoSession) => {
                                                        if ensure_monochrome_session(&innertube.http, &monochrome, false).await.is_ok() {
                                                            monochrome.search_catalog(&innertube.http, &query).await
                                                        } else {
                                                            Err(monochrome::ResolveError::NoSession)
                                                        }
                                                    }
                                                    Err(e) => Err(e),
                                                };
                                                rows.map(|tracks| {
                                                    let items = tracks
                                                        .into_iter()
                                                        .map(|t| {
                                                            let artists = if t.artist.is_empty() {
                                                                Vec::new()
                                                            } else {
                                                                t.artist
                                                                    .split(',')
                                                                    .map(|name| mochy_core::youtube::models::ArtistRef {
                                                                        name: name.trim().to_string(),
                                                                        id: None,
                                                                    })
                                                                    .filter(|a| !a.name.is_empty())
                                                                    .collect()
                                                            };
                                                            YTItem::Song(SongItem {
                                                                id: format!("mono:{}", t.id),
                                                                title: t.title,
                                                                artists,
                                                                album: t.album.map(|name| mochy_core::youtube::models::AlbumRef { name, id: String::new() }),
                                                                duration: t.duration_ms.map(|ms| ms / 1000),
                                                                thumbnail: t.artwork.unwrap_or_default(),
                                                                explicit: false,
                                                                music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
                                                                source: Some("monochrome".into()),
                                                            })
                                                        })
                                                        .collect();
                                                    SearchOutcome {
                                                        items,
                                                        ..SearchOutcome::default()
                                                    }
                                                })
                                                .map_err(|e| format!("Monochrome search failed: {e}"))
                                            }
                                        }
                                        Some(f) => innertube.search(&query, f).await.map(|r| SearchOutcome {
                                            items: strip_explicit(r.items, hide_explicit),
                                            continuation: r.continuation,
                                            ..SearchOutcome::default()
                                        }).map_err(|_| "Couldn't search right now. Check your connection and try again.".to_string()),
                                    };
                                    Some(Reply::Search { query, filter, result })
                                }
                                Request::SearchMore { query, filter, token, hide_explicit } => {
                                    let result = innertube
                                        .search_continuation(&token)
                                        .await
                                        .map(|r| (strip_explicit(r.items, hide_explicit), r.continuation))
                                        .map_err(|_| "Couldn't load more results right now.".to_string());
                                    Some(Reply::SearchMore { query, filter, result })
                                }
                                Request::SearchSuggestions { query, hide_explicit } => match innertube.search_suggestions(&query).await {
                                    Ok(mut suggestions) => {
                                        suggestions.items = strip_explicit(suggestions.items, hide_explicit);
                                        Some(Reply::SearchSuggestions { query, suggestions })
                                    }
                                    Err(_) => None,
                                },
                                Request::Moods => Some(Reply::Moods(innertube.moods_and_genres().await.map_err(|_| "Couldn't load the categories.".to_string()))),
                                Request::Category { browse_id, params } => {
                                    let result = innertube.browse_section(&browse_id, params.as_deref()).await.map_err(|_| "Couldn't open this category. Try again.".to_string());
                                    Some(Reply::Category { browse_id, result })
                                }
                                Request::MoodCovers { browse_id, params } => {
                                    let _permit = mood_gate.acquire_owned().await.ok();
                                    let covers = match innertube.browse_section(&browse_id, params.as_deref()).await {
                                        Ok(items) => pick_mood_covers(&items),
                                        Err(_) => Vec::new(),
                                    };
                                    Some(Reply::MoodCovers { browse_id, params, covers })
                                }
                                Request::Artist(id) => {
                                    let resolved_id = if let Some(query) = id.strip_prefix("lookup:") {
                                        let needle = query.trim().to_lowercase();
                                        let found = innertube.search(query, "artists").await.ok().and_then(|res| {
                                            let mut fallback = None;
                                            for item in res.items {
                                                if let YTItem::Artist(a) = item {
                                                    if a.id.trim().is_empty() {
                                                        continue;
                                                    }
                                                    if a.title.trim().to_lowercase() == needle {
                                                        return Some(a.id);
                                                    }
                                                    if fallback.is_none() {
                                                        fallback = Some(a.id);
                                                    }
                                                }
                                            }
                                            fallback
                                        });
                                        match found {
                                            Some(aid) => aid,
                                            None => {
                                                return Ok(Some(Reply::Artist {
                                                    id,
                                                    result: Err("This artist doesn't have a page on YouTube Music.".to_string()),
                                                }));
                                            }
                                        }
                                    } else {
                                        id.clone()
                                    };
                                    let result = match innertube.artist(&resolved_id).await {
                                        Ok(page) => {
                                            // publish apple music editorial immediately for logo, still and bio before any fallback video lookup
                                            let http = innertube.http.clone();
                                            let artist_name = page.artist.title.clone();
                                            let top_songs = crate::pages::artist::artist_songs(&page);
                                            let out = outgoing.clone();
                                            let wk = wake.clone();
                                            let aid = id.clone();
                                            tokio::spawn(async move {
                                                let mut apple = crate::canvas::lookup_artist_editorial(&http, &artist_name).await;
                                                if apple.is_some() && out.send(Reply::ArtistEditorial { id: aid.clone(), apple: apple.clone() }).is_ok() {
                                                    wk();
                                                }
                                                let has_video = apple.as_ref().and_then(|a| a.preferred_video()).is_some();
                                                if !has_video {
                                                    if let Some(fb) = crate::canvas::lookup_artist_fallback_video(&http, &artist_name, &top_songs).await {
                                                        apple.get_or_insert_with(Default::default).video = Some(fb);
                                                        if out.send(Reply::ArtistEditorial { id: aid, apple }).is_ok() {
                                                            wk();
                                                        }
                                                    }
                                                }
                                            });
                                            Ok(ArtistData { page, apple: None })
                                        }
                                        Err(_) => Err("Couldn't open this artist. Check your connection and try again.".to_string()),
                                    };
                                    Some(Reply::Artist { id, result })
                                }
                                Request::ArtistEditorial { id, name } => {
                                    let apple = crate::canvas::lookup_artist_editorial(&innertube.http, &name).await;
                                    apple.map(|a| Reply::ArtistEditorial { id, apple: Some(a) })
                                }
                                Request::ArtistAvatars(artists) => {
                                    let found = mochy_core::song_about::resolve_artist_avatars(&innertube, &artists).await;
                                    (!found.is_empty()).then_some(Reply::ArtistAvatars(found))
                                }
                                Request::ArtistClip { id, url, high_quality } => {
                                    let tier = if high_quality { "hq" } else { "lq" };
                                    let side = if high_quality { 1080 } else { 540 };
                                    let clip = crate::canvas::save_clip(&innertube.http, format!("{tier}_artist_{id}"), url, side, 28).await;
                                    Some(Reply::ArtistClip { id, clip })
                                }
                                Request::SongAbout(song) => {
                                    let song_id = song.id.clone();
                                    let out = outgoing.clone();
                                    let wk = wake.clone();
                                    if let Some(saved) = downloads.about(&song) {
                                        let _ = out.send(Reply::SongAbout { song_id: song_id.clone(), about: saved.clone() });
                                        wk();
                                        if saved.all_done() {
                                            return Ok(None);
                                        }
                                    }
                                    let dl_store = downloads.clone();
                                    let song_for_save = song.clone();
                                    mochy_core::song_about::load(&innertube, &song, move |about| {
                                        if about.all_done() || about.facts_done() {
                                            if dl_store.save_about(&song_for_save, &about).is_ok() {
                                                let audio_path = dl_store.audio_path(&song_for_save.id);
                                                if audio_path.is_file() {
                                                    let cover_bytes = std::fs::read(dl_store.track_dir(&song_for_save.id).join("cover.jpg")).ok();
                                                    let lyrics_text = dl_store.lyrics(&song_for_save).map(|l| l.to_lrc());
                                                    if let Err(error) = mochy_core::song_about::embed_audio_tags(
                                                        &audio_path,
                                                        &song_for_save,
                                                        Some(&about),
                                                        lyrics_text.as_deref(),
                                                        cover_bytes.as_deref(),
                                                    ) {
                                                        crate::diag::log(&format!("Skipping re-embedded tags for {}: {error}", song_for_save.id));
                                                    } else if let Ok(stat) = std::fs::metadata(&audio_path) {
                                                        // update in-memory and track.json byte size so integrity check stays green after tag write
                                                        dl_store.update_bytes(&song_for_save.id, stat.len());
                                                    }
                                                }
                                            }
                                        }
                                        if out.send(Reply::SongAbout { song_id: song_id.clone(), about }).is_ok() {
                                            wk();
                                        }
                                    })
                                    .await;
                                    None
                                }
                                Request::VideoStream { song, high_quality } => {
                                    let song_id = song.id.clone();
                                    if let Some(local) = downloads.saved_video_stream(&song_id) {
                                        return Ok(Some(Reply::VideoStream { song_id, stream: Some(local) }));
                                    }
                                    let flow_max_h = mods.read().await.iter()
                                        .find(|m| m.id == modules::built_in::FLOW_VIDEO && m.enabled)
                                        .and_then(|m| m.settings.iter().find(|s| s.key == "max_height").map(|s| m.value(s)))
                                        .and_then(|v| v.parse::<u32>().ok());
                                    let stream = match innertube.find_music_video_id(&song).await {
                                        Some(vid) => {
                                            if let Some(max_h) = flow_max_h {
                                                mochy_core::youtube::flow_ladder::resolve_video_stream(&innertube, &vid, max_h).await.ok()
                                            } else {
                                                innertube.video_stream(&vid, high_quality).await.ok()
                                            }
                                        }
                                        None => None,
                                    };
                                    Some(Reply::VideoStream { song_id, stream })
                                }
                                Request::VideoStreamCapped { song, max_height } => {
                                    let song_id = song.id.clone();
                                    if let Some(local) = downloads.saved_video_stream(&song_id) {
                                        return Ok(Some(Reply::VideoStream { song_id, stream: Some(local) }));
                                    }
                                    let vid = innertube.find_music_video_id(&song).await;
                                    let stream = match vid {
                                        Some(v) => mochy_core::youtube::flow_ladder::resolve_video_stream(&innertube, &v, max_height).await.ok(),
                                        None => None,
                                    };
                                    Some(Reply::VideoStream { song_id, stream })
                                }
                                Request::VideoStreamForId { song_id, video_id, max_height } => {
                                    if let Some(local) = downloads.saved_video_stream(&song_id) {
                                        return Ok(Some(Reply::VideoStream { song_id, stream: Some(local) }));
                                    }
                                    let stream = mochy_core::youtube::flow_ladder::resolve_video_stream(&innertube, &video_id, max_height).await.ok();
                                    Some(Reply::VideoStream { song_id, stream })
                                }
                                Request::SearchVideos { song_id, query } => {
                                    let videos = innertube.search(&query, "videos").await
                                        .map(|res| res.items.into_iter().filter_map(|it| it.song().cloned()).take(12).collect())
                                        .unwrap_or_default();
                                    Some(Reply::VideoChoices { song_id, videos })
                                }
                                Request::Modules => Some(Reply::Modules(mods.read().await.clone())),
                                Request::ModuleCatalog => Some(Reply::ModuleCatalog(modules::catalog(&innertube.http).await)),
                                Request::ModuleAdd(link) => match modules::fetch(&innertube.http, &library.data_dir(), &link).await {
                                    Ok(fresh) => {
                                        let mut list = mods.write().await;
                                        let _ = outgoing.send(Reply::Cheer(module_store::add(&library.data_dir(), &mut list, fresh)?));
                                        Some(Reply::Modules(list.clone()))
                                    }
                                    Err(message) => Some(Reply::Toast(message)),
                                },
                                Request::ModulePickFile => {
                                    let Some(path) = crate::system::pick_file("Add a module", "Modules", &["mochypck", "zip", "mochy", "json"]).await else {
                                        return Ok(Some(Reply::Modules(mods.read().await.clone())));
                                    };
                                    let data_dir = library.data_dir();
                                    let fresh = tokio::task::spawn_blocking(move || modules::install_file(&data_dir, &path)).await.unwrap_or_else(|_| Err("Couldn't read that module.".into()))?;
                                    let mut list = mods.write().await;
                                    let _ = outgoing.send(Reply::Cheer(module_store::add(&library.data_dir(), &mut list, fresh)?));
                                    Some(Reply::Modules(list.clone()))
                                }
                                Request::ModuleSave(module) => {
                                    if module.id == modules::built_in::MONOCHROME {
                                        let _ = monochrome.set_enabled(module.enabled);
                                        let _ = outgoing.send(Reply::MonochromeStatus(monochrome.status()));
                                    }
                                    let mut list = mods.write().await;
                                    let done = module_store::change(&library.data_dir(), &mut list, module);
                                    // the page already shows the change, so it hears how things really are even when that failed
                                    let _ = outgoing.send(Reply::Modules(list.clone()));
                                    done.map(|_| None)?
                                }
                                Request::ModuleRemove(id) => {
                                    let mut list = mods.write().await;
                                    module_store::remove(&library.data_dir(), &mut list, &id)?;
                                    Some(Reply::Modules(list.clone()))
                                }
                                Request::MonochromeStatus => Some(Reply::MonochromeStatus(monochrome.status())),
                                Request::MonochromeSetEnabled(enabled) => {
                                    monochrome.set_enabled(enabled)?;
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeAddServer(link) => {
                                    match monochrome.add_server(&innertube.http, &link).await {
                                        Ok(server) => {
                                            let _ = outgoing.send(Reply::Toast(format!("Added Monochrome server {}.", server.name)));
                                        }
                                        Err(problem) => {
                                            let _ = outgoing.send(Reply::Toast(problem.message().to_string()));
                                        }
                                    }
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeRemoveServer(url) => {
                                    monochrome.remove_server(&url)?;
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeSetStreamQuality(quality) => {
                                    monochrome.set_stream_quality(quality)?;
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeSetDownloadQuality(quality) => {
                                    monochrome.set_download_quality(quality)?;
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeSetStreamAttempts(attempts) => {
                                    monochrome.set_stream_attempts(attempts)?;
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeSetDownloadAttempts(attempts) => {
                                    monochrome.set_download_attempts(attempts)?;
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::MonochromeTest => {
                                    let snapshot = monochrome.test_reachability(&innertube.http).await;
                                    Some(Reply::MonochromeStatus(snapshot))
                                }
                                Request::MonochromeCheck => {
                                    match ensure_monochrome_session(&innertube.http, &monochrome, true).await {
                                        Ok(()) => {
                                            let _ = outgoing.send(Reply::Toast("Monochrome quick check passed.".into()));
                                        }
                                        Err(msg) => {
                                            let _ = outgoing.send(Reply::Toast(msg));
                                        }
                                    }
                                    Some(Reply::MonochromeStatus(monochrome.status()))
                                }
                                Request::ModuleSort(ids) => {
                                    let mut list = mods.write().await;
                                    let done = module_store::sort(&library.data_dir(), &mut list, &ids);
                                    let _ = outgoing.send(Reply::Modules(list.clone()));
                                    done.map(|_| None)?
                                }
                                Request::ModuleCopy(id) => {
                                    let mut list = mods.write().await;
                                    let copy = module_store::copy_look(&library.data_dir(), &mut list, &id)?;
                                    let _ = outgoing.send(Reply::Modules(list.clone()));
                                    Some(Reply::ModuleCopied(copy))
                                }
                                Request::ModuleShare(module) => module_store::share(&module).await.map(|told| told.map_or_else(Reply::Toast, Reply::Cheer)),
                                Request::ModuleCheck(module) => {
                                    let result = modules::sources::check(&innertube.http, &module).await;
                                    Some(Reply::ModuleChecked { id: module.id, result })
                                }
                                Request::Profile(edit) => {
                                    let news = tokio::task::spawn_blocking(move || match edit {
                                        ProfileEdit::Create(name) => profiles::create(&name).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Rename { id, name } => profiles::rename(&id, &name).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Delete(id) => profiles::delete(&id).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Passcode { id, code } => profiles::set_passcode(&id, code.as_deref()).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Check { id, code } => ProfileNews::Checked { result: profiles::check(&id, &code), id },
                                    })
                                    .await
                                    .unwrap_or_else(|_| ProfileNews::Failed("Something went wrong with the profiles. Try again.".into()));
                                    Some(Reply::Profiles(news))
                                }
                                Request::CheckUpdate { previews, manual } => {
                                    let news = match updater::check(&innertube.http, env!("CARGO_PKG_VERSION"), previews).await {
                                        Ok(Some(release)) => UpdateNews::Available(release),
                                        Ok(None) => UpdateNews::UpToDate { manual },
                                        Err(message) => UpdateNews::CheckFailed { message, manual },
                                    };
                                    Some(Reply::Update(news))
                                }
                                Request::DownloadUpdate(release) => {
                                    // progress goes out every couple of percent so the settings card moves without flooding the ui
                                    let last = std::sync::atomic::AtomicU32::new(0);
                                    let (tx, wk) = (outgoing.clone(), wake.clone());
                                    let result = updater::download(&innertube.http, &release, |p| {
                                        let step = (p * 50.0) as u32;
                                        if last.swap(step, std::sync::atomic::Ordering::Relaxed) != step && tx.send(Reply::Update(UpdateNews::Progress(p))).is_ok() {
                                            wk();
                                        }
                                    })
                                    .await;
                                    Some(Reply::Update(match result {
                                        Ok(prepared) => UpdateNews::Ready(prepared),
                                        Err(message) => UpdateNews::Failed(message),
                                    }))
                                }
                                Request::ListenbrainzCheck(token) => {
                                    Some(Reply::Integration(IntegrationNews::ListenbrainzChecked(scrobble::listenbrainz_user(&innertube.http, &token).await)))
                                }
                                Request::McpRestart => {
                                    let current = library.get_settings().await;
                                    mcp_host.lock().await.stop();
                                    mcp_host.lock().await.sync(crate::mcp::mcp_enabled(&current)).await;
                                    None
                                }
                            }) }.await;
                            let reply = match result {
                                Ok(reply) => reply,
                                Err(message) => {
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    let _ = outgoing.send(Reply::Settings(library.get_settings().await));
                                    Some(Reply::Toast(message))
                                }
                            };
                            if let Some(reply) = reply {
                                if outgoing.send(reply).is_ok() {
                                    wake();
                                }
                            }
                        });
                    }
                });
            })
            .map_err(|e| format!("Couldn't start the background worker ({e})."))?;
        let discord = Discord::start(option_env!("DISCORD_CLIENT_ID").unwrap_or_default().to_string());
        Ok(Self { downloads, imports, requests, discord, replies, library_replies, link_replies, mcp_commands })
    }

    pub fn home(&self) {
        let _ = self.requests.send(Request::Home);
    }

    pub fn recommend(&self, hide_explicit: bool) {
        let _ = self.requests.send(Request::Recommend { hide_explicit });
    }

    // blur softens it after scaling, fit preserves full aspect without cropping for transparent wordmarks
    pub fn image(&self, key: String, url: String, width: u32, height: u32, blur: f32, fit: bool) {
        let _ = self.requests.send(Request::Image { key, url, width, height, blur, fit });
    }

    pub fn lyrics(&self, song: SongItem, pick: LyricsPick) {
        let _ = self.requests.send(Request::Lyrics(song, pick));
    }

    pub(crate) fn import_lyrics(&self, song: SongItem) {
        let _ = self.requests.send(Request::ImportLyrics(song));
    }

    pub fn translate_lyrics(&self, song: SongItem, language: &'static str) {
        let _ = self.requests.send(Request::TranslateLyrics(song, language));
    }

    // asks every enabled source, for the source picker's list
    pub fn lyrics_scan(&self, song: SongItem) {
        let _ = self.requests.send(Request::LyricsScan(song));
    }

    pub fn set_lyrics_offset(&self, song_id: String, offset_ms: i32) {
        let _ = self.requests.send(Request::SetLyricsOffset { song_id, offset_ms });
    }

    pub fn canvas(&self, song: SongItem, high_quality: bool) {
        let _ = self.requests.send(Request::Canvas { song, high_quality });
    }

    pub fn collection_canvas(&self, key: String, title: String, artist: String, is_album: bool, first_song: Option<SongItem>, high_quality: bool) {
        let _ = self.requests.send(Request::CollectionCanvas { key, title, artist, is_album, first_song, high_quality });
    }

    // fresh skips the link youtube gave last time, for a retry after it stopped working
    pub fn stream(&self, song: &SongItem, high_quality: bool, fresh: bool) {
        self.stream_for_handoff(song, high_quality, fresh, None);
    }

    pub fn stream_for_handoff(&self, song: &SongItem, high_quality: bool, fresh: bool, handoff: Option<String>) {
        let _ = self.requests.send(Request::Stream { song: song.clone(), high_quality, fresh, handoff });
    }

    pub(crate) fn play_from(&self, song: SongItem, module: Module, high_quality: bool) {
        let _ = self.requests.send(Request::PlayFrom { song, module, high_quality });
    }

    pub(crate) fn download_song(&self, song: SongItem, high_quality: bool) {
        let _ = self.requests.send(Request::DownloadSong { song, high_quality });
    }

    pub(crate) fn download_video_only(&self, song: SongItem) {
        let _ = self.requests.send(Request::DownloadVideoOnly { song });
    }

    pub(crate) fn pick_local_video(&self, song_id: String) {
        let _ = self.requests.send(Request::PickLocalVideo { song_id });
    }

    pub(crate) fn pick_font(&self) {
        let _ = self.requests.send(Request::PickFont);
    }

    pub(crate) fn download_playlist(&self, playlist: DownloadPlaylist, continuation: Option<String>, high_quality: bool) {
        let _ = self.requests.send(Request::DownloadPlaylist { playlist, continuation, high_quality });
    }

    pub(crate) fn retry_download_lyrics(&self, song_id: Option<String>) {
        let _ = self.requests.send(Request::RetryDownloadLyrics(song_id));
    }

    pub(crate) fn save_download_covers(&self) {
        let _ = self.requests.send(Request::SaveDownloadCovers);
    }

    pub(crate) fn ungroup_download(&self, id: String) {
        let _ = self.requests.send(Request::UngroupDownload(id));
    }

    pub(crate) fn delete_download_playlist(&self, id: String) {
        let _ = self.requests.send(Request::DeleteDownloadPlaylist(id));
    }

    pub(crate) fn remove_download(&self, id: String, cancel: bool) {
        let _ = self.requests.send(Request::RemoveDownload { id, cancel });
    }

    pub(crate) fn open_downloads_folder(&self, song_id: Option<String>) {
        let _ = self.requests.send(Request::OpenDownloadsFolder(song_id));
    }

    pub(crate) fn pick_downloads_folder(&self) {
        let _ = self.requests.send(Request::PickDownloadsFolder);
    }

    pub(crate) fn set_downloads_folder(&self, folder: Option<String>) {
        let _ = self.requests.send(Request::SetDownloadsFolder(folder));
    }

    pub(crate) fn save_device_playlist_local(&self, title: String, cover: Option<String>, songs: Vec<SongItem>, update_id: Option<String>) {
        let _ = self.requests.send(Request::SaveDevicePlaylistLocal { title, cover, songs, update_id });
    }

    pub fn recover(&self) {
        let _ = self.requests.send(Request::Recover);
    }

    pub fn modules(&self) {
        let _ = self.requests.send(Request::Modules);
    }

    pub(crate) fn module_catalog(&self) {
        let _ = self.requests.send(Request::ModuleCatalog);
    }

    pub fn module_add(&self, link: String) {
        let _ = self.requests.send(Request::ModuleAdd(link));
    }

    pub fn module_pick_file(&self) {
        let _ = self.requests.send(Request::ModulePickFile);
    }

    pub fn module_save(&self, module: Module) {
        let _ = self.requests.send(Request::ModuleSave(module));
    }

    // the order sources are asked for a song in, and looks sit on their shelf
    pub fn module_sort(&self, ids: Vec<String>) {
        let _ = self.requests.send(Request::ModuleSort(ids));
    }

    // asks a source once whether it answers
    pub fn module_check(&self, module: Module) {
        let _ = self.requests.send(Request::ModuleCheck(module));
    }

    // makes a copy of one of the app's looks to change
    pub fn module_copy(&self, id: String) {
        let _ = self.requests.send(Request::ModuleCopy(id));
    }

    // packs a module into one file, wherever the listener wants it
    pub fn module_share(&self, module: Module) {
        let _ = self.requests.send(Request::ModuleShare(module));
    }

    pub fn module_remove(&self, id: String) {
        let _ = self.requests.send(Request::ModuleRemove(id));
    }

    pub(crate) fn monochrome_status(&self) {
        let _ = self.requests.send(Request::MonochromeStatus);
    }

    pub(crate) fn monochrome_set_enabled(&self, enabled: bool) {
        let _ = self.requests.send(Request::MonochromeSetEnabled(enabled));
    }

    pub(crate) fn monochrome_add_server(&self, link: String) {
        let _ = self.requests.send(Request::MonochromeAddServer(link));
    }

    pub(crate) fn monochrome_remove_server(&self, url: String) {
        let _ = self.requests.send(Request::MonochromeRemoveServer(url));
    }

    pub(crate) fn monochrome_set_stream_quality(&self, quality: monochrome::Quality) {
        let _ = self.requests.send(Request::MonochromeSetStreamQuality(quality));
    }

    pub(crate) fn monochrome_set_download_quality(&self, quality: monochrome::Quality) {
        let _ = self.requests.send(Request::MonochromeSetDownloadQuality(quality));
    }

    pub(crate) fn monochrome_set_stream_attempts(&self, attempts: usize) {
        let _ = self.requests.send(Request::MonochromeSetStreamAttempts(attempts));
    }

    pub(crate) fn monochrome_set_download_attempts(&self, attempts: usize) {
        let _ = self.requests.send(Request::MonochromeSetDownloadAttempts(attempts));
    }

    pub(crate) fn monochrome_test(&self) {
        let _ = self.requests.send(Request::MonochromeTest);
    }

    pub(crate) fn monochrome_check(&self) {
        let _ = self.requests.send(Request::MonochromeCheck);
    }

    pub fn more(&self, seed: &str, continuation: Option<String>) {
        let _ = self.requests.send(Request::More { seed: seed.to_string(), continuation });
    }

    pub fn collection(&self, id: CollectionId) {
        let _ = self.requests.send(Request::Collection(id));
    }

    pub fn next(&self, song_id: &str) {
        let _ = self.requests.send(Request::Next(song_id.to_string()));
    }

    pub fn library(&self) {
        let _ = self.requests.send(Request::Library);
    }

    pub fn stats(&self, range: StatsRange) {
        let _ = self.requests.send(Request::Stats(range));
    }

    pub fn stats_genres(&self, artist_names: Vec<String>) {
        let _ = self.requests.send(Request::StatsGenres(artist_names));
    }

    pub fn stats_years(&self, tracks: Vec<(String, String, String)>) {
        let _ = self.requests.send(Request::StatsYears(tracks));
    }

    pub fn year_recap(&self, year: i32) {
        let _ = self.requests.send(Request::YearRecap(year));
    }

    pub fn export_history_csv(&self) {
        let _ = self.requests.send(Request::ExportHistoryCsv);
    }

    pub fn export_history_json(&self) {
        let _ = self.requests.send(Request::ExportHistoryJson);
    }

    pub fn set_playlist_cover(&self, playlist_id: String, cover: Option<String>) {
        let _ = self.requests.send(Request::SetPlaylistCover { playlist_id, cover });
    }

    pub fn save_from_device(&self, song: SongItem) {
        let _ = self.requests.send(Request::SaveFromDevice(song));
    }

    // a picture for a playlist that doesn't exist yet, cropped once the playlist is made
    pub fn pick_picture(&self) {
        let _ = self.requests.send(Request::PickPicture);
    }

    // asks for the list of speakers, which comes back as an outputs reply
    pub fn outputs(&self) {
        let _ = self.requests.send(Request::Outputs);
    }

    pub fn pick_playlist_cover(&self, playlist_id: String) {
        let _ = self.requests.send(Request::PickPlaylistCover { playlist_id });
    }

    pub fn playlist(&self, edit: PlaylistEdit) {
        let _ = self.requests.send(Request::Playlist(edit));
    }

    pub fn playlist_more(&self, id: String, token: String) {
        let _ = self.requests.send(Request::PlaylistMore { id, token });
    }

    pub fn playlist_analytics(
        &self,
        id: String,
        songs: Vec<SongItem>,
        created_at: Option<i64>,
        rank: usize,
        total_ranked: usize,
        tier: String,
    ) {
        let _ = self.requests.send(Request::PlaylistAnalytics { id, songs, created_at, rank, total_ranked, tier });
    }

    pub fn record_playlist_visit(&self, id: String) {
        let _ = self.requests.send(Request::RecordPlaylistVisit(id));
    }

    pub fn record_playlist_play(&self, id: String) {
        let _ = self.requests.send(Request::RecordPlaylistPlay(id));
    }

    pub fn export_playlist(&self, title: String, songs: Vec<SongItem>, format: &'static str) {
        let _ = self.requests.send(Request::ExportPlaylist { title, songs, format: format.to_string() });
    }

    pub fn import_playlist(&self) {
        let _ = self.requests.send(Request::ImportPlaylist);
    }

    pub fn toggle_like(&self, song: SongItem) {
        let _ = self.requests.send(Request::ToggleLike(song));
    }

    // how long a finished song was really heard, for the stats here and on paired devices
    pub fn record_listen(&self, song: SongItem, started_ms: i64, listened_ms: i64) {
        let _ = self.requests.send(Request::RecordListen { song, started_ms, listened_ms });
    }

    pub fn record_play(&self, song: SongItem, at: i64) {
        let _ = self.requests.send(Request::RecordPlay { song, at });
    }

    // the song playing now, so a listen cut short by quitting is still counted at the next start
    pub fn checkpoint_listen(&self, song: SongItem, started_ms: i64, listened_ms: i64) {
        let _ = self.requests.send(Request::CheckpointListen(PendingListen { song, started_at: started_ms, listened_ms }));
    }

    pub fn save_session(&self, session: PlayerSession) {
        let _ = self.requests.send(Request::SaveSession(session));
    }

    pub fn update_settings(&self, settings: AppSettings) {
        let _ = self.requests.send(Request::UpdateSettings(settings));
    }

    pub fn storage_stats(&self) {
        let _ = self.requests.send(Request::StorageStats);
    }

    pub fn clear_cache(&self) {
        let _ = self.requests.send(Request::ClearCache);
    }

    pub fn reset_app(&self) {
        let _ = self.requests.send(Request::ResetApp);
    }

    pub fn export_user_data(&self) {
        let _ = self.requests.send(Request::ExportUserData);
    }

    pub fn import_user_data(&self) {
        let _ = self.requests.send(Request::ImportUserData);
    }

    pub fn pick_music_folder(&self) {
        let _ = self.requests.send(Request::PickMusicFolder);
    }

    pub fn pick_local_files(&self) {
        let _ = self.requests.send(Request::PickLocalFiles);
    }

    pub fn scan_os_local(&self) {
        let _ = self.requests.send(Request::ScanOsLocal);
    }

    pub fn local_tracks(&self) {
        let _ = self.requests.send(Request::LocalTracks);
    }

    pub fn remove_local_folder(&self, folder: String) {
        let _ = self.requests.send(Request::RemoveLocalFolder(folder));
    }

    pub fn remove_local_file(&self, file: String) {
        let _ = self.requests.send(Request::RemoveLocalFile(file));
    }

    pub fn rescan_local(&self) {
        let _ = self.requests.send(Request::RescanLocal);
    }

    pub fn link_state(&self) {
        let _ = self.requests.send(Request::LinkState);
    }

    pub fn link_open_pairing(&self) {
        let _ = self.requests.send(Request::LinkOpenPairing);
    }

    pub fn link_close_pairing(&self) {
        let _ = self.requests.send(Request::LinkClosePairing);
    }

    pub fn link_pair(&self, peer_id: Option<String>, address: Option<String>, code: String) {
        let _ = self.requests.send(Request::LinkPair { peer_id, address, code });
    }

    pub fn link_update_device(&self, id: String, patch: Value) {
        let _ = self.requests.send(Request::LinkUpdateDevice { id, patch });
    }

    pub fn link_unlink(&self, id: String) {
        let _ = self.requests.send(Request::LinkUnlink(id));
    }

    pub fn link_sync(&self, id: String) {
        let _ = self.requests.send(Request::LinkSync(id));
    }

    pub fn link_sync_profile(&self, id: String) {
        let _ = self.requests.send(Request::LinkSyncProfile(id));
    }

    pub fn link_remote_start(&self, id: String) {
        let _ = self.requests.send(Request::LinkRemoteStart(id));
    }

    pub fn link_remote_stop(&self) {
        let _ = self.requests.send(Request::LinkRemoteStop);
    }

    pub fn link_remote_watch(&self, open: bool) {
        let _ = self.requests.send(Request::LinkRemoteWatch(open));
    }

    pub fn link_remote_command(&self, action: &str, position: Option<f64>) {
        let _ = self.requests.send(Request::LinkRemoteCommand { action: action.to_string(), position, value: None });
    }

    // a button that says where it wants the phone to end up, like shuffle on or repeat off
    pub fn link_remote_set(&self, action: &str, value: Value) {
        let _ = self.requests.send(Request::LinkRemoteCommand { action: action.to_string(), position: None, value: Some(value) });
    }

    pub fn link_remote_queue(&self, action: &str, index: i64) {
        let _ = self.requests.send(Request::LinkRemoteQueue { action: action.to_string(), index });
    }

    pub fn link_remote_play(&self, songs: Vec<SongItem>, index: usize, position: f64, mode: &str, title: Option<String>) {
        let _ = self.requests.send(Request::LinkRemotePlay { songs, index, position, mode: mode.to_string(), title });
    }

    // what plays here goes over to a paired device, which this computer then steers
    pub fn link_hand_over(&self, id: String, songs: Vec<SongItem>, index: usize, position: f64, paused: bool) {
        let _ = self.requests.send(Request::LinkHandOver { id, songs, index, position, paused });
    }

    pub fn link_take_over(&self, id: String) {
        let _ = self.requests.send(Request::LinkTakeOver(id));
    }

    pub fn link_update_player(&self, mirror: PlayerMirror) {
        let _ = self.requests.send(Request::LinkUpdatePlayer(mirror));
    }

    pub fn now_playing(&self, accounts: Accounts, listen: Listen) {
        let _ = self.requests.send(Request::NowPlaying(accounts, listen));
    }

    pub fn scrobble(&self, accounts: Accounts, listen: Listen) {
        let _ = self.requests.send(Request::Scrobble(accounts, listen));
    }

    pub fn lastfm_connect(&self, key: String, secret: String) {
        let _ = self.requests.send(Request::LastfmConnect { key, secret });
    }

    // none searches everything at once, a filter asks for one kind
    pub fn search(&self, query: &str, filter: Option<&str>, hide_explicit: bool) {
        let _ = self.requests.send(Request::Search { query: query.to_string(), filter: filter.map(str::to_string), hide_explicit });
    }

    pub fn search_more(&self, query: &str, filter: &str, token: &str, hide_explicit: bool) {
        let _ = self.requests.send(Request::SearchMore {
            query: query.to_string(),
            filter: filter.to_string(),
            token: token.to_string(),
            hide_explicit,
        });
    }

    pub fn search_suggestions(&self, query: &str, hide_explicit: bool) {
        let _ = self.requests.send(Request::SearchSuggestions { query: query.to_string(), hide_explicit });
    }

    pub fn moods(&self) {
        let _ = self.requests.send(Request::Moods);
    }

    pub fn category(&self, browse_id: &str, params: Option<&str>) {
        let _ = self.requests.send(Request::Category { browse_id: browse_id.to_string(), params: params.map(str::to_string) });
    }

    pub fn mood_covers(&self, browse_id: &str, params: Option<&str>) {
        let _ = self.requests.send(Request::MoodCovers {
            browse_id: browse_id.to_string(),
            params: params.map(str::to_string),
        });
    }

    pub fn artist(&self, id: &str) {
        let _ = self.requests.send(Request::Artist(id.to_string()));
    }

    pub fn artist_editorial(&self, id: &str, name: &str) {
        let _ = self.requests.send(Request::ArtistEditorial { id: id.to_string(), name: name.to_string() });
    }

    pub fn artist_avatars(&self, artists: Vec<(Option<String>, String)>) {
        if !artists.is_empty() {
            let _ = self.requests.send(Request::ArtistAvatars(artists));
        }
    }

    pub fn artist_clip(&self, id: &str, url: &str, high_quality: bool) {
        let _ = self.requests.send(Request::ArtistClip { id: id.to_string(), url: url.to_string(), high_quality });
    }

    pub fn song_about(&self, song: SongItem) {
        let _ = self.requests.send(Request::SongAbout(song));
    }

    pub fn video_stream(&self, song: SongItem, high_quality: bool) {
        let _ = self.requests.send(Request::VideoStream { song, high_quality });
    }

    pub fn video_stream_capped(&self, song: SongItem, max_height: u32) {
        let _ = self.requests.send(Request::VideoStreamCapped { song, max_height });
    }

    pub fn video_stream_for_id(&self, song_id: String, video_id: String, max_height: u32) {
        let _ = self.requests.send(Request::VideoStreamForId { song_id, video_id, max_height });
    }

    pub fn search_videos(&self, song_id: String, query: String) {
        let _ = self.requests.send(Request::SearchVideos { song_id, query });
    }

    pub fn profile(&self, edit: ProfileEdit) {
        let _ = self.requests.send(Request::Profile(edit));
    }

    pub fn check_update(&self, previews: bool, manual: bool) {
        let _ = self.requests.send(Request::CheckUpdate { previews, manual });
    }

    pub fn download_update(&self, release: Release) {
        let _ = self.requests.send(Request::DownloadUpdate(release));
    }

    pub fn listenbrainz_check(&self, token: String) {
        let _ = self.requests.send(Request::ListenbrainzCheck(token));
    }

    // discord's status lives on its own thread, these only pass a wish along
    pub fn presence(&self, activity: Option<Activity>) {
        self.discord.set(activity);
    }

    pub fn discord_client(&self, id: String) {
        self.discord.set_client_id(id);
    }

    pub fn discord_status(&self) -> DiscordStatus {
        self.discord.status()
    }

    // everything that's landed since the last frame
    pub fn replies(&self) -> mpsc::TryIter<'_, Reply> {
        self.replies.try_iter()
    }

    pub fn library_replies(&self) -> mpsc::TryIter<'_, LibraryReply> {
        self.library_replies.try_iter()
    }

    pub fn link_replies(&self) -> mpsc::TryIter<'_, LinkReply> {
        self.link_replies.try_iter()
    }

    pub fn mcp_commands(&self) -> mpsc::TryIter<'_, crate::mcp::McpCommand> {
        self.mcp_commands.try_iter()
    }

    pub fn mcp_restart(&self) {
        let _ = self.requests.send(Request::McpRestart);
    }
}

// last.fm sign in trades a token approved in the browser for a session, waiting up to three minutes for the approval
async fn lastfm_sign_in(http: &reqwest::Client, key: &str, secret: &str) -> IntegrationNews {
    if key.trim().is_empty() || secret.trim().is_empty() {
        return IntegrationNews::LastfmFailed("Add a Last.fm API key and secret first.".into());
    }
    let token = match scrobble::lastfm_token(http, key, secret).await {
        Ok(t) => t,
        Err(e) => return IntegrationNews::LastfmFailed(format!("Last.fm said: {e}")),
    };
    if !mochy_core::integrations::open_in_browser(&scrobble::lastfm_approve_url(key, &token)) {
        return IntegrationNews::LastfmFailed("Couldn't open your browser for Last.fm.".into());
    }
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Some((user, session)) = scrobble::lastfm_session(http, key, secret, &token).await {
            return IntegrationNews::LastfmSignedIn { user, session };
        }
    }
    IntegrationNews::LastfmFailed("Last.fm wasn't approved in time. Try connecting again.".into())
}

fn read_manual_lyrics(path: &Path) -> Result<Lyrics, &'static str> {
    use mochy_core::lyrics::parser::LyricsParser;
    use std::io::Read;
    const LIMIT: u64 = 512 * 1024;
    let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default();
    let lrc = extension.eq_ignore_ascii_case("lrc");
    if !lrc && !extension.eq_ignore_ascii_case("txt") {
        return Err("Choose a .lrc or .txt lyrics file.");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Couldn't read this lyrics file.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("This lyrics file is larger than 512 KB.");
    }
    let raw = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let pairs = bytes[2..].chunks_exact(2);
        if !pairs.remainder().is_empty() {
            return Err("Save the lyrics file as UTF-8 or UTF-16.");
        }
        let units: Vec<_> = pairs.map(|pair| {
            if little { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) }
        }).collect();
        String::from_utf16(&units).map_err(|_| "Save the lyrics file as UTF-8 or UTF-16.")?
    } else {
        let text = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
            .map_err(|_| "Save the lyrics file as UTF-8 or UTF-16.")?;
        text.to_owned()
    };
    if raw.contains('\0') {
        return Err("Save the lyrics file as UTF-8 or UTF-16.");
    }
    let mut parsed = if lrc {
        let text = raw.lines().filter(|line| {
            let line = line.trim();
            !line.strip_prefix('[').and_then(|line| line.strip_suffix(']')).and_then(|line| line.split_once(':'))
                .is_some_and(|(tag, _)| ["ar", "al", "ti", "au", "by", "re", "ve", "length"].iter().any(|key| tag.eq_ignore_ascii_case(key)))
        }).collect::<Vec<_>>().join("\n");
        LyricsParser::parse(&text, LyricsProvider::Module)
    } else {
        LyricsParser::plain(&raw, LyricsProvider::Module)
    }.ok_or("This file has no lyrics.")?;
    parsed.provider_name = "Imported lyrics".to_owned();
    Ok(parsed)
}

async fn usual_lyrics(song: &SongItem, innertube: &InnerTube, lyrics: &LyricsService, library: &Library, mods: &tokio::sync::RwLock<Vec<Module>>, retry: bool) -> Option<Lyrics> {
    // A provider that stalls should not keep downloaded audio from becoming available.
    let timeout = Duration::from_secs(if retry { 50 } else { 28 });
    tokio::time::timeout(timeout, async {
        let enabled: Vec<_> = mods.read().await.iter().filter(|m| m.enabled && m.has_lyrics()).cloned().collect();
        let original = downloads::original_song(song.clone());
        for module in enabled {
            if let Some(found) = modules::lyrics(&innertube.http, &module, &track_of(&original)).await {
                if !found.lines.is_empty() {
                    return Some(found);
                }
            }
        }
        let settings = library.get_settings().await;
        let providers = settings.ordered_enabled_providers();
        let order_first = settings.prefs.pointer("/nowPlaying/lyricsOrderOverride").and_then(Value::as_bool).unwrap_or(false);
        let query = LyricsQuery::from_song(&original, None, None);
        if retry {
            let candidates = lyrics.all_candidates(query.clone(), &providers).await;
            LyricsService::pick_best(&candidates, &query, providers.len(), order_first).map(|best| best.lyrics)
        } else {
            lyrics.lyrics(query, &providers, order_first).await.best
        }.filter(|found| !found.lines.is_empty())
    }).await.ok().flatten()
}

async fn append_playlist_pages(innertube: &InnerTube, songs: &mut Vec<SongItem>, mut continuation: Option<String>) -> bool {
    let mut seen = std::collections::HashSet::new();
    while let Some(token) = continuation {
        if !seen.insert(token.clone()) {
            return false;
        }
        let Ok((page, next)) = innertube.playlist_continuation(&token).await else { return false };
        songs.extend(page);
        continuation = next;
    }
    true
}

async fn resolve_album_browse_id(innertube: &InnerTube, spec: &str) -> Option<String> {
    let mut parts = spec.splitn(3, '|');
    let title_q = parts.next().unwrap_or("").trim();
    let artist_q = parts.next().unwrap_or("").trim();
    let song_q = parts.next().unwrap_or("").trim();

    let norm = |s: &str| -> String {
        s.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let strip_parens = |s: &str| -> String {
        let mut out = String::with_capacity(s.len());
        let mut depth = 0usize;
        for ch in s.chars() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ if depth == 0 => out.push(ch),
                _ => {}
            }
        }
        out
    };
    let core_words = |s: &str| -> Vec<String> {
        let stop = [
            "original", "motion", "picture", "soundtrack", "ost", "deluxe", "edition", "album",
            "the", "ep", "single", "remastered", "expanded", "version", "from", "with", "feat",
            "ft", "and", "of", "in", "a", "an",
        ];
        norm(&strip_parens(s))
            .split_whitespace()
            .filter(|w| !stop.contains(w))
            .map(str::to_string)
            .collect()
    };

    let title_needle = norm(title_q);
    let core_needle = core_words(title_q);
    let artist_needle = norm(artist_q);

    // 1. try album search with strict core-title matching (never fall back to an unrelated OST)
    let album_query = if artist_q.is_empty() {
        title_q.to_string()
    } else {
        format!("{title_q} {artist_q}")
    };
    if let Ok(res) = innertube.search(&album_query, "albums").await {
        let mut best: Option<(i32, String)> = None;
        for item in res.items {
            if let YTItem::Album(a) = item {
                if a.browse_id.trim().is_empty() {
                    continue;
                }
                let cand_title = norm(&a.title);
                let cand_core = core_words(&a.title);
                let full_eq = !title_needle.is_empty() && cand_title == title_needle;
                let artist_ok = !artist_needle.is_empty()
                    && a.artists.iter().any(|ar| {
                        let an = norm(&ar.name);
                        !an.is_empty() && (an == artist_needle || an.contains(&artist_needle) || artist_needle.contains(&an))
                    });
                let overlap = core_needle.iter().filter(|w| cand_core.contains(w)).count();
                let core_all_match = !core_needle.is_empty() && overlap == core_needle.len();

                if full_eq && artist_ok {
                    return Some(a.browse_id);
                }
                let mut score = 0i32;
                if full_eq {
                    score += 100;
                } else if core_all_match {
                    score += 60;
                } else if overlap > 0 && overlap * 2 >= core_needle.len() {
                    score += 25 + (overlap as i32) * 8;
                } else {
                    continue;
                }
                if artist_ok {
                    score += 40;
                }
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((score, a.browse_id));
                }
            }
        }
        if let Some((score, id)) = best {
            if score >= 60 {
                return Some(id);
            }
        }
    }

    // 2. soundtrack singles / mismatched local tags: look up the song itself and grab its album id
    let song_seed = if !song_q.is_empty() { song_q } else { title_q };
    let song_query = if artist_q.is_empty() {
        song_seed.to_string()
    } else {
        format!("{song_seed} {artist_q}")
    };
    let song_core = core_words(song_seed);
    if let Ok(res) = innertube.search(&song_query, "songs").await {
        let mut best: Option<(i32, String)> = None;
        for item in res.items {
            if let YTItem::Song(s) = item {
                let Some(alb) = s.album.as_ref().filter(|al| !al.id.trim().is_empty()) else {
                    continue;
                };
                let s_core = core_words(&s.title);
                let overlap = song_core.iter().filter(|w| s_core.contains(w)).count();
                let artist_ok = !artist_needle.is_empty()
                    && s.artists.iter().any(|ar| {
                        let an = norm(&ar.name);
                        !an.is_empty() && (an == artist_needle || an.contains(&artist_needle) || artist_needle.contains(&an))
                    });
                let mut score = 0i32;
                if !song_core.is_empty() && overlap == song_core.len() {
                    score += 60;
                } else if overlap > 0 {
                    score += (overlap as i32) * 15;
                }
                if artist_ok {
                    score += 40;
                }
                if norm(&alb.name) == title_needle {
                    score += 20;
                }
                if score >= 40 && best.as_ref().is_none_or(|(sc, _)| score > *sc) {
                    best = Some((score, alb.id.clone()));
                }
            }
        }
        if let Some((_, id)) = best {
            return Some(id);
        }
    }

    None
}

async fn load_collection(innertube: &InnerTube, library: &Library, id: &CollectionId) -> Result<Collection, String> {
    let sorry = |_| "Couldn't open this. Check your connection and try again.".to_string();
    match id {
        CollectionId::Album(browse_id) => {
            let resolved_id = if let Some(spec) = browse_id.strip_prefix("lookup:") {
                resolve_album_browse_id(innertube, spec)
                    .await
                    .ok_or_else(|| "Couldn't find this album on YouTube Music.".to_string())?
            } else {
                browse_id.clone()
            };
            let page = innertube.album(&resolved_id).await.map_err(sorry)?;
            let artists = page.album.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
            let subtitle = match (artists.is_empty(), page.album.year) {
                (false, Some(y)) => format!("{artists} · {y}"),
                (false, None) => artists,
                (true, Some(y)) => y.to_string(),
                (true, None) => "Album".into(),
            };
            Ok(Collection { title: page.album.title, subtitle, cover: Some(page.album.thumbnail), songs: page.songs, ..Collection::default() })
        }
        CollectionId::Playlist(playlist_id) => {
            if playlist_id == LOCAL_LIKED_ID {
                library.reload().await;
                let snap = library.snapshot().await;
                let cover = snap.liked_songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty());
                let subtitle = song_count_label(snap.liked_songs.len());
                return Ok(Collection { title: "Liked songs".into(), subtitle, cover, songs: snap.liked_songs, ..Collection::default() });
            }
            if let Some((title, cover_choice, description, created_at, is_pinned, device_name, songs)) = library.playlist_detail(playlist_id).await {
                let picked = cover_choice.clone().filter(|c| local_image_path(c).is_some() || c.starts_with("http://") || c.starts_with("https://") || c.starts_with("link-playlist-art:"));
                let cover = picked.or_else(|| songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty()));
                // what it's about leads, the way the phone puts the description under the title
                let count = song_count_label(songs.len());
                let subtitle = match description.as_deref() {
                    Some(about) => format!("{about} \u{b7} {count}"),
                    None => count,
                };
                return Ok(Collection {
                    title,
                    subtitle,
                    cover,
                    cover_choice,
                    description,
                    creator: None,
                    created_at,
                    is_pinned,
                    device_name,
                    songs,
                    continuation: None,
                });
            }
            let page = innertube.playlist(playlist_id).await.map_err(sorry)?;
            let subtitle = page.playlist.author.clone().or(page.playlist.song_count_text.clone()).unwrap_or_else(|| "Playlist".into());
            Ok(Collection {
                title: page.playlist.title,
                subtitle,
                cover: page.playlist.thumbnail,
                creator: page.playlist.author,
                songs: page.songs,
                continuation: page.continuation,
                ..Collection::default()
            })
        }
    }
}

fn csv_cell(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn extract_yt_id(target: &str) -> Option<String> {
    let t = target.trim();
    if let Some(pos) = t.find("v=") {
        let id: String = t[pos + 2..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if id.len() >= 8 {
            return Some(id);
        }
    }
    if let Some(pos) = t.find("youtu.be/") {
        let id: String = t[pos + 9..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if id.len() >= 8 {
            return Some(id);
        }
    }
    None
}

fn split_artist_title(raw: &str) -> (String, String) {
    if let Some((a, t)) = raw.split_once(" - ") {
        (a.trim().to_string(), t.trim().to_string())
    } else {
        (String::new(), raw.trim().to_string())
    }
}

fn make_imported_song(target: &str, artist: String, title: String, album: Option<String>, duration: Option<i64>) -> Option<SongItem> {
    let trimmed = target.trim();
    let (id, source) = if let Some(yt_id) = extract_yt_id(trimmed) {
        (yt_id, None)
    } else if !trimmed.is_empty() && Path::new(trimmed).exists() {
        (format!("local:{trimmed}"), Some(format!("local:{trimmed}")))
    } else {
        return None;
    };
    let clean_title = if title.trim().is_empty() {
        Path::new(trimmed).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| id.clone())
    } else {
        title.trim().to_string()
    };
    let artists = if artist.trim().is_empty() {
        Vec::new()
    } else {
        artist
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|name| mochy_core::youtube::models::ArtistRef { name: name.to_string(), id: None })
            .collect()
    };
    let album_item = album.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).map(|name| mochy_core::youtube::models::AlbumRef { name, id: String::new() });
    let thumbnail = if source.is_none() {
        format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
    } else {
        String::new()
    };
    Some(SongItem {
        id,
        title: clean_title,
        artists,
        album: album_item,
        duration: duration.filter(|&d| d > 0),
        thumbnail,
        explicit: false,
        music_video_type: None,
        source,
    })
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

fn parse_imported_playlist(text: &str, ext: &str) -> Vec<SongItem> {
    let mut songs = Vec::new();
    if ext == "pls" {
        let mut files: HashMap<String, String> = HashMap::new();
        let mut titles: HashMap<String, String> = HashMap::new();
        let mut lens: HashMap<String, i64> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                if let Some(num) = key.strip_prefix("file") {
                    if !files.contains_key(num) {
                        order.push(num.to_string());
                    }
                    files.insert(num.to_string(), v.trim().to_string());
                } else if let Some(num) = key.strip_prefix("title") {
                    titles.insert(num.to_string(), v.trim().to_string());
                } else if let Some(num) = key.strip_prefix("length") {
                    if let Ok(d) = v.trim().parse::<i64>() {
                        lens.insert(num.to_string(), d);
                    }
                }
            }
        }
        for num in order {
            let Some(file) = files.get(&num) else { continue };
            let (artist, title) = titles.get(&num).map(|t| split_artist_title(t)).unwrap_or_default();
            if let Some(song) = make_imported_song(file, artist, title, None, lens.get(&num).copied()) {
                songs.push(song);
            }
        }
    } else if ext == "csv" {
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let cols = parse_csv_line(line);
            if i == 0 && cols.first().is_some_and(|h| h.eq_ignore_ascii_case("title")) {
                continue;
            }
            let title = cols.first().cloned().unwrap_or_default();
            let artist = cols.get(1).cloned().unwrap_or_default();
            let album = cols.get(2).cloned();
            let dur = cols.get(3).and_then(|d| d.trim().parse::<i64>().ok());
            let source = cols.get(4).cloned().unwrap_or_default();
            if let Some(song) = make_imported_song(&source, artist, title, album, dur) {
                songs.push(song);
            }
        }
    } else {
        // M3U / M3U8
        let mut pending_meta: Option<(String, String, Option<i64>)> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("#EXTINF:") {
                let (dur_part, label_part) = rest.split_once(',').unwrap_or((rest, ""));
                let dur = dur_part.trim().parse::<i64>().ok();
                let (artist, title) = split_artist_title(label_part);
                pending_meta = Some((artist, title, dur));
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            let (artist, title, dur) = pending_meta.take().unwrap_or_default();
            if let Some(song) = make_imported_song(line, artist, title, None, dur) {
                songs.push(song);
            }
        }
    }
    songs
}

fn write_playlist_export(downloads: &Downloads, path: &Path, songs: &[SongItem], ext: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let ready = downloads.ready_ids();
    let track_target = |song: &SongItem| -> String {
        if ready.contains(&song.id) {
            downloads.audio_path(&song.id).to_string_lossy().into_owned()
        } else {
            format!("https://music.youtube.com/watch?v={}", song.id)
        }
    };

    let mut content = String::new();
    if ext == "csv" {
        content.push_str("Title,Artists,Album,DurationSeconds,Source\n");
        for song in songs {
            let album = song.album.as_ref().map(|a| a.name.as_str()).unwrap_or("");
            let dur = song.duration.map(|d| d.to_string()).unwrap_or_default();
            content.push_str(&format!(
                "{},{},{},{},{}\n",
                csv_cell(&song.title),
                csv_cell(&song.artist_names()),
                csv_cell(album),
                dur,
                csv_cell(&track_target(song)),
            ));
        }
    } else if ext == "pls" {
        content.push_str("[playlist]\n");
        for (i, song) in songs.iter().enumerate() {
            let n = i + 1;
            let len = song.duration.unwrap_or(-1);
            content.push_str(&format!("File{n}={}\n", track_target(song)));
            content.push_str(&format!("Title{n}={} - {}\n", song.artist_names(), song.title));
            content.push_str(&format!("Length{n}={len}\n"));
        }
        content.push_str(&format!("NumberOfEntries={}\nVersion=2\n", songs.len()));
    } else {
        content.push_str("#EXTM3U\n");
        for song in songs {
            let len = song.duration.unwrap_or(-1);
            content.push_str(&format!("#EXTINF:{len},{} - {}\n", song.artist_names(), song.title));
            content.push_str(&format!("{}\n", track_target(song)));
        }
    }
    std::fs::write(path, content).map_err(|e| e.to_string())
}

fn song_count_label(count: usize) -> String {
    let words = match count {
        0 => "No songs yet".into(),
        1 => "1 song".into(),
        n => format!("{n} songs"),
    };
    crate::i18n::tr(words.into()).into_owned()
}

// asks the user for a picture, crops it to a 720px square in playlist_covers, and updates the library
async fn pick_and_save_cover(library: &Library, playlist_id: &str, out: &mpsc::Sender<LibraryReply>, wake: &Wake) {
    let Some(source) = crate::system::pick_file("Choose a playlist cover", "Pictures", &["png", "jpg", "jpeg", "webp"]).await else { return };
    let covers_dir = library.covers_dir();
    let pid = playlist_id.to_string();
    let saved = tokio::task::spawn_blocking(move || save_picked_cover(&covers_dir, &pid, &source))
        .await
        .unwrap_or_else(|_| Err("Couldn't save that picture. Try again.".into()));
    let result = match saved {
        Ok(path) => {
            library.reload().await;
            library.set_playlist_cover(playlist_id, Some(path)).await
        }
        Err(message) => Err(message),
    };
    match result {
        Ok(_) => {
            if out.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                wake();
            }
        }
        Err(message) => {
            if out.send(LibraryReply::CoverError(message)).is_ok() {
                wake();
            }
        }
    }
}

// sets a chosen cover, cropping and saving a picked picture first, and hands back what to tell the listener if the picture didn't work
async fn apply_cover(library: &Library, playlist_id: &str, pick: CoverPick) -> Option<String> {
    let cover = match pick {
        CoverPick::Style(key) => key,
        CoverPick::Picture(source) => {
            let (covers_dir, pid) = (library.covers_dir(), playlist_id.to_string());
            let saved = tokio::task::spawn_blocking(move || save_picked_cover(&covers_dir, &pid, &source)).await;
            match saved.unwrap_or_else(|_| Err("Couldn't save that picture. Try again.".into())) {
                Ok(path) => path,
                Err(message) => return Some(message),
            }
        }
    };
    library.set_playlist_cover(playlist_id, Some(cover)).await.err()
}

// center-crops a picked image to a 720px square jpeg under playlist_covers, matching the phone's export size
pub fn save_picked_cover(covers_dir: &Path, playlist_id: &str, source: &Path) -> Result<String, String> {
    let bytes = std::fs::read(source).map_err(|_| "Couldn't read that picture.".to_string())?;
    let decoded = image::load_from_memory(&bytes).map_err(|_| "Couldn't open that picture. Try a PNG, JPEG, or WebP image.".to_string())?;
    let square = decoded.resize_to_fill(PICKED_COVER_SIZE, PICKED_COVER_SIZE, image::imageops::FilterType::Lanczos3).to_rgb8();
    std::fs::create_dir_all(covers_dir).map_err(|_| "Couldn't create the covers folder.".to_string())?;
    let safe_id: String = playlist_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dest = covers_dir.join(format!("img.{safe_id}.{stamp}.jpg"));
    let mut out = std::fs::File::create(&dest).map_err(|_| "Couldn't save that picture.".to_string())?;
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, PICKED_COVER_QUALITY);
    encoder.encode_image(&square).map_err(|_| "Couldn't save that picture.".to_string())?;
    Ok(dest.to_string_lossy().into_owned())
}

fn open_dir(path: &Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

fn merge_downloads_into_local(tracks: &mut Vec<mochy_core::local::LocalTrack>, downloads: &Downloads) {
    use std::collections::HashSet;
    let existing: HashSet<String> = tracks.iter().map(|t| t.id.clone()).collect();
    for dl in downloads.rows() {
        let crate::downloads::Status::Ready { bytes } = dl.status else { continue };
        if existing.contains(&dl.song.id) {
            continue;
        }
        let audio_path = downloads.audio_path(&dl.song.id);
        if !audio_path.is_file() {
            continue;
        }
        let format = dl.quality_label().unwrap_or_else(|| "AUDIO".into());
        tracks.push(mochy_core::local::LocalTrack {
            id: dl.song.id.clone(),
            path: audio_path.to_string_lossy().into_owned(),
            title: dl.song.title.clone(),
            artist: dl.song.artist_names(),
            album: dl.song.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            duration: dl.duration.unwrap_or(dl.song.duration.unwrap_or(0) as f64).round() as i64,
            track: None,
            mime: String::new(),
            format,
            bytes,
            modified: dl.downloaded_at.unwrap_or(0) / 1000,
            sample_rate: dl.sample_rate.and_then(|sr| u32::try_from(sr).ok()),
            bit_depth: None,
            has_art: dl.cover_file.is_some(),
            offline: false,
        });
    }
}

async fn compute_storage(library: &Library, local: &LocalMusic) -> StorageStats {
    let tracks = local.all().await;
    let local_bytes: u64 = tracks.iter().map(|t| t.bytes).sum();
    let covers_bytes = dir_bytes(&library.covers_dir());
    StorageStats {
        library_bytes: library.store_size_bytes(),
        local_tracks: tracks.len(),
        local_bytes,
        covers_bytes,
    }
}

fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

fn clear_covers_cache(library: &Library) -> u64 {
    let cache = library.data_dir().join("cache");
    let freed = dir_bytes(&cache);
    let _ = std::fs::remove_dir_all(&cache);
    freed
}

// every recommendation row at once, each kind sent home the moment it lands, with the artist pages fetched once for all the rows that use them
async fn recommend(recommender: &Recommender, library: &Library, hide_explicit: bool, out: &mpsc::Sender<Reply>, wake: &Wake) {
    let send = |reply: Reply| {
        if out.send(reply).is_ok() {
            wake();
        }
    };
    let taste = Taste::new(&library.listening().await);
    let songs = async {
        send(Reply::Recommended(RowKind::BecauseYouLike, recommender.because_you_like(&taste, hide_explicit).await));
    };
    let genres = async {
        let (yours, fresh) = recommender.genres(&taste, hide_explicit).await;
        send(Reply::Recommended(RowKind::YourGenre, yours));
        send(Reply::Recommended(RowKind::NewGenre, fresh));
    };
    let artists = async {
        let pages = recommender.artist_pages(&taste).await;
        let (live, music) = recommend::artist_videos(&pages, hide_explicit);
        send(Reply::ArtistVideos { live, music });
        send(Reply::Recommended(RowKind::NewFromArtists, recommend::new_from_artists(&pages, hide_explicit).into_iter().collect()));
        send(Reply::Recommended(RowKind::MoreLike, recommender.more_like(&taste, &pages, hide_explicit).await));
    };
    tokio::join!(songs, genres, artists);
}

async fn export_user_data(library: &Library, out: &mpsc::Sender<Reply>, wake: &Wake) {
    let Some(file) = crate::system::save_file("Export Mochy backup", "mochy-backup.json", "JSON", &["json"]).await else { return };
    let msg = match library.export_json().await {
        Ok(json) => match std::fs::write(&file, json) {
            Ok(()) => "Exported your library and settings.".into(),
            Err(_) => "Couldn't write the backup file.".into(),
        },
        Err(e) => format!("Couldn't export your data ({e})."),
    };
    if out.send(Reply::Toast(msg)).is_ok() {
        wake();
    }
}

async fn import_user_data(library: &Library, out: &mpsc::Sender<Reply>, lib_out: &mpsc::Sender<LibraryReply>, wake: &Wake) {
    let Some(file) = crate::system::pick_file("Import Mochy backup", "JSON", &["json"]).await else { return };
    let msg = match std::fs::read_to_string(&file) {
        Ok(raw) => match library.import_json(&raw).await {
            Ok(snap) => {
                let _ = lib_out.send(LibraryReply::Snapshot(snap));
                let _ = out.send(Reply::Settings(library.get_settings().await));
                "Imported your backup.".into()
            }
            Err(e) => format!("Couldn't import that backup ({e})."),
        },
        Err(_) => "Couldn't read that file.".into(),
    };
    if out.send(Reply::Toast(msg)).is_ok() {
        wake();
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

// what a module is asked about, the song's name, its first artist, album and length
fn track_of(song: &SongItem) -> modules::Track {
    modules::Track {
        title: song.title.clone(),
        artist: song.artists.first().map(|a| a.name.clone()).unwrap_or_default(),
        album: song.album.as_ref().map(|a| a.name.clone()),
        duration_secs: song.duration,
    }
}

// a song living on a paired phone plays from the phone over the wi-fi, and a file on this computer straight from the disk, while anything else is youtube's
async fn linked_or_local(link: &Arc<LinkHub>, local: &LocalMusic, downloads: &Downloads, song: &SongItem) -> Option<Result<Playable, String>> {
    let source = song.source.as_deref()?;
    let duration = song.duration.map(|d| d as f64);
    if let Some(device_id) = source.strip_prefix("link:") {
        return Some(start_device_stream(link, device_id, song, duration).await);
    }
    if source != "local" {
        return None;
    }
    let Some(track) = local.get(&song.id).await else {
        let mut dl_song = song.clone();
        dl_song.source = Some(crate::downloads::SOURCE.into());
        if let Some(playable) = downloads.playable(&dl_song) {
            return Some(Ok(playable));
        }
        // deleted download/local entry that corresponds to an online song ID: fall back to streaming online
        let online = crate::downloads::original_song(dl_song);
        if crate::downloads::supported(&online) {
            return None;
        }
        return Some(Err("Couldn't find this song's file on this computer any more.".into()));
    };
    let ext = Path::new(&track.path).extension().and_then(|e| e.to_str()).unwrap_or("").to_uppercase();
    let Some(buffer) = StreamBuffer::from_file(PathBuf::from(&track.path)) else {
        return Some(Err("Couldn't find this song's file on this computer any more.".into()));
    };
    let file_size = Some(buffer.len());
    let meta = StreamMeta {
        provider: "Local file".into(),
        codec: if ext.is_empty() { "FILE".into() } else { track.quality() },
        mime: Some(track.mime.clone()),
        sample_rate: track.sample_rate.map(i64::from),
        bitrate: None,
        loudness_db: None,
        file_size,
        media_id: song.id.clone(),
        device: None,
    };
    Some(Ok(Playable { buffer, duration, loudness_db: None, meta }))
}

// a song living on a paired phone, found again first when it moved, then downloaded over the wi-fi and never asked of youtube
async fn start_device_stream(link: &Arc<LinkHub>, device_id: &str, song: &SongItem, duration: Option<f64>) -> Result<Playable, String> {
    let path = format!("/file/{}", song.id);
    let away = "This song lives on a phone that isn't around right now. Open Mochy there and try again.";
    let url = link.reach_file(device_id, &path, false).await.ok_or(away)?;
    let file = link.file_of(device_id, &song.id).await;
    let mime = file.as_ref().map(|f| f.mime.clone()).filter(|m| !m.is_empty());
    let meta = StreamMeta {
        provider: "Mochy Link".into(),
        // left empty so the stream info names what the decoder really found, a phone's mime can't tell aac from alac
        codec: String::new(),
        mime,
        file_size: file.as_ref().map(|f| f.bytes).filter(|b| *b > 0),
        media_id: song.id.clone(),
        device: link.device_name(device_id).await,
        ..StreamMeta::default()
    };
    let buffer = StreamBuffer::new();
    tokio::spawn(download_from_device(link.clone(), device_id.to_string(), path, url, buffer.clone()));
    Ok(Playable { buffer, duration, loudness_db: None, meta })
}

// a module's stream downloads the same way as youtube's, it just never asks youtube for a fresh link
fn start_module_stream(innertube: &Arc<InnerTube>, song_id: &str, found: modules::Found) -> Playable {
    let provider = if found.module.is_empty() { "Module".into() } else { found.module.clone() };
    let codec = if found.format.is_empty() { "MODULE".into() } else { found.format.to_uppercase() };
    let buffer = StreamBuffer::new();
    let duration = found.seconds.map(|length| length as f64);
    let meta = StreamMeta { provider, codec: codec.clone(), sample_rate: found.sample_rate, media_id: song_id.to_string(), ..StreamMeta::default() };
    if let Some(pieces) = found.pieces {
        tokio::spawn(download_pieces(innertube.play_http(), pieces, found.start, buffer.clone()));
        return Playable { buffer, duration, loudness_db: None, meta };
    }
    let info = StreamInfo {
        url: found.url,
        proxy_url: String::new(),
        headers: Default::default(),
        codec,
        sample_rate: None,
        bitrate: None,
        loudness_db: None,
        expires_at_unix: 0,
        is_hls: false,
        approx_duration: None,
        format_label: String::new(),
        content_length: None,
        mime_type: None,
        patched_init: None,
    };
    tokio::spawn(download(innertube.clone(), song_id.to_string(), false, info, buffer.clone()));
    Playable { buffer, duration, loudness_db: None, meta }
}

// joined in order the pieces are one ordinary file, so the decoder never knows the difference
async fn download_pieces(http: reqwest::Client, pieces: modules::dash::Pieces, start: Vec<u8>, buffer: Arc<StreamBuffer>) {
    buffer.set_total(pieces.size);
    buffer.push(&start);
    let whole = modules::dash::fetch(http, pieces.urls, |bytes| {
        buffer.push(bytes);
        !unwanted(&buffer)
    }).await;
    buffer.finish(whole);
}

// turns youtube's reason into a plain sentence, so a dropped connection isn't blamed on youtube
fn classify_stream_error(reason: &str) -> String {
    let lower = reason.to_lowercase();
    // the bot check is youtube doubting this computer for a while, not this song needing an account
    if lower.contains("not a bot") {
        return "YouTube is checking this isn't a bot. Try again in a moment.".into();
    }
    if lower.contains("sign in") || lower.contains("age") || lower.contains("login_required") {
        return "YouTube wants you signed in to play this one, so it was skipped.".into();
    }
    if lower.contains("network error") || lower.contains("dns") || lower.contains("timed out") {
        return "Couldn't reach YouTube. Check your connection and try again.".into();
    }
    "YouTube wouldn't hand over this song. Try again in a moment.".into()
}

async fn youtube_audio(innertube: &InnerTube, song_id: &str, high_quality: bool) -> Result<StreamInfo, String> {
    // youtube's player answer sometimes never comes, and past this saying so beats a song that silently never starts
    let asked = tokio::time::timeout(STREAM_TIMEOUT, innertube.stream(song_id, &mochy_core::youtube::wish::Wish { is_high: high_quality, ..Default::default() })).await;
    let info = match asked {
        Ok(Ok(info)) => info,
        Ok(Err(reason)) => {
            // youtube's own words go to the log, since the popup only says it in plain terms
            crate::diag::log(&format!("no link for {song_id}: {reason}"));
            return Err(classify_stream_error(&reason));
        }
        Err(_) => {
            crate::diag::log(&format!("no link for {song_id}: youtube didn't answer within {} seconds", STREAM_TIMEOUT.as_secs()));
            return Err("YouTube took too long to answer. Check your connection and try again.".into());
        }
    };
    if info.codec != "AAC" && info.codec != "Opus" {
        return Err("This song comes in a format the app can't play yet.".into());
    }
    Ok(info)
}

fn youtube_meta(song_id: &str, info: &StreamInfo) -> StreamMeta {
    StreamMeta {
        provider: "YouTube Music".into(),
        codec: info.codec.clone(),
        mime: info.mime_type.clone(),
        sample_rate: info.sample_rate,
        bitrate: info.bitrate,
        loudness_db: info.loudness_db,
        file_size: info.content_length,
        media_id: song_id.to_string(),
        device: None,
    }
}

// asks youtube where the song lives and starts downloading it, answering as soon as the first bytes can
async fn start_stream(innertube: &Arc<InnerTube>, song_id: &str, high_quality: bool) -> Result<Playable, String> {
    let info = youtube_audio(innertube, song_id, high_quality).await?;
    let buffer = StreamBuffer::new();
    let (duration, loudness_db) = (info.approx_duration, info.loudness_db);
    let meta = youtube_meta(song_id, &info);
    tokio::spawn(download(innertube.clone(), song_id.to_string(), high_quality, info, buffer.clone()));
    Ok(Playable { buffer, duration, loudness_db, meta })
}

fn monochrome_query(song: &SongItem) -> monochrome::TrackQuery {
    monochrome::TrackQuery {
        title: song.title.clone(),
        artists: song.artists.iter().map(|a| a.name.clone()).collect(),
        album: song.album.as_ref().map(|a| a.name.clone()),
        duration_ms: song.duration.map(|s| s * 1000),
        isrc: None,
    }
}

async fn ensure_monochrome_session(http: &reqwest::Client, monochrome: &MonochromeClient, force: bool) -> Result<(), String> {
    use std::sync::{Mutex, OnceLock};
    const REST_SECS: &[u64] = &[0, 60, 5 * 60, 15 * 60];
    static BACKOFF: OnceLock<Mutex<(usize, Option<std::time::Instant>)>> = OnceLock::new();

    if !force && !monochrome.needs_session_refresh() {
        return Ok(());
    }
    if !force {
        let (fails, last) = *BACKOFF.get_or_init(|| Mutex::new((0, None))).lock().unwrap();
        let rest = REST_SECS[fails.min(REST_SECS.len() - 1)];
        if let Some(at) = last {
            if at.elapsed() < Duration::from_secs(rest) {
                return Err("Monochrome quick check is resting after a recent failure.".into());
            }
        }
    }
    let Some(token) = crate::webcheck::acquire_turnstile_token().await else {
        if let Ok(mut guard) = BACKOFF.get_or_init(|| Mutex::new((0, None))).lock() {
            guard.0 = (guard.0 + 1).min(REST_SECS.len() - 1);
            guard.1 = Some(std::time::Instant::now());
        }
        return Err("Monochrome quick check wasn't completed.".into());
    };
    match monochrome.exchange_turnstile_token(http, &token).await {
        Ok(_) => {
            if let Ok(mut guard) = BACKOFF.get_or_init(|| Mutex::new((0, None))).lock() {
                guard.0 = 0;
                guard.1 = None;
            }
            Ok(())
        }
        Err(err) => {
            if let Ok(mut guard) = BACKOFF.get_or_init(|| Mutex::new((0, None))).lock() {
                guard.0 = (guard.0 + 1).min(REST_SECS.len() - 1);
                guard.1 = Some(std::time::Instant::now());
            }
            Err(err)
        }
    }
}

async fn resolve_monochrome(http: &reqwest::Client, monochrome: &MonochromeClient, query: &monochrome::TrackQuery, quality: monochrome::Quality) -> Result<monochrome::ResolvedStream, monochrome::ResolveError> {
    match tokio::time::timeout(MONOCHROME_TIMEOUT, monochrome.resolve_with_quality(http, query, quality)).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(monochrome::ResolveError::NoSession)) => {
            if ensure_monochrome_session(http, monochrome, false).await.is_ok() {
                match tokio::time::timeout(MONOCHROME_TIMEOUT, monochrome.resolve_with_quality(http, query, quality)).await {
                    Ok(res) => res,
                    Err(_) => Err(monochrome::ResolveError::Unavailable("Monochrome timed out".into())),
                }
            } else {
                Err(monochrome::ResolveError::NoSession)
            }
        }
        Ok(Err(err)) => Err(err),
        Err(_) => Err(monochrome::ResolveError::Unavailable("Monochrome timed out".into())),
    }
}

async fn resolve_monochrome_exact(http: &reqwest::Client, monochrome: &MonochromeClient, id: &str, title: &str, artist: &str, album: Option<String>, duration_ms: Option<i64>, quality: monochrome::Quality) -> Result<monochrome::ResolvedStream, monochrome::ResolveError> {
    match tokio::time::timeout(MONOCHROME_TIMEOUT, monochrome.open_track_by_id(http, id, title, artist, album.clone(), duration_ms, quality)).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(monochrome::ResolveError::NoSession)) => {
            if ensure_monochrome_session(http, monochrome, false).await.is_ok() {
                match tokio::time::timeout(MONOCHROME_TIMEOUT, monochrome.open_track_by_id(http, id, title, artist, album, duration_ms, quality)).await {
                    Ok(res) => res,
                    Err(_) => Err(monochrome::ResolveError::Unavailable("Monochrome timed out".into())),
                }
            } else {
                Err(monochrome::ResolveError::NoSession)
            }
        }
        Ok(Err(err)) => Err(err),
        Err(_) => Err(monochrome::ResolveError::Unavailable("Monochrome timed out".into())),
    }
}

#[allow(clippy::too_many_arguments)]
async fn resolve_monochrome_with_retries(
    http: &reqwest::Client,
    monochrome: &MonochromeClient,
    query: &monochrome::TrackQuery,
    preferred: monochrome::Quality,
    max_attempts: usize,
    outgoing: &mpsc::Sender<Reply>,
    context_label: &str,
) -> Result<monochrome::ResolvedStream, monochrome::ResolveError> {
    let tiers = preferred.cascade();
    let mut tier_idx = 0usize;
    let mut last_err = monochrome::ResolveError::Unavailable("Monochrome failed".into());
    for attempt in 1..=max_attempts {
        let quality = tiers[tier_idx];
        match resolve_monochrome(http, monochrome, query, quality).await {
            Ok(resolved) => {
                if attempt > 1 || tier_idx > 0 {
                    let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome succeeded ({}) on attempt {attempt}/{max_attempts}.", resolved.quality_label)));
                }
                return Ok(resolved);
            }
            Err(err) => {
                let terminal = matches!(err, monochrome::ResolveError::NotFound(_) | monochrome::ResolveError::RateLimited(_) | monochrome::ResolveError::Disabled);
                last_err = err.clone();
                // step down to next lower quality immediately on NotFlac, or halfway through remaining attempts
                if matches!(err, monochrome::ResolveError::NotFlac) && tier_idx + 1 < tiers.len() {
                    let from = quality.label();
                    tier_idx += 1;
                    let to = tiers[tier_idx].label();
                    let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome {from} unavailable — stepping down to {to}…")));
                    continue;
                }
                if terminal {
                    let _ = outgoing.send(Reply::Toast(format!("{context_label}: {err} — falling back.")));
                    return Err(last_err);
                }
                if attempt < max_attempts {
                    if tier_idx + 1 < tiers.len() && attempt >= (max_attempts / 2).max(1) && (attempt % 2 == 0) {
                        let from = quality.label();
                        tier_idx += 1;
                        let to = tiers[tier_idx].label();
                        let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome {from} attempt {attempt}/{max_attempts} failed — trying {to}…")));
                    } else {
                        let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome {} attempt {attempt}/{max_attempts} failed ({err}) — retrying…", quality.label())));
                    }
                    tokio::time::sleep(Duration::from_millis((350 * attempt as u64).min(2500))).await;
                } else {
                    let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome failed {max_attempts} times ({err}) — falling back to YouTube Music.")));
                }
            }
        }
    }
    Err(last_err)
}

#[allow(clippy::too_many_arguments)]
async fn resolve_monochrome_exact_with_retries(
    http: &reqwest::Client,
    monochrome: &MonochromeClient,
    id: &str,
    title: &str,
    artist: &str,
    album: Option<String>,
    duration_ms: Option<i64>,
    preferred: monochrome::Quality,
    max_attempts: usize,
    outgoing: &mpsc::Sender<Reply>,
    context_label: &str,
) -> Result<monochrome::ResolvedStream, monochrome::ResolveError> {
    let tiers = preferred.cascade();
    let mut tier_idx = 0usize;
    let mut last_err = monochrome::ResolveError::Unavailable("Monochrome failed".into());
    for attempt in 1..=max_attempts {
        let quality = tiers[tier_idx];
        match resolve_monochrome_exact(http, monochrome, id, title, artist, album.clone(), duration_ms, quality).await {
            Ok(resolved) => return Ok(resolved),
            Err(err) => {
                let terminal = matches!(err, monochrome::ResolveError::NotFound(_) | monochrome::ResolveError::RateLimited(_) | monochrome::ResolveError::Disabled);
                last_err = err.clone();
                if matches!(err, monochrome::ResolveError::NotFlac) && tier_idx + 1 < tiers.len() {
                    let from = quality.label();
                    tier_idx += 1;
                    let to = tiers[tier_idx].label();
                    let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome {from} unavailable — stepping down to {to}…")));
                    continue;
                }
                if terminal {
                    return Err(last_err);
                }
                if attempt < max_attempts {
                    if tier_idx + 1 < tiers.len() && attempt >= (max_attempts / 2).max(1) && (attempt % 2 == 0) {
                        let from = quality.label();
                        tier_idx += 1;
                        let to = tiers[tier_idx].label();
                        let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome {from} attempt {attempt}/{max_attempts} failed — trying {to}…")));
                    } else {
                        let _ = outgoing.send(Reply::Toast(format!("{context_label}: Monochrome {} attempt {attempt}/{max_attempts} failed ({err}) — retrying…", quality.label())));
                    }
                    tokio::time::sleep(Duration::from_millis((350 * attempt as u64).min(2500))).await;
                }
            }
        }
    }
    Err(last_err)
}

fn monochrome_stream_info(resolved: &monochrome::ResolvedStream) -> StreamInfo {
    StreamInfo {
        url: resolved.url.clone(),
        proxy_url: String::new(),
        headers: resolved.headers.clone(),
        codec: resolved.codec.clone(),
        sample_rate: Some(resolved.sample_rate_hz as i64),
        bitrate: None,
        loudness_db: None,
        expires_at_unix: 0,
        is_hls: false,
        approx_duration: resolved.matched.duration_ms.map(|ms| ms as f64 / 1000.0),
        format_label: resolved.quality_label.clone(),
        content_length: None,
        mime_type: Some(resolved.mime.clone()),
        patched_init: None,
    }
}

fn monochrome_meta(song_id: &str, resolved: &monochrome::ResolvedStream) -> StreamMeta {
    StreamMeta {
        provider: resolved.source_label.clone(),
        codec: resolved.codec.clone(),
        mime: Some(resolved.mime.clone()),
        sample_rate: Some(resolved.sample_rate_hz as i64),
        bitrate: None,
        loudness_db: None,
        file_size: None,
        media_id: song_id.to_string(),
        device: None,
    }
}

fn start_monochrome_stream(innertube: &Arc<InnerTube>, song_id: &str, resolved: monochrome::ResolvedStream) -> Playable {
    let info = monochrome_stream_info(&resolved);
    let duration = info.approx_duration;
    let meta = monochrome_meta(song_id, &resolved);
    let buffer = StreamBuffer::new();
    tokio::spawn(download(innertube.clone(), song_id.to_string(), false, info, buffer.clone()));
    Playable { buffer, duration, loudness_db: None, meta }
}

fn module_stream_info(found: &modules::Found) -> StreamInfo {
    let codec = if found.format.is_empty() { "Stream".into() } else { found.format.to_uppercase() };
    StreamInfo {
        url: found.url.clone(),
        proxy_url: String::new(),
        headers: Default::default(),
        codec,
        sample_rate: None,
        bitrate: None,
        loudness_db: None,
        expires_at_unix: 0,
        is_hls: false,
        approx_duration: None,
        format_label: String::new(),
        content_length: None,
        mime_type: None,
        patched_init: None,
    }
}

#[allow(clippy::too_many_arguments)]
async fn save_download(innertube: &InnerTube, downloads: &Downloads, monochrome: &MonochromeClient, mods: &tokio::sync::RwLock<Vec<Module>>, outgoing: &mpsc::Sender<Reply>, song: &SongItem, generation: u64, high_quality: bool, wake: &Wake, lyrics: impl std::future::Future<Output = Option<Lyrics>>, cover: impl std::future::Future<Output = Option<Vec<u8>>>) -> Result<(), String> {
    let save_error = |_| "Couldn't save the downloaded audio.".to_string();
    let pending = downloads.pending(generation).map_err(save_error)?;
    let report = |bytes, total| {
        downloads.progress(&song.id, generation, bytes, total);
        wake();
    };
    let transfer_candidate = |info: StreamInfo, meta: StreamMeta, duration: Option<f64>| {
        let pending_audio = pending.audio();
        async move {
            let _ = std::fs::remove_file(&pending_audio);
            let mut file = FileTarget::new(std::fs::File::create(&pending_audio).map_err(save_error)?, &report);
            transfer_audio(innertube, &song.id, high_quality, info, &mut Transfer::File(&mut file)).await?;
            file.file.sync_all().map_err(save_error)?;
            let bytes = file.bytes;
            drop(file);
            crate::audio::verify_download(pending_audio)?;
            downloads.progress(&song.id, generation, bytes, Some(bytes));
            wake();
            Ok::<_, String>((meta, duration, bytes))
        }
    };
    let audio = async {
        // monochrome is primary for downloads: try highest quality first, cascading down (Lossless -> High -> Low) across configured attempts
        let dl_tiers = monochrome.download_quality().cascade();
        let dl_attempts = monochrome.download_attempts();
        if song.source.as_deref() == Some("monochrome") {
            let mono_id = song.id.strip_prefix("mono:").unwrap_or(&song.id);
            let artist = song.artist_names();
            let album = song.album.as_ref().map(|a| a.name.clone());
            let duration_ms = song.duration.map(|s| s * 1000);
            let mut tier_idx = 0usize;
            for attempt in 1..=dl_attempts {
                let dl_quality = dl_tiers[tier_idx];
                match resolve_monochrome_exact(&innertube.http, monochrome, mono_id, &song.title, &artist, album.clone(), duration_ms, dl_quality).await {
                    Ok(resolved) => {
                        let info = monochrome_stream_info(&resolved);
                        let duration = info.approx_duration.or_else(|| song.duration.map(|s| s as f64));
                        let meta = monochrome_meta(&song.id, &resolved);
                        match transfer_candidate(info, meta, duration).await {
                            Ok(done) => {
                                let _ = outgoing.send(Reply::Toast(format!("Downloaded {} from Monochrome: {}", resolved.quality_label, song.title)));
                                return Ok(done);
                            }
                            Err(err) => {
                                if attempt < dl_attempts {
                                    if tier_idx + 1 < dl_tiers.len() && attempt >= 4 && attempt % 2 == 0 {
                                        let from = dl_quality.label();
                                        tier_idx += 1;
                                        let to = dl_tiers[tier_idx].label();
                                        let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {from} attempt {attempt}/{dl_attempts} failed — trying {to}…")));
                                    } else {
                                        let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {} attempt {attempt}/{dl_attempts} failed ({err}) — retrying…", dl_quality.label())));
                                    }
                                    tokio::time::sleep(Duration::from_millis((400 * attempt as u64).min(2500))).await;
                                } else {
                                    return Err(format!("Monochrome download failed after {dl_attempts} attempts: {err}"));
                                }
                            }
                        }
                    }
                    Err(err) => {
                        if matches!(err, monochrome::ResolveError::NotFlac) && tier_idx + 1 < dl_tiers.len() {
                            let from = dl_quality.label();
                            tier_idx += 1;
                            let to = dl_tiers[tier_idx].label();
                            let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {from} unavailable — stepping down to {to}…")));
                            continue;
                        }
                        if matches!(err, monochrome::ResolveError::NotFound(_) | monochrome::ResolveError::Disabled) {
                            return Err(format!("Monochrome download failed: {err}"));
                        }
                        if attempt < dl_attempts {
                            if tier_idx + 1 < dl_tiers.len() && attempt >= 4 && attempt % 2 == 0 {
                                let from = dl_quality.label();
                                tier_idx += 1;
                                let to = dl_tiers[tier_idx].label();
                                let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {from} attempt {attempt}/{dl_attempts} failed — trying {to}…")));
                            } else {
                                let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {} attempt {attempt}/{dl_attempts} failed ({err}) — retrying…", dl_quality.label())));
                            }
                            tokio::time::sleep(Duration::from_millis((400 * attempt as u64).min(2500))).await;
                        } else {
                            return Err(format!("Monochrome download failed after {dl_attempts} attempts: {err}"));
                        }
                    }
                }
            }
            return Err("Monochrome download failed.".into());
        }
        if song.source.is_none() && monochrome.enabled() {
            let mut tier_idx = 0usize;
            for attempt in 1..=dl_attempts {
                let dl_quality = dl_tiers[tier_idx];
                match resolve_monochrome(&innertube.http, monochrome, &monochrome_query(song), dl_quality).await {
                    Ok(resolved) => {
                        let info = monochrome_stream_info(&resolved);
                        let duration = info.approx_duration.or_else(|| song.duration.map(|s| s as f64));
                        let meta = monochrome_meta(&song.id, &resolved);
                        match transfer_candidate(info, meta, duration).await {
                            Ok(done) => {
                                let _ = outgoing.send(Reply::Toast(format!("Downloaded {} from Monochrome: {}", resolved.quality_label, song.title)));
                                return Ok(done);
                            }
                            Err(err) => {
                                crate::diag::log(&format!("monochrome download transfer attempt {attempt}/{dl_attempts} failed for {}: {err}", song.id));
                                if attempt < dl_attempts {
                                    if tier_idx + 1 < dl_tiers.len() && attempt >= 4 && attempt % 2 == 0 {
                                        let from = dl_quality.label();
                                        tier_idx += 1;
                                        let to = dl_tiers[tier_idx].label();
                                        let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {from} attempt {attempt}/{dl_attempts} failed — trying {to}…")));
                                    } else {
                                        let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {} attempt {attempt}/{dl_attempts} failed — retrying…", dl_quality.label())));
                                    }
                                    tokio::time::sleep(Duration::from_millis((400 * attempt as u64).min(2500))).await;
                                } else {
                                    let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome failed {dl_attempts} times — falling back to YouTube Music.")));
                                }
                            }
                        }
                    }
                    Err(err) => {
                        crate::diag::log(&format!("monochrome download resolve attempt {attempt}/{dl_attempts} failed for {}: {err}", song.id));
                        if matches!(err, monochrome::ResolveError::NotFlac) && tier_idx + 1 < dl_tiers.len() {
                            let from = dl_quality.label();
                            tier_idx += 1;
                            let to = dl_tiers[tier_idx].label();
                            let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {from} unavailable — stepping down to {to}…")));
                            continue;
                        }
                        if matches!(err, monochrome::ResolveError::NotFound(_) | monochrome::ResolveError::RateLimited(_) | monochrome::ResolveError::Disabled) {
                            let _ = outgoing.send(Reply::Toast(format!("Download: {err} — falling back to YouTube Music.")));
                            break;
                        }
                        if attempt < dl_attempts {
                            if tier_idx + 1 < dl_tiers.len() && attempt >= 4 && attempt % 2 == 0 {
                                let from = dl_quality.label();
                                tier_idx += 1;
                                let to = dl_tiers[tier_idx].label();
                                let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {from} attempt {attempt}/{dl_attempts} failed — trying {to}…")));
                            } else {
                                let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome {} attempt {attempt}/{dl_attempts} failed ({err}) — retrying…", dl_quality.label())));
                            }
                            tokio::time::sleep(Duration::from_millis((400 * attempt as u64).min(2500))).await;
                        } else {
                            let _ = outgoing.send(Reply::Toast(format!("Download: Monochrome failed {dl_attempts} times ({err}) — falling back to YouTube Music.")));
                        }
                    }
                }
            }
        }
        if song.source.is_none() {
            let sources: Vec<Module> = mods.read().await.iter().filter(|m| m.enabled && m.plays_songs()).cloned().collect();
            for module in &sources {
                if let Ok(found) = modules::find_stream(&innertube.http, module, &track_of(song)).await {
                    let info = module_stream_info(&found);
                    let meta = StreamMeta {
                        provider: found.module.clone(),
                        codec: info.codec.clone(),
                        media_id: song.id.clone(),
                        ..StreamMeta::default()
                    };
                    if let Ok(done) = transfer_candidate(info, meta, song.duration.map(|s| s as f64)).await {
                        return Ok(done);
                    }
                    crate::diag::log(&format!("module {} download failed for {}, falling back", found.module, song.id));
                }
            }
        }
        let info = youtube_audio(innertube, &song.id, high_quality).await?;
        let meta = youtube_meta(&song.id, &info);
        let duration = info.approx_duration;
        transfer_candidate(info, meta, duration).await
    };
    let about_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<mochy_core::song_about::SongAbout>));
    let about_fut = {
        let slot = about_slot.clone();
        async move {
            mochy_core::song_about::load(innertube, song, move |info| {
                if let Ok(mut g) = slot.lock() {
                    *g = Some(info);
                }
            })
            .await;
            about_slot.lock().ok().and_then(|g| g.clone())
        }
    };
    let ((mut meta, duration, mut bytes), lyrics, cover, about) =
        tokio::try_join!(audio, async { Ok(lyrics.await) }, async { Ok(cover.await) }, async { Ok(about_fut.await) })?;
    if let Some(lyrics) = &lyrics {
        if let Err(error) = pending.write_lyrics(lyrics) {
            crate::diag::log(&format!("Couldn't save offline lyrics for {}: {error}", song.id));
        }
    }
    if let Some(cover) = &cover {
        if let Err(error) = pending.write_cover(cover) {
            crate::diag::log(&format!("Couldn't save offline cover for {}: {error}", song.id));
        }
    }
    if let Some(about) = &about {
        if let Err(error) = pending.write_about(about) {
            crate::diag::log(&format!("Couldn't save offline about metadata for {}: {error}", song.id));
        }
    }
    // give the downloaded audio the song's real name and extension (<title>.flac, <title>.m4a, ...) before tagging
    let audio_dest = pending.rename_with_ext(&song.title, meta.mime.as_deref(), Some(&meta.codec)).unwrap_or_else(|_| pending.audio());
    // embed all available metadata (title, artist, album, genre, date, credits, label, about, synced LRC lyrics, cover) into the audio file
    let synced_lyrics = lyrics.as_ref().map(|l| l.to_lrc());
    if let Err(error) = mochy_core::song_about::embed_audio_tags(
        &audio_dest,
        song,
        about.as_ref(),
        synced_lyrics.as_deref(),
        cover.as_deref(),
    ) {
        crate::diag::log(&format!("Skipping embedded tags for {}: {error}", song.id));
    } else if let Ok(stat) = std::fs::metadata(&audio_dest) {
        bytes = stat.len();
        meta.file_size = Some(bytes);
    }
    downloads.commit(song, generation, &pending, &meta, duration, bytes).map_err(save_error)
}

// the whole song a chunk at a time into the buffer the decoder reads from, a link that stops working is swapped for a fresh one and the download carries on from the same byte
async fn download(innertube: Arc<InnerTube>, song_id: String, high_quality: bool, info: StreamInfo, buffer: Arc<StreamBuffer>) {
    let ok = transfer_audio(&innertube, &song_id, high_quality, info, &mut Transfer::Stream(&buffer)).await.is_ok();
    buffer.finish(ok);
}

enum Transfer<'a, 'report> {
    Stream(&'a Arc<StreamBuffer>),
    File(&'a mut FileTarget<'report>),
}

impl Transfer<'_, '_> {
    fn unwanted(&self) -> bool {
        matches!(self, Self::Stream(buffer) if unwanted(buffer))
    }

    fn set_total(&mut self, total: u64) {
        match self {
            Self::Stream(buffer) => buffer.set_total(total),
            Self::File(file) => file.total = Some(total),
        }
    }

    fn push(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Stream(buffer) => {
                buffer.push(bytes);
                Ok(())
            }
            Self::File(file) => file.write(bytes),
        }
    }
}

async fn transfer_audio(innertube: &InnerTube, song_id: &str, high_quality: bool, mut info: StreamInfo, target: &mut Transfer<'_, '_>) -> Result<(), String> {
    let mut at = 0u64;
    let mut total: Option<u64> = None;
    let mut refreshes = 0;
    let mut stalls = 0;
    loop {
        if target.unwanted() {
            return Err("Download cancelled.".into());
        }
        // asked for each piece, so a song still downloading moves onto the new connections once playback starts fresh
        let http = innertube.play_http();
        let mut fetched = None;
        for attempt in 0..DOWNLOAD_TRIES {
            let mut request = http.get(&info.url).header("Range", format!("bytes={}-{}", at, at + DOWNLOAD_CHUNK - 1)).timeout(Duration::from_secs(20));
            for (k, v) in &info.headers {
                request = request.header(k, v);
            }
            match request.send().await.and_then(|r| r.error_for_status()) {
                Ok(r) => {
                    fetched = Some(r);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await,
            }
        }
        let Some(response) = fetched else {
            // the link probably ran out, so a fresh one for the same format picks up where this stopped, and a module's link has no expiry so youtube isn't asked about it
            if refreshes < MAX_REFRESHES && info.expires_at_unix > 0 {
                refreshes += 1;
                innertube.invalidate_stream(song_id).await;
                if let Ok(Ok(fresh)) = tokio::time::timeout(STREAM_TIMEOUT, innertube.stream(song_id, &mochy_core::youtube::wish::Wish { is_high: high_quality, ..Default::default() })).await {
                    if fresh.codec == info.codec {
                        info = fresh;
                        continue;
                    }
                }
            }
            return Err("Couldn't download this song. Check your connection and try again.".into());
        };
        let before = at;
        match take_answer(response, target, &mut at, &mut total).await {
            Taken::Finished => return Ok(()),
            Taken::Stop => return Err("The audio transfer stopped before it could be saved.".into()),
            Taken::WriteFailed => return Err("Couldn't write the downloaded audio to disk.".into()),
            Taken::More => {}
        }
        // a connection that keeps dropping without moving forward is given up on
        stalls = if at > before { 0 } else { stalls + 1 };
        if stalls > DOWNLOAD_TRIES {
            return Err("The audio download was interrupted.".into());
        }
    }
}

// nothing will ever read this song, the player let go of it or skipped past it
fn unwanted(buffer: &Arc<StreamBuffer>) -> bool {
    Arc::strong_count(buffer) == 1 || buffer.dropped()
}

// how one ranged answer went, the whole song is here, more is still to come, or the download has to stop
enum Taken {
    Finished,
    More,
    Stop,
    WriteFailed,
}

// pours one ranged answer into the buffer from where the download got to
async fn take_answer(mut response: reqwest::Response, target: &mut Transfer<'_, '_>, at: &mut u64, total: &mut Option<u64>) -> Taken {
    // the content range header says the whole size, and a plain 200 means the server sent everything at once
    let is_partial = response.status().as_u16() == 206;
    let range = response.headers().get("content-range").and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes ")).and_then(|v| v.split_once('/'))
        .and_then(|(range, total)| Some((range.split_once('-')?.0.parse::<u64>().ok()?, total.parse::<u64>().ok()?)));
    if matches!(target, Transfer::File(_)) && is_partial && !range.is_some_and(|(start, size)| start == *at && start < size) {
        return Taken::Stop;
    }
    let size = range.map(|(_, size)| size).or(if response.status().as_u16() == 200 { response.content_length() } else { None });
    match (*total, size) {
        (None, Some(t)) => {
            *total = Some(t);
            target.set_total(t);
        }
        // a fresh link to a different file would splice two songs together, so it's better to stop
        (Some(known), Some(t)) if known != t => return Taken::Stop,
        _ => {}
    }
    let mut cut = false;
    // a server that ignored the range sent the song from its start, so what's already here is skipped
    let mut skip = if response.status().as_u16() == 200 { *at as usize } else { 0 };
    loop {
        if target.unwanted() {
            return Taken::Stop;
        }
        match response.chunk().await {
            Ok(Some(bytes)) => {
                let fresh = &bytes[skip.min(bytes.len())..];
                skip -= skip.min(bytes.len());
                if matches!(target, Transfer::File(_)) && total.is_some_and(|size| *at + fresh.len() as u64 > size) {
                    return Taken::Stop;
                }
                if target.push(fresh).is_err() {
                    return Taken::WriteFailed;
                }
                *at += fresh.len() as u64;
            }
            Ok(None) => break,
            Err(_) => {
                cut = true;
                break;
            }
        }
    }
    if total.is_none_or(|t| *at >= t) && !cut {
        Taken::Finished
    } else {
        Taken::More
    }
}

// a phone's song a few megabytes at a time, and a dropped piece looks for the phone again and carries on from the same byte
async fn download_from_device(link: Arc<LinkHub>, device_id: String, path: String, mut url: String, buffer: Arc<StreamBuffer>) {
    let client = link.stream_client().clone();
    let mut at = 0u64;
    let mut total: Option<u64> = None;
    let mut misses = 0usize;
    loop {
        if unwanted(&buffer) {
            return buffer.finish(false);
        }
        let asked = client.get(&url).header("Range", format!("bytes={}-{}", at, at + LINK_CHUNK - 1)).timeout(Duration::from_secs(30)).send().await;
        let response = match asked {
            Ok(r) if r.status().is_success() => Some(r),
            // sharing switched off or the file gone, so asking again won't help
            Ok(r) if matches!(r.status().as_u16(), 403 | 404 | 416) => return buffer.finish(false),
            _ => None,
        };
        let before = at;
        if let Some(response) = response {
            match take_answer(response, &mut Transfer::Stream(&buffer), &mut at, &mut total).await {
                Taken::Finished => return buffer.finish(true),
                Taken::Stop | Taken::WriteFailed => return buffer.finish(false),
                Taken::More => {}
            }
        }
        misses = if at > before { 0 } else { misses + 1 };
        if misses > LINK_TRIES {
            return buffer.finish(false);
        }
        if misses > 0 {
            tokio::time::sleep(Duration::from_millis(500 * misses as u64)).await;
            // the phone may have moved to another address, or the wi-fi blinked, so it's said hello to again and the link signed fresh
            if let Some(fresh) = link.reach_file(&device_id, &path, misses >= 2).await {
                url = fresh;
            }
        }
    }
}

// a cover kept inside a song file on this computer or on a paired phone, none for a web url, and an empty answer when the file has no picture or the phone is away
// the song from the first of these sources that has it
async fn module_stream(innertube: &Arc<InnerTube>, library: &Library, outgoing: &mpsc::Sender<Reply>, sources: &[Module], song: &SongItem) -> Option<Playable> {
    let mut names = Names::default();
    for module in sources {
        let found = match names.find(innertube, module, song).await {
            Ok(found) => found,
            Err(reason) => {
                crate::diag::log(&format!("{} was skipped for {}, {reason}", module.name, song.id));
                continue;
            }
        };
        if library.get_settings().await.prefs.pointer("/advanced/showStreamSourceToast").and_then(Value::as_bool) == Some(true) {
            let _ = outgoing.send(Reply::Toast(format!("Playing from {}.", found.module)));
        }
        return Some(start_module_stream(innertube, &song.id, found));
    }
    None
}

// one source and nobody else
async fn play_from(innertube: &Arc<InnerTube>, monochrome: &Arc<MonochromeClient>, outgoing: &mpsc::Sender<Reply>, module: &Module, song: &SongItem, high_quality: bool) -> Result<Playable, String> {
    if module.id == modules::built_in::YOUTUBE_MUSIC {
        return start_stream(innertube, &song.id, high_quality).await;
    }
    if module.id == modules::built_in::MONOCHROME {
        let quality = match module.settings.iter().find(|s| s.key == "quality").map(|s| module.value(s)).as_deref() {
            Some("high") => monochrome::Quality::High,
            Some("low") => monochrome::Quality::Low,
            _ => monochrome.stream_quality(),
        };
        let resolved = resolve_monochrome_with_retries(
            &innertube.http,
            monochrome,
            &monochrome_query(song),
            quality,
            monochrome.stream_attempts(),
            outgoing,
            "Switching",
        )
        .await
        .map_err(|e| e.to_string())?;
        return Ok(start_monochrome_stream(innertube, &song.id, resolved));
    }
    let found = Names { any_length: true, ..Names::default() }.find(innertube, module, song).await?;
    Ok(start_module_stream(innertube, &song.id, found))
}

// a song's own name for when youtube translated it, asked for once and only after a source didn't know the translated one
#[derive(Default)]
struct Names {
    original: Option<Option<String>>,
    // a source somebody picked by hand may play the album's cut of a longer video, one the app picks has to be the same length
    any_length: bool,
}

impl Names {
    async fn find(&mut self, innertube: &InnerTube, module: &Module, song: &SongItem) -> Result<modules::Found, String> {
        let track = track_of(song);
        let reason = match modules::find_stream(&innertube.http, module, &track).await {
            Ok(found) => return Ok(found),
            Err(reason) => reason,
        };
        if self.original.is_none() {
            self.original = Some(mochy_core::youtube::titles::original(&innertube.http, &song.id).await);
        }
        let title = self.original.clone().flatten().unwrap_or_else(|| track.title.clone());
        if title == track.title && !self.any_length {
            return Err(reason);
        }
        let duration_secs = track.duration_secs.filter(|_| !self.any_length);
        modules::find_stream(&innertube.http, module, &modules::Track { title, duration_secs, ..track }).await
    }
}

async fn own_art(link: &LinkHub, local: &LocalMusic, downloads: &Downloads, url: &str) -> Option<Option<Vec<u8>>> {
    if let Some(picture) = crate::own_pictures::find(url) {
        return Some(picture);
    }
    if let Some(id) = url.strip_prefix("local-art:") {
        if let Some((bytes, _)) = local.art(id).await {
            return Some(Some(bytes));
        }
        let cover = downloads.track_dir(id).join("cover.jpg");
        if let Ok(bytes) = std::fs::read(cover) {
            if !bytes.is_empty() {
                return Some(Some(bytes));
            }
        }
        return Some(None);
    }
    if let Some(rest) = url.strip_prefix("link-playlist-art:") {
        let (device, pid) = rest.split_once(':')?;
        for ep in [format!("/playlist-cover/{pid}"), format!("/cover/playlist/{pid}")] {
            let Some(signed) = link.file_url(device, &ep).await else { return Some(None) };
            if let Some(answer) = link.stream_client().get(signed).timeout(IMAGE_TIMEOUT).send().await.ok().and_then(|r| r.error_for_status().ok()) {
                if let Ok(bytes) = answer.bytes().await {
                    if !bytes.is_empty() {
                        return Some(Some(bytes.to_vec()));
                    }
                }
            }
        }
        return Some(None);
    }
    let (device, song) = url.strip_prefix("link-art:")?.split_once(':')?;
    let Some(signed) = link.file_url(device, &format!("/cover/{song}")).await else { return Some(None) };
    let answer = link.stream_client().get(signed).timeout(IMAGE_TIMEOUT).send().await.ok().and_then(|r| r.error_for_status().ok());
    let Some(answer) = answer else { return Some(None) };
    Some(answer.bytes().await.ok().map(|b| b.to_vec()))
}

async fn download_cover(innertube: &InnerTube, url: &str, gate: &tokio::sync::Semaphore) -> Option<Vec<u8>> {
    const COVER_LIMIT: usize = 8 * 1024 * 1024;
    let _permit = gate.acquire().await.ok()?;
    let local = local_image_path(url);
    let bytes = if let Some(path) = local {
        tokio::task::spawn_blocking(move || {
            if std::fs::metadata(&path).ok()?.len() > COVER_LIMIT as u64 { return None; }
            std::fs::read(path).ok()
        }).await.ok()??
    } else {
        let sized = crate::images::sized_cover(url, 480);
        let mut response = innertube.http.get(sized).timeout(IMAGE_TIMEOUT).send().await.ok()?.error_for_status().ok()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if bytes.len() + chunk.len() > COVER_LIMIT { return None; }
            bytes.extend_from_slice(&chunk);
        }
        bytes
    };
    let trim = url.contains("i.ytimg.com/");
    tokio::task::spawn_blocking(move || {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        reader.limits(limits);
        let art = reader.decode().ok()?;
        let art = if trim { trim_letterbox(art) } else { art };
        let art = art.thumbnail(480, 480).to_rgb8();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&art).ok()?;
        Some(jpeg)
    }).await.ok()?
}

struct StagedVideo {
    tmp_path: PathBuf,
    file_name: String,
    info: mochy_core::youtube::models::VideoStreamInfo,
    bytes: u64,
}

fn commit_linked_video(downloads: &Downloads, song_id: &str, generation: u64, staged: StagedVideo) {
    let track_dir = downloads.track_dir(song_id);
    if std::fs::create_dir_all(&track_dir).is_err() {
        let _ = std::fs::remove_file(&staged.tmp_path);
        downloads.video_failed(song_id, generation, "Couldn't create video folder.".into());
        return;
    }
    let dest_path = track_dir.join(&staged.file_name);
    if std::fs::rename(&staged.tmp_path, &dest_path).is_err() {
        if std::fs::copy(&staged.tmp_path, &dest_path).is_err() {
            let _ = std::fs::remove_file(&staged.tmp_path);
            downloads.video_failed(song_id, generation, "Couldn't save video file.".into());
            return;
        }
        let _ = std::fs::remove_file(&staged.tmp_path);
    }
    let meta = serde_json::json!({
        "fileName": staged.file_name,
        "videoId": staged.info.video_id,
        "width": staged.info.width,
        "height": staged.info.height,
        "fps": staged.info.fps,
        "initStart": staged.info.init_range.map(|r| r.0),
        "initEnd": staged.info.init_range.map(|r| r.1),
        "indexStart": staged.info.index_range.map(|r| r.0),
        "indexEnd": staged.info.index_range.map(|r| r.1),
        "bytes": staged.bytes,
        "duration": staged.info.duration,
    });
    if let Ok(encoded) = serde_json::to_vec(&meta) {
        let _ = std::fs::write(track_dir.join("video.json"), encoded);
    }
    downloads.video_ready(song_id, generation, staged.file_name, staged.bytes, staged.info.width, staged.info.height);
}

async fn download_linked_video(
    innertube: &InnerTube,
    downloads: &Downloads,
    song: &SongItem,
    generation: u64,
    saved_link: Option<&str>,
    max_height: u32,
    year: Option<&str>,
    wake: &Wake,
) -> Option<StagedVideo> {
    downloads.video_progress(&song.id, generation, 0, None, None);
    wake();
    let vid = match saved_link.filter(|v| !v.is_empty() && *v != "none") {
        Some(v) => Some(v.to_string()),
        None => innertube.find_music_video_id(song).await,
    };
    let Some(vid) = vid else {
        downloads.video_failed(&song.id, generation, "No linked video found.".into());
        wake();
        return None;
    };
    // Fallback ladder from selected max quality down through highest available
    let tiers = [2160u32, 1440, 1080, 720, 480];
    let mut chosen = None;
    for tier in tiers {
        if tier > max_height {
            continue;
        }
        if let Ok(info) = mochy_core::youtube::flow_ladder::resolve_video_stream(innertube, &vid, tier).await {
            chosen = Some(info);
            break;
        }
    }
    let Some(info) = chosen else {
        downloads.video_failed(&song.id, generation, "Couldn't resolve a playable video stream.".into());
        wake();
        return None;
    };
    let height = (info.height > 0).then_some(info.height);
    downloads.video_progress(&song.id, generation, 0, info.content_length, height);
    wake();

    let file_name = downloads::video_file_name(song, year);
    let _ = std::fs::create_dir_all(downloads.root());
    let tmp_path = downloads.root().join(format!(".video-tmp-{}-{generation}.mp4.part", std::process::id()));
    let mut file = match std::fs::File::create(&tmp_path) {
        Ok(f) => f,
        Err(_) => {
            downloads.video_failed(&song.id, generation, "Couldn't create video file.".into());
            wake();
            return None;
        }
    };
    let total = info.content_length;
    let mut bytes = 0u64;
    let mut last_tick = std::time::Instant::now();
    use std::io::Write;
    const CHUNK_SIZE: u64 = 4 * 1024 * 1024;

    if let Some(expected_total) = total.filter(|&t| t > 0) {
        while bytes < expected_total {
            let end = (bytes + CHUNK_SIZE - 1).min(expected_total - 1);
            let range_hdr = format!("bytes={bytes}-{end}");
            let mut resp_opt = None;
            for _attempt in 0..3 {
                let mut req = innertube.http.get(&info.url).header("Range", &range_hdr);
                for (k, v) in &info.headers {
                    req = req.header(k, v);
                }
                if let Ok(r) = req.send().await.and_then(|r| r.error_for_status()) {
                    resp_opt = Some(r);
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            let Some(mut resp) = resp_opt else {
                let _ = std::fs::remove_file(&tmp_path);
                downloads.video_failed(&song.id, generation, "Video download failed.".into());
                wake();
                return None;
            };
            let mut chunk_bytes = 0u64;
            while let Ok(Some(chunk)) = resp.chunk().await {
                if file.write_all(&chunk).is_err() {
                    let _ = std::fs::remove_file(&tmp_path);
                    downloads.video_failed(&song.id, generation, "Couldn't write video file.".into());
                    wake();
                    return None;
                }
                chunk_bytes += chunk.len() as u64;
                bytes += chunk.len() as u64;
                if last_tick.elapsed() >= std::time::Duration::from_millis(150) {
                    downloads.video_progress(&song.id, generation, bytes, Some(expected_total), height);
                    wake();
                    last_tick = std::time::Instant::now();
                }
            }
            if chunk_bytes == 0 {
                let _ = std::fs::remove_file(&tmp_path);
                downloads.video_failed(&song.id, generation, "Video stream interrupted before completion.".into());
                wake();
                return None;
            }
        }
        if bytes < expected_total {
            let _ = std::fs::remove_file(&tmp_path);
            downloads.video_failed(&song.id, generation, "Video stream interrupted before completion.".into());
            wake();
            return None;
        }
    } else {
        let mut req = innertube.http.get(&info.url);
        for (k, v) in &info.headers {
            req = req.header(k, v);
        }
        let Ok(mut resp) = req.send().await.and_then(|r| r.error_for_status()) else {
            let _ = std::fs::remove_file(&tmp_path);
            downloads.video_failed(&song.id, generation, "Video download failed.".into());
            wake();
            return None;
        };
        let mut stream_total = resp.content_length();
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if file.write_all(&chunk).is_err() {
                        let _ = std::fs::remove_file(&tmp_path);
                        downloads.video_failed(&song.id, generation, "Couldn't write video file.".into());
                        wake();
                        return None;
                    }
                    bytes += chunk.len() as u64;
                    if stream_total.is_none() {
                        stream_total = resp.content_length();
                    }
                    if last_tick.elapsed() >= std::time::Duration::from_millis(150) {
                        downloads.video_progress(&song.id, generation, bytes, stream_total, height);
                        wake();
                        last_tick = std::time::Instant::now();
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp_path);
                    downloads.video_failed(&song.id, generation, "Video stream interrupted.".into());
                    wake();
                    return None;
                }
            }
        }
    }
    let _ = file.sync_all();
    drop(file);
    downloads.video_progress(&song.id, generation, bytes, Some(bytes), height);
    wake();
    Some(StagedVideo { tmp_path, file_name, info, bytes })
}

async fn download_song_cover(innertube: &InnerTube, song: &SongItem, gate: &tokio::sync::Semaphore) -> Option<Vec<u8>> {
    if !song.thumbnail.is_empty() {
        if let Some(cover) = download_cover(innertube, &song.thumbnail, gate).await {
            return Some(cover);
        }
    }
    download_cover(innertube, &format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", song.id), gate).await
}

async fn save_missing_covers(downloads: &Arc<Downloads>, innertube: &Arc<InnerTube>, library: &Arc<Library>, gate: &Arc<tokio::sync::Semaphore>, wake: &Wake) -> (usize, usize) {
    let mut jobs = tokio::task::JoinSet::new();
    for track in downloads.rows().into_iter().filter(|track| matches!(track.status, downloads::Status::Ready { .. }) && track.cover_file.is_none()) {
        let (downloads, innertube, gate, wake) = (downloads.clone(), innertube.clone(), gate.clone(), wake.clone());
        jobs.spawn(async move {
            let song = track.song;
            let Some(bytes) = download_song_cover(&innertube, &song, &gate).await else { return false };
            let saved = downloads.save_track_cover(&song, &bytes).is_ok();
            if saved { wake(); }
            saved
        });
    }
    for playlist in downloads.playlists().into_iter().filter(|playlist| playlist.cover_file.is_none()) {
        let (downloads, innertube, library, gate, wake) = (downloads.clone(), innertube.clone(), library.clone(), gate.clone(), wake.clone());
        jobs.spawn(async move {
            let cover = match playlist.cover {
                Some(cover) => Some(cover),
                None => load_collection(&innertube, &library, &CollectionId::Playlist(playlist.id.clone())).await.ok().and_then(|collection| collection.cover),
            };
            let Some(cover) = cover else { return false };
            let Some(bytes) = download_cover(&innertube, &cover, &gate).await else { return false };
            let saved = downloads.save_playlist_cover(&playlist.id, &bytes).is_ok();
            if saved { wake(); }
            saved
        });
    }
    let total = jobs.len();
    let mut saved = 0;
    while let Some(result) = jobs.join_next().await {
        saved += usize::from(matches!(result, Ok(true)));
    }
    (saved, total)
}

async fn fetch_image(innertube: &InnerTube, url: String, width: u32, height: u32, blur: f32, fit: bool) -> Option<Pixels> {
    if let Some(path) = local_image_path(&url) {
        return tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&path).ok()?;
            cover_pixels(&bytes, width, height, blur, false, fit)
        })
        .await
        .ok()?;
    }
    let is_ytimg = url.contains("i.ytimg.com/");
    let bytes = match fetch_bytes(innertube, &url).await {
        Some(bytes) => bytes,
        // not every video has a big still, so a missing one falls back to the small one that always exists
        None if url.contains("/maxresdefault.jpg") => fetch_bytes(innertube, &url.replace("/maxresdefault.jpg", "/hqdefault.jpg")).await?,
        None => return None,
    };
    tokio::task::spawn_blocking(move || cover_pixels(&bytes, width, height, blur, is_ytimg && !fit, fit)).await.ok()?
}

// recognizes picked cover files on disk (plain paths or file uris) without touching network urls
fn local_image_path(url: &str) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") {
        return None;
    }
    if let Some(rest) = url.strip_prefix("file://") {
        return (!rest.is_empty()).then(|| PathBuf::from(rest));
    }
    let path = Path::new(url);
    path.is_absolute().then(|| path.to_path_buf())
}

// a cover that never answers would sit loading forever, so past the timeout it's given up on like any failed one
async fn fetch_bytes(innertube: &InnerTube, url: &str) -> Option<Vec<u8>> {
    let response = innertube.http.get(url).timeout(IMAGE_TIMEOUT).send().await.ok()?.error_for_status().ok()?;
    Some(response.bytes().await.ok()?.to_vec())
}

// decoded, cropped to fill covers or aspect fitted for transparent wordmarks, analysed and premultiplied off the main thread
fn cover_pixels(bytes: &[u8], width: u32, height: u32, blur: f32, trim: bool, fit: bool) -> Option<Pixels> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let decoded = match crate::own_pictures::drawn(bytes, width.max(height)) {
        Some(drawing) => drawing,
        None => reader.decode().ok()?,
    };
    let image = if trim { trim_letterbox(decoded) } else { decoded };
    let (tw, th) = (width.max(1), height.max(1));
    let mut filled = if !fit && image.width() == tw && image.height() == th {
        image.into_rgba8()
    } else if fit {
        if image.width() == tw && image.height() == th {
            image.into_rgba8()
        } else {
            image.resize(tw, th, image::imageops::FilterType::Lanczos3).into_rgba8()
        }
    } else {
        image.resize_to_fill(tw, th, image::imageops::FilterType::CatmullRom).into_rgba8()
    };
    if blur > 0.0 {
        filled = image::imageops::blur(&filled, blur);
    }
    let (w, h) = (filled.width(), filled.height());
    let mut rgba = filled.into_raw();
    let sharp = blur <= 0.0;
    let grid = if fit { Vec::new() } else { crate::images::compute_grid(w, h, &rgba) };
    let glare = (sharp && !fit).then(|| crate::images::compute_glare(w, h, &rgba));
    let theme = (sharp && !fit && w == h).then(|| crate::images::compute_theme_rgb(w, h, &rgba));
    // premultiply in place on this worker thread so the main thread only calls write_texture
    for p in rgba.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            p[0] = ((p[0] as u32 * a + 127) / 255) as u8;
            p[1] = ((p[1] as u32 * a + 127) / 255) as u8;
            p[2] = ((p[2] as u32 * a + 127) / 255) as u8;
        }
    }
    Some(Pixels { width: w, height: h, rgba, grid, glare, theme })
}

// video stills come 4 by 3 with black bars over and under the picture, cut off so a crop never shows them
fn trim_letterbox(image: image::DynamicImage) -> image::DynamicImage {
    let gray = image.to_luma8();
    let (w, h) = gray.dimensions();
    let dark = |y: u32| (0..w).step_by(4).all(|x| gray.get_pixel(x, y)[0] < 20);
    let top = (0..h / 4).take_while(|&y| dark(y)).count() as u32;
    let bottom = (0..h / 4).take_while(|&y| dark(h - 1 - y)).count() as u32;
    // both bars or neither, so a cover that's simply dark along one edge keeps it
    if top < 4 || bottom < 4 {
        return image;
    }
    image.crop_imm(0, top, w, h - top - bottom)
}

fn is_explicit_item(item: &YTItem) -> bool {
    match item {
        YTItem::Song(s) => s.explicit,
        YTItem::Album(a) => a.explicit,
        _ => false,
    }
}

fn strip_explicit(items: Vec<YTItem>, hide: bool) -> Vec<YTItem> {
    if !hide {
        return items;
    }
    items.into_iter().filter(|i| !is_explicit_item(i)).collect()
}

// picks up to 2 unique non-empty cover URLs from a mood category, prioritising playlists and songs first
fn pick_mood_covers(items: &[YTItem]) -> Vec<String> {
    fn push_unique(out: &mut Vec<String>, url: Option<&str>) {
        if out.len() >= 2 {
            return;
        }
        if let Some(u) = url.map(str::trim).filter(|s| !s.is_empty()) {
            if !out.iter().any(|existing| existing == u) {
                out.push(u.to_string());
            }
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(2);
    for item in items {
        if matches!(item, YTItem::Playlist(_) | YTItem::Song(_)) {
            push_unique(&mut out, item.thumbnail());
        }
        if out.len() >= 2 {
            return out;
        }
    }
    for item in items {
        if !matches!(item, YTItem::Playlist(_) | YTItem::Song(_)) {
            push_unique(&mut out, item.thumbnail());
        }
        if out.len() >= 2 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires the four Android ZIPs in MOCHY_THEME_FIXTURES and a writable MOCHY_THEME_TEST_DIR"]
    fn install_android_theme_archives() {
        let fixtures = std::path::PathBuf::from(std::env::var_os("MOCHY_THEME_FIXTURES").expect("Android module fixture folder"));
        let output = std::path::PathBuf::from(std::env::var_os("MOCHY_THEME_TEST_DIR").expect("theme test profiles"));
        for (zip, id, shader_count, family, page_count) in [
            ("hiyuki-theme-v2_25_0.zip", "hiyuki-test", 0, None, 0),
            ("Kanso v1.3.2.zip", "kanso", 3, Some("Montserrat"), 1),
            ("mahiru-ui.zip", "com.mahiru.music", 4, Some("Lora"), 2),
            ("spotify-style-v4_4_mochyymodule.zip", "spotify-style", 0, None, 0),
        ] {
            let root = output.join(id).join("Mochy");
            let fresh = mochy_core::modules::install_file(&root, &fixtures.join(zip))
                .unwrap_or_else(|error| panic!("{zip}: {error}"));
            let [module] = fresh.as_slice() else { panic!("{zip}: more than one module") };
            assert!(module.theme.is_some(), "{zip}");
            assert_eq!(module.theme_shaders().len(), shader_count, "{zip}");
            let mut modules = mochy_core::modules::load(&root);
            crate::module_store::add(&root, &mut modules, fresh)
                .unwrap_or_else(|error| panic!("{zip}: {error}"));
            let persisted = mochy_core::modules::load(&root);
            assert_eq!(persisted.iter().filter(|module| module.enabled && module.is_look()).count(), 1);
            assert_eq!(persisted.last().unwrap().id, format!("zip.{id}"));
            let module = persisted.last().unwrap();
            let theme = module.theme.as_ref().unwrap();
            assert_eq!(theme["pages"].as_array().map_or(0, Vec::len), page_count);
            if let Some(expected) = family {
                let fonts = ["regular", "bold"].map(|key| module.theme_asset(theme["font"][key].as_str().unwrap()).unwrap());
                let mut text = crate::gfx::TextSystem::new();
                let style = crate::theme::font(20.0, crate::gfx::Color::WHITE);
                let sample = "Golden Hour · Live Player Preview";
                let regular = text.measure(sample, &style).0;
                text.set_module_fonts(&fonts, true);
                assert_eq!(text.module_family(), Some(expected));
                assert_ne!(regular, text.measure(sample, &style).0);
                text.set_module_fonts(&[], false);
                assert_eq!(regular, text.measure(sample, &style).0);
            }
            println!("{zip}: imported and reopened ({shader_count} effects, {page_count} pages, font {family:?})");
        }
    }

    use super::*;

    fn download_fixture() -> (PathBuf, Downloads, SongItem) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "mochy-offline-test-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let downloads = Downloads::new(&path);
        let song = serde_json::from_value(json!({
            "id": "offline_001", "title": "Offline test", "artists": [], "thumbnail": ""
        })).unwrap();
        (path, downloads, song)
    }

    #[test]
    fn imported_lyrics_keep_timing_and_survive_restart_without_the_original_file() {
        let (profile, downloads, song) = download_fixture();
        std::fs::create_dir_all(&profile).unwrap();
        let lrc = profile.join("song.LRC");
        let sample = "[ti:Test song]\r\n[offset:100]\r\n[00:01.20]日本語のテスト\r\n[00:03.40]次の行";
        let bytes: Vec<_> = [0xff, 0xfe].into_iter().chain(sample.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(&lrc, bytes).unwrap();
        let lyrics = read_manual_lyrics(&lrc).unwrap();
        assert!(lyrics.is_synced);
        assert_eq!(lyrics.lines.iter().find(|line| !line.text.is_empty()).unwrap().text, "日本語のテスト");
        assert!((lyrics.lines.iter().find(|line| !line.text.is_empty()).unwrap().time - 1.1).abs() < 0.002);
        downloads.save_manual_lyrics(&song, lyrics.clone()).unwrap();
        std::fs::remove_file(&lrc).unwrap();
        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        let mut offline = song.clone();
        offline.source = Some(downloads::SOURCE.into());
        let restored = reopened.manual_lyrics(&offline).unwrap();
        assert_eq!(restored.sync, lyrics.sync);
        assert_eq!(restored.lines.len(), lyrics.lines.len());
        for (saved, original) in restored.lines.iter().zip(&lyrics.lines) {
            assert_eq!(saved.text, original.text);
            assert!((saved.time - original.time).abs() < 1e-6);
        }
        let txt = profile.join("song.txt");
        std::fs::write(&txt, "\u{feff}日本語のテスト\r\n次の行").unwrap();
        let plain = read_manual_lyrics(&txt).unwrap();
        assert!(!plain.is_synced);
        assert_eq!(plain.lines.len(), 2);
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn translated_captions_reopen_by_language_without_replacing_the_original() {
        use mochy_core::lyrics::parser::LyricsParser;
        let (profile, downloads, song) = download_fixture();
        let original = LyricsParser::parse("[00:02.000]Original", LyricsProvider::Module).unwrap();
        let spanish = LyricsParser::parse("[00:02.000]Traducción", LyricsProvider::YouTubeCaptions).unwrap();
        downloads.save_manual_lyrics(&song, original).unwrap();
        downloads.cache_translation(&song.id, "es", &spanish).unwrap();
        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        let translated = reopened.translated_lyrics(&song.id, "es").unwrap();
        assert!(translated.is_synced);
        assert!(translated.lines.iter().any(|line| line.text == "Traducción" && line.time == 2.0));
        assert!(reopened.translated_lyrics(&song.id, "ja").is_none());
        assert!(reopened.manual_lyrics(&song).unwrap().lines.iter().any(|line| line.text == "Original"));
        assert!(downloads.cache_translation(&song.id, "../escape", &spanish).is_err());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[tokio::test]
    async fn offline_download_reopens_and_decodes_after_the_server_stops() {
        use std::io::{Read, Write};
        let (profile, downloads, song) = download_fixture();
        let (generation, _cancel) = downloads.begin(song.clone()).unwrap();
        let pending = downloads.pending(generation).unwrap();
        let sample_count = 9_600u32;
        let sample_bytes = sample_count * 2;
        let mut wave = Vec::new();
        wave.extend(b"RIFF");
        wave.extend((36 + sample_bytes).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16u32.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(48_000u32.to_le_bytes());
        wave.extend(96_000u32.to_le_bytes());
        wave.extend(2u16.to_le_bytes());
        wave.extend(16u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(sample_bytes.to_le_bytes());
        for index in 0..sample_count {
            let phase = (index % 109) as i16 - 54;
            wave.extend((phase * 140).to_le_bytes());
        }
        let total = wave.len() as u64;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let served = wave.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                socket.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n", total - 1).unwrap();
            socket.write_all(&served).unwrap();
        });
        let report = |bytes, total| downloads.progress(&song.id, generation, bytes, total);
        let mut file = FileTarget::new(std::fs::File::create(pending.audio()).unwrap(), &report);
        let response = reqwest::Client::builder().no_proxy().build().unwrap().get(url).send().await.unwrap();
        let (mut position, mut size) = (0, None);
        assert!(matches!(take_answer(response, &mut Transfer::File(&mut file), &mut position, &mut size).await, Taken::Finished));
        server.join().unwrap();
        assert_eq!((file.bytes, position, size), (total, total, Some(total)));
        drop(file);
        crate::audio::verify_download(pending.audio()).unwrap();
        let lyrics = mochy_core::lyrics::parser::LyricsParser::parse(
            "[00:00.00]First test line\n[00:00.10]Second test line", LyricsProvider::LrcLib,
        ).unwrap();
        downloads.commit(&song, generation, &pending, &StreamMeta::default(), Some(0.2), total).unwrap();
        assert!(downloads.ready_without_lyrics(&song));
        assert!(downloads.save_lyrics(&song, &lyrics, true).unwrap());
        assert!(!downloads.save_lyrics(&song, &lyrics, true).unwrap());
        let mut cover = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut cover).encode_image(&image::RgbImage::new(2, 2)).unwrap();
        downloads.save_track_cover(&song, &cover).unwrap();
        assert_eq!(std::fs::read(profile.join("Downloads").join(&song.id).join("audio")).unwrap(), wave);
        drop(downloads);

        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        let playable = reopened.playable(&song).unwrap();
        assert_eq!(playable.buffer.len(), total);
        assert_eq!(playable.duration, Some(0.2));
        let offline = downloads::offline_song(&reopened.rows()[0]).unwrap();
        assert_eq!(reopened.lyrics(&offline), Some(lyrics));
        assert_eq!(offline.thumbnail, song.thumbnail);
        assert_eq!(std::fs::read(reopened.song_cover(&offline)).unwrap(), cover);
        crate::audio::verify_download(profile.join("Downloads").join(&song.id).join("audio")).unwrap();
        // A late cancel cannot delete a completed download.
        reopened.cancel_or_delete(&song.id, true).unwrap();
        assert!(reopened.playable(&song).is_some());
        reopened.cancel_or_delete(&song.id, false).unwrap();
        reopened.load_saved();
        assert!(reopened.rows().is_empty());
        assert!(reopened.playable(&song).is_none());
        assert!(reopened.lyrics(&song).is_none());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn offline_playlist_order_survives_reopening_and_updates() {
        let (profile, downloads, first) = download_fixture();
        let mut second = first.clone();
        second.id = "offline_002".into();
        let playlist = DownloadPlaylist { id: "VLtest".into(), title: "Offline list".into(), songs: vec![second, first.clone(), first], cover: None, cover_file: None };
        downloads.update_playlist("VLtest", Some(playlist.clone())).unwrap();
        let cover = b"test cover bytes";
        downloads.save_playlist_cover("VLtest", cover).unwrap();

        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        assert_eq!(reopened.playlists()[0].songs.iter().map(|song| song.id.as_str()).collect::<Vec<_>>(),
            ["offline_002", "offline_001", "offline_001"]);
        let path = reopened.playlists()[0].cover_file.clone().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), cover);
        reopened.update_playlist("VLtest", Some(DownloadPlaylist { title: "Updated".into(), ..playlist })).unwrap();
        reopened.load_saved();
        assert_eq!(reopened.playlists()[0].title, "Updated");
        reopened.update_playlist("VLtest", None).unwrap();
        reopened.load_saved();
        assert!(reopened.playlists().is_empty());
        assert!(!std::path::Path::new(&path).exists());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[tokio::test]
    async fn offline_download_cancel_removes_partial_data_without_affecting_a_retry() {
        let (profile, downloads, song) = download_fixture();
        let (old, cancelled) = downloads.begin(song.clone()).unwrap();
        assert!(downloads.begin(song.clone()).is_none());
        let pending = downloads.pending(old).unwrap();
        let audio = pending.audio();
        std::fs::write(&audio, b"partial file").unwrap();
        downloads.progress(&song.id, old, 12, Some(100));
        assert!(matches!(downloads.rows()[0].status, downloads::Status::Downloading { bytes: 12, total: Some(100), .. }));
        downloads.cancel_or_delete(&song.id, true).unwrap();
        cancelled.await.unwrap();
        drop(pending);
        assert!(!audio.exists());
        let (retry, _cancel) = downloads.begin(song.clone()).unwrap();
        assert_ne!(retry, old);
        downloads.fail(&song.id, old, "obsolete failure".into());
        assert!(matches!(downloads.rows()[0].status, downloads::Status::Downloading { bytes: 0, .. }));
        assert!(downloads.playable(&song).is_none());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn local_image_paths_stay_separate_from_urls() {
        let abs = std::env::temp_dir().join("cover.jpg");
        assert_eq!(local_image_path("https://example.com/a.jpg"), None);
        assert_eq!(local_image_path("http://example.com/a.jpg"), None);
        assert_eq!(local_image_path("gt"), None);
        assert_eq!(local_image_path(abs.to_str().unwrap()), Some(abs));
        assert_eq!(local_image_path("file:///tmp/cover.jpg"), Some(PathBuf::from("/tmp/cover.jpg")));
    }

    #[test]
    fn picked_cover_crops_to_720_square() {
        let dir = std::env::temp_dir().join(format!("mochy-cover-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("wide.png");
        let img = image::RgbImage::from_pixel(400, 200, image::Rgb([180, 60, 120]));
        img.save(&src).unwrap();

        let saved = save_picked_cover(&dir.join("playlist_covers"), "pl.1", &src).unwrap();
        let bytes = std::fs::read(&saved).unwrap();
        let out = image::load_from_memory(&bytes).unwrap();
        assert_eq!((out.width(), out.height()), (720, 720));

        let px = cover_pixels(&bytes, 160, 160, 0.0, false, false).unwrap();
        assert_eq!((px.width, px.height), (160, 160));
        let fit_px = cover_pixels(&bytes, 160, 160, 0.0, false, true).unwrap();
        assert_eq!((fit_px.width, fit_px.height), (160, 160));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stream_error_messages_distinguish_network_from_youtube() {
        assert_eq!(
            classify_stream_error("VISIONOS: Network error: error sending request"),
            "Couldn't reach YouTube. Check your connection and try again."
        );
        assert_eq!(
            classify_stream_error("VISIONOS: LOGIN_REQUIRED"),
            "YouTube wants you signed in to play this one, so it was skipped."
        );
        assert_eq!(
            classify_stream_error("VISIONOS: only serves the start of the song"),
            "YouTube wouldn't hand over this song. Try again in a moment."
        );
    }

    #[test]
    fn pick_mood_covers_prioritizes_playlists_and_songs_with_dedupe() {
        use mochy_core::youtube::models::{AlbumItem, PlaylistItem};
        let album = YTItem::Album(AlbumItem {
            browse_id: "a1".into(),
            playlist_id: None,
            title: "Album".into(),
            artists: vec![],
            year: None,
            thumbnail: "https://example.com/album.jpg".into(),
            explicit: false,
        });
        let empty_pl = YTItem::Playlist(PlaylistItem {
            id: "p0".into(),
            title: "Empty".into(),
            author: None,
            song_count_text: None,
            thumbnail: Some("   ".into()),
        });
        let song1 = YTItem::Song(SongItem {
            id: "s1".into(),
            title: "Song 1".into(),
            artists: vec![],
            album: None,
            duration: None,
            thumbnail: "https://example.com/1.jpg".into(),
            explicit: false,
            music_video_type: None,
            source: None,
        });
        let dup_pl = YTItem::Playlist(PlaylistItem {
            id: "p1".into(),
            title: "Dup".into(),
            author: None,
            song_count_text: None,
            thumbnail: Some("https://example.com/1.jpg".into()),
        });
        let pl2 = YTItem::Playlist(PlaylistItem {
            id: "p2".into(),
            title: "Playlist 2".into(),
            author: None,
            song_count_text: None,
            thumbnail: Some("https://example.com/2.jpg".into()),
        });
        let picks = pick_mood_covers(&[album.clone(), empty_pl, song1, dup_pl, pl2]);
        assert_eq!(picks, vec!["https://example.com/1.jpg", "https://example.com/2.jpg"]);

        let fallback = pick_mood_covers(&[album]);
        assert_eq!(fallback, vec!["https://example.com/album.jpg"]);
    }
}
