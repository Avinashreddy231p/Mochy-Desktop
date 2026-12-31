use crate::audio::stream::StreamBuffer;
use crate::backend::{Playable, StreamMeta};
use mochy_core::lyrics::models::Lyrics;
use mochy_core::youtube::models::SongItem;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::oneshot;

pub(crate) const SOURCE: &str = "download";

#[derive(Clone)]
pub(crate) enum Status {
    Downloading { bytes: u64, total: Option<u64>, speed_bps: f64 },
    Ready { bytes: u64 },
    Failed(String),
}

#[derive(Clone)]
pub(crate) enum VideoStatus {
    None,
    Downloading { bytes: u64, total: Option<u64>, speed_bps: f64, height: Option<u32> },
    Ready { bytes: u64, file_name: String, width: u32, height: u32 },
    Failed(String),
}

#[derive(Clone)]
pub(crate) struct Download {
    pub song: SongItem,
    pub status: Status,
    pub video_status: VideoStatus,
    pub has_lyrics: bool,
    pub has_about: bool,
    pub cover_file: Option<String>,
    pub codec: Option<String>,
    pub bitrate: Option<i64>,
    pub sample_rate: Option<i64>,
    pub duration: Option<f64>,
    pub downloaded_at: Option<u64>,
}

impl Download {
    pub fn file_bytes(&self) -> u64 {
        match self.status {
            Status::Ready { bytes } => bytes,
            Status::Downloading { bytes, .. } => bytes,
            Status::Failed(_) => 0,
        }
    }

    pub fn quality_label(&self) -> Option<String> {
        format_quality(self.codec.as_deref(), self.bitrate, self.sample_rate)
    }
}

pub(crate) fn format_quality(codec: Option<&str>, bitrate: Option<i64>, sample_rate: Option<i64>) -> Option<String> {
    let raw = codec.map(str::trim).unwrap_or("").to_ascii_lowercase();
    let label = if raw.contains("flac") {
        "FLAC".to_string()
    } else if raw.contains("opus") {
        "OPUS".to_string()
    } else if raw.contains("mp4a") || raw.contains("aac") {
        "AAC".to_string()
    } else if raw.contains("mp3") || raw.contains("mpeg") {
        "MP3".to_string()
    } else if raw.contains("vorbis") || raw.contains("ogg") {
        "OGG".to_string()
    } else if raw.contains("wav") || raw.contains("pcm") {
        "WAV".to_string()
    } else if !raw.is_empty() {
        raw.to_ascii_uppercase()
    } else {
        return None;
    };
    if label == "FLAC" {
        if let Some(sr) = sample_rate.filter(|&sr| sr > 48_000) {
            return Some(format!("FLAC {}kHz", sr / 1000));
        }
        return Some(label);
    }
    if let Some(br) = bitrate.filter(|&br| br > 0) {
        let kbps = if br > 10_000 { br / 1000 } else { br };
        if kbps > 0 {
            return Some(format!("{label} {kbps}k"));
        }
    }
    Some(label)
}

#[derive(Clone)]
pub(crate) struct DownloadPlaylist {
    pub id: String,
    pub title: String,
    pub songs: Vec<SongItem>,
    pub cover: Option<String>,
    pub cover_file: Option<String>,
}

struct Entry {
    row: Download,
    generation: u64,
    cancel: Option<oneshot::Sender<()>>,
    last_bytes: u64,
    last_tick: Instant,
    last_video_bytes: u64,
    last_video_tick: Instant,
}

pub(crate) struct Downloads {
    profile: PathBuf,
    root: RwLock<PathBuf>,
    entries: Mutex<BTreeMap<String, Entry>>,
    playlists: Mutex<Vec<DownloadPlaylist>>,
    manual_lyrics: Mutex<BTreeMap<String, Lyrics>>,
    serial: AtomicU64,
}

pub(crate) fn supported(song: &SongItem) -> bool {
    (song.source.is_none() && video_id(&song.id)) || (song.source.as_deref() == Some("monochrome") && safe_download_id(&song.id))
}

fn safe_download_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
}

pub(crate) fn original_song(mut song: SongItem) -> SongItem {
    if song.source.as_deref() == Some(SOURCE) {
        song.source = None;
    }
    song
}

fn dir_name(id: &str) -> String {
    id.replace(':', "~")
}

fn video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

impl Downloads {
    pub fn default_root(profile: &Path) -> PathBuf {
        profile.join("Downloads")
    }

    pub fn new(profile: &Path) -> Self {
        Self {
            profile: profile.to_path_buf(),
            root: RwLock::new(Self::default_root(profile)),
            entries: Mutex::new(BTreeMap::new()),
            playlists: Mutex::new(Vec::new()),
            manual_lyrics: Mutex::new(BTreeMap::new()),
            serial: AtomicU64::new(1),
        }
    }

    pub fn root(&self) -> PathBuf {
        self.root.read().unwrap().clone()
    }

    pub fn track_dir(&self, id: &str) -> PathBuf {
        self.root().join(dir_name(id))
    }

    pub fn audio_path(&self, id: &str) -> PathBuf {
        let dir = self.track_dir(id);
        let meta = fs::read(dir.join("track.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        audio_file(&dir, meta.as_ref())
    }

    pub fn set_root(&self, new_root: Option<PathBuf>) {
        let target = new_root.unwrap_or_else(|| Self::default_root(&self.profile));
        *self.root.write().unwrap() = target;
    }

    pub fn failed_songs(&self) -> Vec<SongItem> {
        self.entries.lock().unwrap().values()
            .filter(|e| matches!(e.row.status, Status::Failed(_)))
            .map(|e| e.row.song.clone())
            .collect()
    }

    pub fn active_ids(&self) -> Vec<String> {
        self.entries.lock().unwrap().iter()
            .filter(|(_, e)| matches!(e.row.status, Status::Downloading { .. }))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn ready_ids(&self) -> std::collections::HashSet<String> {
        self.entries.lock().unwrap().iter()
            .filter(|(_, e)| matches!(e.row.status, Status::Ready { .. }))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn load_saved(&self) {
        let root = self.root();
        *self.manual_lyrics.lock().unwrap() = fs::read(self.manual_lyrics_path()).ok()
            .and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let mut entries = BTreeMap::new();
        for dir in fs::read_dir(&root).into_iter().flatten().flatten() {
            if !dir.file_type().is_ok_and(|ty| ty.is_dir()) {
                continue;
            }
            let name = dir.file_name();
            let name = name.to_string_lossy();
            if let Some((pid, serial)) = name.strip_prefix(".pending-").and_then(|part| part.split_once('-')) {
                if pid.parse::<u32>().is_ok() && serial.parse::<u64>().is_ok()
                    && dir.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(86_400)) {
                    let _ = fs::remove_dir_all(dir.path());
                }
                continue;
            }
            if !video_id(&name) && !name.starts_with("mono~") {
                continue;
            }
            let path = dir.path();
            let Ok(data) = fs::read(path.join("track.json")) else { continue };
            let Ok(meta) = serde_json::from_slice::<serde_json::Value>(&data) else { continue };
            let Ok(song) = serde_json::from_value::<SongItem>(meta["song"].clone()) else { continue };
            let audio_path = audio_file(&path, Some(&meta));
            let Ok(file) = fs::metadata(&audio_path) else { continue };
            let bytes = file.len();
            if dir_name(&song.id) == name && file.is_file() && bytes > 0 && meta["bytes"].as_u64() == Some(bytes) {
                let has_lyrics = read_lyrics(&path).is_some();
                let has_about = path.join("about.json").is_file();
                let cover_file = saved_cover(path.join("cover.jpg"));
                let video_status = load_video_status(&path);
                let downloaded_at = meta["downloadedAt"].as_u64().or_else(|| {
                    file.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64)
                });
                entries.insert(song.id.clone(), Entry {
                    row: Download {
                        song,
                        status: Status::Ready { bytes },
                        video_status,
                        has_lyrics,
                        has_about,
                        cover_file,
                        codec: meta["codec"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
                        bitrate: meta["bitrate"].as_i64(),
                        sample_rate: meta["sampleRate"].as_i64(),
                        duration: meta["duration"].as_f64(),
                        downloaded_at,
                    },
                    generation: 0,
                    cancel: None,
                    last_bytes: bytes,
                    last_tick: Instant::now(),
                    last_video_bytes: 0,
                    last_video_tick: Instant::now(),
                });
            }
        }
        *self.entries.lock().unwrap() = entries;
        let playlists = fs::read(root.join("playlists.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).ok())
            .unwrap_or_default().into_iter().filter_map(|value| {
                let id = value["id"].as_str()?.to_owned();
                let cover_file = playlist_cover_name(&id).and_then(|name| saved_cover(root.join(name)));
                Some(DownloadPlaylist {
                    id, cover_file,
                    title: value["title"].as_str()?.to_owned(),
                    songs: serde_json::from_value(value["songs"].clone()).ok()?,
                    cover: value["cover"].as_str().map(str::to_owned),
                })
            }).collect();
        *self.playlists.lock().unwrap() = playlists;
    }

    pub fn rows(&self) -> Vec<Download> {
        let manual = self.manual_lyrics.lock().unwrap();
        let entries = self.entries.lock().unwrap();
        entries.values().map(|entry| {
            let mut row = entry.row.clone();
            row.has_lyrics |= manual.contains_key(&lyric_key(&row.song));
            row
        }).collect()
    }

    fn manual_lyrics_path(&self) -> PathBuf {
        self.profile.join("ManualLyrics.json")
    }

    pub fn manual_lyrics(&self, song: &SongItem) -> Option<Lyrics> {
        self.manual_lyrics.lock().unwrap().get(&lyric_key(song)).cloned()
    }

    pub fn save_manual_lyrics(&self, song: &SongItem, lyrics: Lyrics) -> io::Result<()> {
        let mut current = self.manual_lyrics.lock().unwrap();
        let mut updated = current.clone();
        updated.insert(lyric_key(song), lyrics);
        self.write_index(&self.manual_lyrics_path(), &serde_json::to_vec(&updated)?)?;
        *current = updated;
        Ok(())
    }

    fn translation_path(&self, id: &str, language: &str) -> Option<PathBuf> {
        (video_id(id) && !language.is_empty() && language.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'-'))
            .then(|| self.profile.join("TranslatedLyrics").join(format!("{id}-{language}.json")))
    }

    pub fn translated_lyrics(&self, id: &str, language: &str) -> Option<Lyrics> {
        let bytes = fs::read(self.translation_path(id, language)?).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn cache_translation(&self, id: &str, language: &str, lyrics: &Lyrics) -> io::Result<()> {
        let path = self.translation_path(id, language)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid song or language"))?;
        self.write_index(&path, &serde_json::to_vec(lyrics)?)
    }

    pub fn playlists(&self) -> Vec<DownloadPlaylist> {
        self.playlists.lock().unwrap().clone()
    }

    pub fn song_cover(&self, song: &SongItem) -> String {
        if matches!(song.source.as_deref(), None | Some(SOURCE)) {
            if let Some(cover) = self.entries.lock().unwrap().get(&song.id).and_then(|entry| entry.row.cover_file.clone()) {
                return cover;
            }
        }
        song.thumbnail.clone()
    }

    pub fn update_playlist(&self, id: &str, replacement: Option<DownloadPlaylist>) -> io::Result<()> {
        let mut playlists = self.playlists.lock().unwrap();
        let mut updated = playlists.clone();
        let removing = replacement.is_none();
        if let Some(index) = updated.iter().position(|playlist| playlist.id == id) {
            if let Some(mut playlist) = replacement {
                playlist.cover_file = updated[index].cover_file.clone();
                updated[index] = playlist;
            } else {
                updated.remove(index);
            }
        } else if let Some(playlist) = replacement {
            updated.push(playlist);
        } else {
            return Ok(());
        }
        let json = serde_json::to_vec(&updated.iter().map(|p| json!({
            "id": p.id, "title": p.title, "songs": p.songs, "cover": p.cover,
        })).collect::<Vec<_>>())?;
        self.write_index(&self.root().join("playlists.json"), &json)?;
        *playlists = updated;
        if removing {
            if let Some(name) = playlist_cover_name(id) {
                let _ = fs::remove_file(self.root().join(name));
            }
        }
        Ok(())
    }

    pub fn save_playlist_cover(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        let mut playlists = self.playlists.lock().unwrap();
        let Some(row) = playlists.iter_mut().find(|p| p.id == id) else { return Ok(()) };
        let name = playlist_cover_name(id).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid playlist ID"))?;
        let path = self.root().join(name);
        self.write_index(&path, bytes)?;
        row.cover_file = saved_cover(path);
        Ok(())
    }

    pub fn save_track_cover(&self, song: &SongItem, bytes: &[u8]) -> io::Result<()> {
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get_mut(&song.id).filter(|e| matches!(e.row.status, Status::Ready { .. })) {
            let path = self.root().join(dir_name(&song.id)).join("cover.jpg");
            self.write_index(&path, bytes)?;
            entry.row.cover_file = saved_cover(path);
        }
        Ok(())
    }

    fn write_index(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let parent = path.parent().expect("download index has a parent");
        fs::create_dir_all(parent)?;
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(".index-{}-{serial}.tmp", std::process::id()));
        let result = (|| {
            let mut file = File::create_new(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub fn ready_without_lyrics(&self, song: &SongItem) -> bool {
        matches!(song.source.as_deref(), None | Some(SOURCE)) && self.manual_lyrics(song).is_none() && self.entries.lock().unwrap().get(&song.id)
            .is_some_and(|entry| matches!(entry.row.status, Status::Ready { .. }) && !entry.row.has_lyrics)
    }

    pub fn lyrics(&self, song: &SongItem) -> Option<Lyrics> {
        if !matches!(song.source.as_deref(), None | Some(SOURCE)) {
            return None;
        }
        let entries = self.entries.lock().unwrap();
        if !entries.get(&song.id)?.row.has_lyrics {
            return None;
        }
        read_lyrics(&self.root().join(dir_name(&song.id)))
    }

    pub fn save_lyrics(&self, song: &SongItem, lyrics: &Lyrics, only_missing: bool) -> io::Result<bool> {
        if !matches!(song.source.as_deref(), None | Some(SOURCE)) || lyrics.lines.is_empty() {
            return Ok(false);
        }
        let mut entries = self.entries.lock().unwrap();
        let Some(entry) = entries.get_mut(&song.id).filter(|e| matches!(e.row.status, Status::Ready { .. }) && (!only_missing || !e.row.has_lyrics)) else { return Ok(false) };
        self.write_index(&self.root().join(dir_name(&song.id)).join("lyrics.json"), &serde_json::to_vec(lyrics)?)?;
        entry.row.has_lyrics = true;
        Ok(true)
    }

    pub fn about(&self, song: &SongItem) -> Option<mochy_core::song_about::SongAbout> {
        let path = self.root().join(dir_name(&song.id)).join("about.json");
        let bytes = fs::read(path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn save_about(&self, song: &SongItem, about: &mochy_core::song_about::SongAbout) -> io::Result<()> {
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get_mut(&song.id).filter(|e| matches!(e.row.status, Status::Ready { .. })) {
            let path = self.root().join(dir_name(&song.id)).join("about.json");
            self.write_index(&path, &serde_json::to_vec(about)?)?;
            entry.row.has_about = true;
        }
        Ok(())
    }

    pub fn update_bytes(&self, id: &str, bytes: u64) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id) {
            if matches!(entry.row.status, Status::Ready { .. }) {
                entry.row.status = Status::Ready { bytes };
            }
        }
        let track_json = self.track_dir(id).join("track.json");
        if let Ok(data) = fs::read(&track_json) {
            if let Ok(mut meta) = serde_json::from_slice::<serde_json::Value>(&data) {
                meta["bytes"] = json!(bytes);
                if let Ok(encoded) = serde_json::to_vec(&meta) {
                    let _ = self.write_index(&track_json, &encoded);
                }
            }
        }
    }

    pub fn begin(&self, song: SongItem) -> Option<(u64, oneshot::Receiver<()>)> {
        if !supported(&song) {
            return None;
        }
        let mut entries = self.entries.lock().unwrap();
        if entries.get(&song.id).is_some_and(|e| !matches!(e.row.status, Status::Failed(_))) {
            return None;
        }
        let generation = self.serial.fetch_add(1, Ordering::Relaxed);
        let (cancel, receiver) = oneshot::channel();
        entries.insert(song.id.clone(), Entry {
            row: Download {
                song,
                status: Status::Downloading { bytes: 0, total: None, speed_bps: 0.0 },
                video_status: VideoStatus::None,
                has_lyrics: false,
                has_about: false,
                cover_file: None,
                codec: None,
                bitrate: None,
                sample_rate: None,
                duration: None,
                downloaded_at: None,
            },
            generation,
            cancel: Some(cancel),
            last_bytes: 0,
            last_tick: Instant::now(),
            last_video_bytes: 0,
            last_video_tick: Instant::now(),
        });
        Some((generation, receiver))
    }

    pub fn cancel_or_delete(&self, id: &str, cancel: bool) -> io::Result<()> {
        let mut entries = self.entries.lock().unwrap();
        let Some(entry) = entries.get(id) else { return Ok(()) };
        if cancel != matches!(entry.row.status, Status::Downloading { .. }) {
            return Ok(());
        }
        let trash = if matches!(entry.row.status, Status::Ready { .. }) {
            let trash = self.pending_path(self.serial.fetch_add(1, Ordering::Relaxed));
            match fs::rename(self.root().join(dir_name(id)), &trash) {
                Ok(()) => Some(trash),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        if let Some(cancel) = entries.remove(id).and_then(|e| e.cancel) {
            let _ = cancel.send(());
        }
        drop(entries);
        if let Some(path) = trash {
            let _ = fs::remove_dir_all(path);
        }
        Ok(())
    }

    fn pending_path(&self, generation: u64) -> PathBuf {
        self.root().join(format!(".pending-{}-{generation}", std::process::id()))
    }

    pub fn pending(&self, generation: u64) -> io::Result<Pending> {
        fs::create_dir_all(self.root())?;
        let path = self.pending_path(generation);
        fs::create_dir(&path)?;
        Ok(Pending(path))
    }

    pub fn progress(&self, id: &str, generation: u64, bytes: u64, total: Option<u64>) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            let now = Instant::now();
            let dt = now.duration_since(entry.last_tick).as_secs_f64();
            let prev_speed = match entry.row.status {
                Status::Downloading { speed_bps, .. } => speed_bps,
                _ => 0.0,
            };
            let speed_bps = if dt >= 0.12 && bytes >= entry.last_bytes {
                let instant = (bytes - entry.last_bytes) as f64 / dt;
                entry.last_bytes = bytes;
                entry.last_tick = now;
                if prev_speed <= 0.0 { instant } else { prev_speed * 0.65 + instant * 0.35 }
            } else {
                prev_speed
            };
            entry.row.status = Status::Downloading { bytes, total, speed_bps };
        }
    }

    pub fn fail(&self, id: &str, generation: u64, message: String) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            entry.row.status = Status::Failed(message);
            entry.cancel = None;
        }
    }

    pub fn video_generation(&self, id: &str) -> Option<u64> {
        let entries = self.entries.lock().unwrap();
        let entry = entries.get(id)?;
        matches!(entry.row.status, Status::Ready { .. }).then_some(entry.generation)
    }

    pub fn video_progress(&self, id: &str, generation: u64, bytes: u64, total: Option<u64>, height: Option<u32>) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            let now = Instant::now();
            let dt = now.duration_since(entry.last_video_tick).as_secs_f64();
            let prev_speed = match entry.row.video_status {
                VideoStatus::Downloading { speed_bps, .. } => speed_bps,
                _ => 0.0,
            };
            let speed_bps = if dt >= 0.12 && bytes >= entry.last_video_bytes {
                let instant = (bytes - entry.last_video_bytes) as f64 / dt;
                entry.last_video_bytes = bytes;
                entry.last_video_tick = now;
                if prev_speed <= 0.0 { instant } else { prev_speed * 0.65 + instant * 0.35 }
            } else {
                prev_speed
            };
            entry.row.video_status = VideoStatus::Downloading { bytes, total, speed_bps, height };
        }
    }

    pub fn video_ready(&self, id: &str, generation: u64, file_name: String, bytes: u64, width: u32, height: u32) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            entry.row.video_status = VideoStatus::Ready { bytes, file_name, width, height };
        }
    }

    pub fn video_failed(&self, id: &str, generation: u64, message: String) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            entry.row.video_status = VideoStatus::Failed(message);
        }
    }

    pub fn saved_video_stream(&self, song_id: &str) -> Option<mochy_core::youtube::models::VideoStreamInfo> {
        let dir = self.track_dir(song_id);
        let data = fs::read(dir.join("video.json")).ok()?;
        let meta: serde_json::Value = serde_json::from_slice(&data).ok()?;
        let file_name = meta["fileName"].as_str()?;
        let path = dir.join(file_name);
        if !path.is_file() {
            return None;
        }
        let init_range = match (meta["initStart"].as_u64(), meta["initEnd"].as_u64()) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        };
        let index_range = match (meta["indexStart"].as_u64(), meta["indexEnd"].as_u64()) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        };
        Some(mochy_core::youtube::models::VideoStreamInfo {
            video_id: meta["videoId"].as_str().unwrap_or(song_id).to_string(),
            url: format!("file://{}", path.to_string_lossy()),
            width: meta["width"].as_u64().unwrap_or(0) as u32,
            height: meta["height"].as_u64().unwrap_or(0) as u32,
            fps: meta["fps"].as_u64().unwrap_or(30) as u32,
            init_range,
            index_range,
            content_length: fs::metadata(&path).ok().map(|m| m.len()),
            duration: meta["duration"].as_f64(),
            headers: std::collections::HashMap::new(),
        })
    }

    pub fn commit(&self, song: &SongItem, generation: u64, pending: &Pending, meta: &StreamMeta, duration: Option<f64>, bytes: u64) -> io::Result<()> {
        let file_name = pending.current_audio_name(&song.title);
        let src_audio = pending.0.join(&file_name);
        if bytes == 0 || fs::metadata(&src_audio)?.len() != bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Incomplete audio file"));
        }
        let downloaded_at = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as u64);
        let mut index = File::create(pending.0.join("track.json"))?;
        serde_json::to_writer(&mut index, &json!({
            "song": song, "bytes": bytes, "duration": duration,
            "loudness": meta.loudness_db, "codec": meta.codec,
            "mime": meta.mime, "sampleRate": meta.sample_rate, "bitrate": meta.bitrate,
            "downloadedAt": downloaded_at, "fileName": file_name,
        }))?;
        index.sync_all()?;
        drop(index);
        let has_lyrics = read_lyrics(&pending.0).is_some();
        let has_about = pending.0.join("about.json").is_file();
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get_mut(&song.id).filter(|e| e.generation == generation) {
            let destination = self.root().join(dir_name(&song.id));
            let stale = self.pending_path(self.serial.fetch_add(1, Ordering::Relaxed));
            let replaced = match fs::rename(&destination, &stale) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error),
            };
            if let Err(error) = fs::rename(&pending.0, &destination) {
                if replaced {
                    let _ = fs::rename(&stale, &destination);
                }
                return Err(error);
            }
            entry.row.status = Status::Ready { bytes };
            entry.row.has_lyrics = has_lyrics;
            entry.row.has_about = has_about;
            entry.row.cover_file = saved_cover(destination.join("cover.jpg"));
            entry.row.codec = (!meta.codec.is_empty()).then(|| meta.codec.clone());
            entry.row.bitrate = meta.bitrate;
            entry.row.sample_rate = meta.sample_rate;
            entry.row.duration = duration;
            entry.row.downloaded_at = downloaded_at;
            entry.cancel = None;
            drop(entries);
            if replaced {
                let _ = fs::remove_dir_all(stale);
            }
        }
        Ok(())
    }

    pub fn playable(&self, song: &SongItem) -> Option<Playable> {
        if !matches!(song.source.as_deref(), None | Some(SOURCE)) {
            return None;
        }
        let entries = self.entries.lock().unwrap();
        let Status::Ready { bytes } = entries.get(&song.id)?.row.status else { return None };
        let path = self.root().join(dir_name(&song.id));
        let index = fs::read(path.join("track.json")).ok()?;
        let index: serde_json::Value = serde_json::from_slice(&index).ok()?;
        let buffer = StreamBuffer::from_file(audio_file(&path, Some(&index)))?;
        if buffer.len() != bytes {
            return None;
        }
        let loudness_db = index["loudness"].as_f64();
        Some(Playable {
            buffer, duration: index["duration"].as_f64(), loudness_db,
            meta: StreamMeta {
                provider: "Downloads".into(), codec: index["codec"].as_str().unwrap_or("").to_string(),
                mime: index["mime"].as_str().map(str::to_string), sample_rate: index["sampleRate"].as_i64(),
                bitrate: index["bitrate"].as_i64(), loudness_db, file_size: Some(bytes),
                media_id: song.id.clone(), device: None,
            },
        })
    }
}

pub(crate) fn lyric_key(song: &SongItem) -> String {
    let source = song.source.as_deref().filter(|&source| source != SOURCE).unwrap_or("");
    format!("{}:{source}{}", source.len(), song.id)
}

fn read_lyrics(directory: &Path) -> Option<Lyrics> {
    let lyrics: Lyrics = serde_json::from_slice(&fs::read(directory.join("lyrics.json")).ok()?).ok()?;
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

fn saved_cover(path: PathBuf) -> Option<String> {
    let meta = fs::metadata(&path).ok()?;
    (meta.is_file() && meta.len() > 0).then(|| path.to_string_lossy().into_owned())
}

fn playlist_cover_name(id: &str) -> Option<String> {
    (!id.is_empty() && id.len() <= 192 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_:".contains(&c)))
        .then(|| format!("playlist-{}.jpg", id.replace(':', "~")))
}

pub(crate) fn offline_song(entry: &Download) -> Option<SongItem> {
    if !matches!(entry.status, Status::Ready { .. }) {
        return None;
    }
    let mut song = entry.song.clone();
    song.source = Some(SOURCE.into());
    Some(song)
}

const KNOWN_EXTS: &[&str] = &["flac", "m4a", "opus", "mp3", "ogg", "webm", "wav"];

pub(crate) fn ext_for(mime: Option<&str>, codec: Option<&str>) -> &'static str {
    let m = mime.unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let c = codec.unwrap_or("").trim().to_ascii_lowercase();
    if m.contains("flac") || c.contains("flac") {
        "flac"
    } else if m.contains("mpeg") || m.contains("mp3") || c.contains("mp3") || c.contains("mpeg") {
        "mp3"
    } else if m.contains("opus") || c.contains("opus") {
        "opus"
    } else if m.contains("ogg") || c.contains("vorbis") {
        "ogg"
    } else if m.contains("webm") || c.contains("webm") {
        "webm"
    } else if m.contains("wav") || c.contains("wav") || c.contains("pcm") {
        "wav"
    } else {
        "m4a"
    }
}

pub(crate) fn video_file_name(song: &SongItem, year: Option<&str>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let title = song.title.trim();
    if !title.is_empty() {
        parts.push(title.to_string());
    }
    if let Some(alb) = song.album.as_ref().map(|a| a.name.trim()).filter(|s| !s.is_empty()) {
        parts.push(alb.to_string());
    }
    let artist = song.artist_names();
    let artist = artist.trim();
    if !artist.is_empty() {
        parts.push(artist.to_string());
    }
    if let Some(yr) = year.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(yr.to_string());
    }
    let joined = if parts.is_empty() { "video".to_string() } else { parts.join(" - ") };
    let stem = safe_file_stem(&joined);
    format!("{stem}.mp4")
}

fn load_video_status(dir: &Path) -> VideoStatus {
    let Ok(data) = fs::read(dir.join("video.json")) else {
        return VideoStatus::None;
    };
    let Ok(meta) = serde_json::from_slice::<serde_json::Value>(&data) else {
        return VideoStatus::None;
    };
    let Some(file_name) = meta["fileName"].as_str() else {
        return VideoStatus::None;
    };
    let path = dir.join(file_name);
    let Ok(md) = fs::metadata(&path) else {
        return VideoStatus::None;
    };
    if !md.is_file() || md.len() == 0 {
        return VideoStatus::None;
    }
    VideoStatus::Ready {
        bytes: md.len(),
        file_name: file_name.to_string(),
        width: meta["width"].as_u64().unwrap_or(0) as u32,
        height: meta["height"].as_u64().unwrap_or(0) as u32,
    }
}

pub(crate) fn safe_file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(|c| c == '.' || c == ' ');
    let limited: String = trimmed.chars().take(100).collect();
    let final_stem = limited.trim().trim_end_matches(|c| c == '.' || c == ' ');
    if final_stem.is_empty() {
        "audio".to_string()
    } else {
        final_stem.to_string()
    }
}

pub(crate) fn audio_file(dir: &Path, meta: Option<&serde_json::Value>) -> PathBuf {
    if let Some(name) = meta.and_then(|m| m["fileName"].as_str()).filter(|n| !n.is_empty() && !n.contains('/') && !n.contains('\\')) {
        let p = dir.join(name);
        if p.is_file() {
            return p;
        }
    }
    for ext in KNOWN_EXTS {
        let p = dir.join(format!("audio.{ext}"));
        if p.is_file() {
            return p;
        }
    }
    dir.join("audio")
}

pub(crate) struct Pending(PathBuf);

impl Pending {
    pub fn audio(&self) -> PathBuf {
        self.0.join("audio")
    }

    pub fn current_audio_name(&self, title: &str) -> String {
        let stem = safe_file_stem(title);
        for ext in KNOWN_EXTS {
            let named = format!("{stem}.{ext}");
            if self.0.join(&named).is_file() {
                return named;
            }
        }
        for ext in KNOWN_EXTS {
            let name = format!("audio.{ext}");
            if self.0.join(&name).is_file() {
                return name;
            }
        }
        "audio".to_string()
    }

    pub fn rename_with_ext(&self, title: &str, mime: Option<&str>, codec: Option<&str>) -> io::Result<PathBuf> {
        let ext = ext_for(mime, codec);
        let stem = safe_file_stem(title);
        let src = self.audio();
        let dest = self.0.join(format!("{stem}.{ext}"));
        if src.is_file() && src != dest {
            fs::rename(&src, &dest)?;
        }
        Ok(dest)
    }

    pub fn write_lyrics(&self, lyrics: &Lyrics) -> io::Result<()> {
        let mut file = File::create(self.0.join("lyrics.json"))?;
        serde_json::to_writer(&mut file, lyrics)?;
        file.sync_all()
    }

    pub fn write_about(&self, about: &mochy_core::song_about::SongAbout) -> io::Result<()> {
        let mut file = File::create(self.0.join("about.json"))?;
        serde_json::to_writer(&mut file, about)?;
        file.sync_all()
    }

    pub fn write_cover(&self, bytes: &[u8]) -> io::Result<()> {
        let mut file = File::create(self.0.join("cover.jpg"))?;
        if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(self.0.join("cover.jpg"));
            return Err(error);
        }
        Ok(())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct FileTarget<'a> {
    pub file: File,
    pub bytes: u64,
    pub total: Option<u64>,
    last_update: Instant,
    report: &'a (dyn Fn(u64, Option<u64>) + Sync),
}

impl<'a> FileTarget<'a> {
    pub fn new(file: File, report: &'a (dyn Fn(u64, Option<u64>) + Sync)) -> Self {
        Self { file, bytes: 0, total: None, last_update: Instant::now(), report }
    }

    pub fn write(&mut self, chunk: &[u8]) -> io::Result<()> {
        self.file.write_all(chunk)?;
        self.bytes += chunk.len() as u64;
        if self.last_update.elapsed() >= Duration::from_millis(150) {
            (self.report)(self.bytes, self.total);
            self.last_update = Instant::now();
        }
        Ok(())
    }
}
