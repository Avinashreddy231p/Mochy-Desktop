// dedicated bento playlist detail screen:
// - equal-height left hero + compact stats card (no left scrollbar; click stats to open full stats screen)
// - right tracks card with sticky unified toolbar (select/count, collapsible search, filter, sort pills with direction, view density)
//   and virtualized scrollable song list with multi-select batch actions

use super::artwork::{self, Art, CoverChoice, Shape};
use super::library::parse_cover_choice;
use super::shelves::Frame;
use super::{Covers, Opened};
use crate::backend::{Collection, CollectionId, LOCAL_LIKED_ID};
use crate::gfx::{Color, Fill, Rect, Scene};
use crate::theme::{bold, font, ACCENT, ACCENT_INK, BORDER_SUBTLE, PANEL, PILL_ACTIVE, SURFACE, SURFACE_HOVER, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::transport::play_glyph;
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Id, Reorder, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};
use mochy_core::library::{EntityStat, LibrarySnapshot};
use mochy_core::playlist_analytics::{AttributionMode, PlaylistAnalytics};
use mochy_core::youtube::models::SongItem;
use std::collections::HashSet;

const BENTO_GAP: f32 = 14.0;
const CARD_RADIUS: f32 = 18.0;
const CARD_PAD: f32 = 16.0;

// balanced comfortable default row geometry (slightly tighter spacing, strong song sizing)
const THUMB: f32 = 48.0;
const ROW_PAD: f32 = 6.0;
const NAME_GAP: f32 = 14.0;
const CHECK_W: f32 = 28.0;
const LIKE_W: f32 = 32.0;
const MORE_W: f32 = 32.0;
const TIME_W: f32 = 48.0;
const GRIP_W: f32 = 28.0;
const ROW_H: f32 = THUMB + ROW_PAD * 2.0; // 60px
const ROW_GAP: f32 = 5.0;
pub const STRIDE: f32 = ROW_H + ROW_GAP; // 65px

// compact density row geometry (via View options toggle)
const THUMB_COMPACT: f32 = 40.0;
const ROW_PAD_COMPACT: f32 = 4.0;
const ROW_H_COMPACT: f32 = THUMB_COMPACT + ROW_PAD_COMPACT * 2.0; // 48px
const ROW_GAP_COMPACT: f32 = 3.0;
const STRIDE_COMPACT: f32 = ROW_H_COMPACT + ROW_GAP_COMPACT; // 51px

const LIFTED: Color = Color::hex(0x2a2a2e);
const THEME_SAMPLE: f32 = 56.0;

pub const SORTS: [&str; 8] = [
    "Manual",
    "Title",
    "Artist",
    "Album",
    "Duration",
    "Plays",
    "Recent",
    "Liked",
];

pub const FILTERS: [&str; 7] = [
    "All",
    "Liked",
    "Offline",
    "Unplayed",
    "Played",
    "< 3 min",
    "> 4 min",
];

pub struct UndoEntry {
    pub label: String,
    pub playlist_id: String,
    pub playlist_name: String,
    pub songs: Vec<SongItem>,
    pub expires_at: std::time::Instant,
}

pub const UNDO_SECS: f32 = 7.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Comfort,
    Compact,
    Masonry,
    Pinterest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentTab {
    #[default]
    Tracks,
    Albums,
    Artists,
}

impl ViewMode {
    pub fn is_grid(self) -> bool {
        matches!(self, Self::Masonry | Self::Pinterest)
    }
}

#[derive(Default)]
pub struct PlaylistUiState {
    pub sort: usize,
    pub sort_desc: bool,
    pub filter: usize,
    pub filter_open: bool,
    pub search_open: bool,
    pub view_mode: ViewMode,
    pub content_tab: ContentTab,
    pub horizontal_grid: bool,
    pub search: String,
    pub loading_more: bool,
    pub full_stats: bool,
    pub analytics: Option<Box<PlaylistAnalytics>>,
    pub analytics_loading: bool,
    pub attribution: AttributionMode,
    pub show_more_like: bool,
    pub undo: Option<UndoEntry>,
    pub selecting: bool,
    pub selected: HashSet<String>,
    pub add_picker_open: bool,
    last_id: String,
}

impl PlaylistUiState {
    pub fn push_undo(&mut self, label: String, playlist_id: String, playlist_name: String, songs: Vec<SongItem>) {
        self.undo = Some(UndoEntry {
            label,
            playlist_id,
            playlist_name,
            songs,
            expires_at: std::time::Instant::now() + std::time::Duration::from_secs(UNDO_SECS as u64),
        });
    }

    pub fn accept_analytics(&mut self, data: PlaylistAnalytics) {
        self.analytics_loading = false;
        if data.playlist_id == self.last_id {
            self.analytics = Some(Box::new(data));
        }
    }

    pub fn reset_for(&mut self, pid: &str) {
        if self.last_id != pid {
            self.last_id = pid.to_string();
            self.sort = 0;
            self.sort_desc = false;
            self.filter = 0;
            self.filter_open = false;
            self.search_open = false;
            self.search.clear();
            self.loading_more = false;
            self.full_stats = false;
            self.analytics = None;
            self.analytics_loading = false;
            self.show_more_like = false;
            self.content_tab = ContentTab::Tracks;
            self.selecting = false;
            self.selected.clear();
            self.add_picker_open = false;
        }
    }

    pub fn clear_selection(&mut self) {
        self.selecting = false;
        self.selected.clear();
        self.add_picker_open = false;
    }

    pub fn active_stride(&self) -> f32 {
        match self.view_mode {
            ViewMode::Compact => STRIDE_COMPACT,
            _ => STRIDE,
        }
    }

    pub fn active_list_id(&self) -> Id {
        match self.content_tab {
            ContentTab::Albums => return id("pl-rows-albums"),
            ContentTab::Artists => return id("pl-rows-artists"),
            ContentTab::Tracks => {}
        }
        match (self.view_mode, self.horizontal_grid) {
            (ViewMode::Comfort, _) => id("pl-rows"),
            (ViewMode::Compact, _) => id("pl-rows-compact"),
            (ViewMode::Masonry, false) => id("pl-rows-masonry"),
            (ViewMode::Masonry, true) => id("pl-rows-masonry-h"),
            (ViewMode::Pinterest, false) => id("pl-rows-pinterest"),
            (ViewMode::Pinterest, true) => id("pl-rows-pinterest-h"),
        }
    }
}

pub struct AnalyticsRequest {
    pub id: String,
    pub songs: Vec<SongItem>,
    pub created_at: Option<i64>,
    pub rank: usize,
    pub total_ranked: usize,
    pub tier: String,
}

pub enum Action {
    None,
    Back,
    Retry,
    Play(Vec<SongItem>, usize),
    Shuffle(Vec<SongItem>),
    Edit(String),
    OpenProfile,
    Download,
    OpenDownloads,
    AddToLocal,
    PlaylistMenu(Id, bool),
    ToggleLike(SongItem),
    RowMenu(SongItem, Id, bool),
    LoadMore(String, String),
    RequestAnalytics(Box<AnalyticsRequest>),
    // batch actions from multi-select mode
    QueueSongs(Vec<SongItem>),
    LikeSongs(Vec<SongItem>),
    RemoveSongs(String, String, Vec<SongItem>),
    UndoRemove(String, String, Vec<SongItem>),
    AddSongsToPlaylist(Vec<SongItem>, String, String),
    NewPlaylistWithSongs(Vec<SongItem>),
    OpenPlaylist(Opened),
    OpenAlbum(Opened),
    OpenArtist(String, String),
}

// lightweight summary stats computed on the fly for the compact hero + stats card
struct PlaylistStats {
    total_tracks: usize,
    total_runtime_secs: i64,
    total_plays: usize,
    total_listen_ms: i64,
    last_played_at: Option<i64>,
}

impl PlaylistStats {
    fn compute(songs: &[SongItem], snap: Option<&LibrarySnapshot>, _liked_ids: &HashSet<String>) -> Self {
        let total_tracks = songs.len();
        let mut total_runtime_secs = 0i64;
        let mut total_plays = 0usize;
        let mut total_listen_ms = 0i64;
        let mut last_played_at: Option<i64> = None;

        for song in songs {
            if let Some(d) = song.duration.filter(|&d| d > 0) {
                total_runtime_secs += d;
            }
            if let Some(st) = snap.and_then(|s| s.song_stats.get(&song.id)) {
                total_plays += st.plays;
                total_listen_ms += st.play_time_ms;
                if let Some(lp) = st.last_played_at {
                    last_played_at = Some(last_played_at.map_or(lp, |cur| cur.max(lp)));
                }
            }
        }

        Self { total_tracks, total_runtime_secs, total_plays, total_listen_ms, last_played_at }
    }
}

// single-timeline derived motion channels for the 3-layer Apple/M3 playlist transition
#[derive(Clone, Copy, Debug)]
pub struct PlaylistMotion {
    // Layer 1: atmosphere & artwork anchor
    pub ambient_opacity: f32,
    pub artwork_progress: f32,
    pub artwork_scale: f32,
    // Layer 2: interface emergence
    pub hero_progress: f32,
    pub stats_progress: f32,
    pub toolbar_progress: f32,
    pub sorting_progress: f32,
    // Layer 3: content settling
    pub title_progress: f32,
    pub metadata_progress: f32,
    pub controls_progress: f32,
    pub tracks_progress: f32,
}

impl PlaylistMotion {
    pub fn from_progress(t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t >= 0.999 {
            return Self {
                ambient_opacity: 1.0,
                artwork_progress: 1.0,
                artwork_scale: 1.0,
                hero_progress: 1.0,
                stats_progress: 1.0,
                toolbar_progress: 1.0,
                sorting_progress: 1.0,
                title_progress: 1.0,
                metadata_progress: 1.0,
                controls_progress: 1.0,
                tracks_progress: 1.0,
            };
        }
        let seg = |a: f32, b: f32| ((t - a) / (b - a).max(0.001)).clamp(0.0, 1.0);
        let ease_out = |x: f32| 1.0 - (1.0 - x).powi(3);
        let ease_in_out = |x: f32| if x < 0.5 { 4.0 * x * x * x } else { 1.0 - (-2.0 * x + 2.0).powi(3) * 0.5 };
        // subtle expressive spring (gentle ~2.5% settle, never cartoonish)
        let spring = |x: f32| {
            if x <= 0.0 { return 0.0; }
            if x >= 1.0 { return 1.0; }
            let c1 = 0.85;
            let c3 = c1 + 1.0;
            1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
        };

        let artwork_raw = seg(0.06, 0.68);
        let artwork_progress = ease_out(artwork_raw);
        let artwork_scale = 0.92 + 0.08 * spring(artwork_raw);

        Self {
            ambient_opacity: ease_in_out(seg(0.05, 0.88)),
            artwork_progress,
            artwork_scale,
            hero_progress: ease_out(seg(0.08, 0.58)),
            stats_progress: ease_out(seg(0.26, 0.78)),
            toolbar_progress: ease_out(seg(0.22, 0.66)),
            sorting_progress: ease_out(seg(0.30, 0.74)),
            title_progress: ease_out(seg(0.18, 0.62)),
            metadata_progress: ease_out(seg(0.24, 0.68)),
            controls_progress: spring(seg(0.28, 0.76)),
            tracks_progress: ease_out(seg(0.32, 0.92)),
        }
    }
}

pub fn backdrop(scene: &mut Scene, covers: &mut Covers<'_>, cover: Option<&str>, area: Rect, theme: Color, motion: PlaylistMotion) {
    if let Some(u) = cover {
        let _ = covers.get(u, THEME_SAMPLE, THEME_SAMPLE);
    }
    let a = motion.ambient_opacity;
    if a <= 0.001 {
        return;
    }
    // smooth full-width atmospheric backdrop (zero vertical edge seam!)
    let wash = Rect::new(area.x, area.y, area.w, area.h.min(460.0));
    scene.fill(
        wash,
        0.0,
        Fill::Linear {
            from: (wash.x, wash.y),
            to: (wash.x, wash.bottom()),
            start: theme.with_alpha(0.32 * a),
            end: Color::TRANSPARENT,
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    state: &'a mut PlaylistUiState,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    frame: &Frame,
    area: Rect,
    opened: &'a Opened,
    loaded: Option<&'a Result<Collection, String>>,
    editable: bool,
    profile_name: &str,
    snap: Option<&LibrarySnapshot>,
    liked_ids: &HashSet<String>,
    downloaded_ids: &HashSet<String>,
    active_download_ids: &HashSet<String>,
    playing: Option<&str>,
    sounding: bool,
    drag: &Reorder,
    motion: PlaylistMotion,
) -> (El<'a>, Action) {
    let pid_str: &'a str = match &opened.id {
        CollectionId::Playlist(id) => id.as_str(),
        CollectionId::Album(id) => id.as_str(),
    };
    let pid = pid_str.to_string();
    state.reset_for(pid_str);

    // clear expired 7-second undo banner automatically, and keep animating while visible
    if state.undo.as_ref().is_some_and(|u| std::time::Instant::now() >= u.expires_at) {
        state.undo = None;
    } else if state.undo.is_some() {
        ui.keep_moving();
    }

    let collection = loaded.and_then(|r| r.as_ref().ok());
    let all_songs = collection.map_or(&[][..], |c| c.songs.as_slice());
    let stats = PlaylistStats::compute(all_songs, snap, liked_ids);
    let rank_stat = snap.and_then(|s| s.playlist_stats.get(pid_str)).filter(|st| st.rank > 0);
    let activity = snap.and_then(|s| s.playlist_activity.get(pid_str));
    let title = collection.map_or(opened.title.as_str(), |c| c.title.as_str());

    // smooth reversible morph timeline for the Full Playlist Stats transition (liquid-glass expand + progressive chart fills!)
    let stats_morph = ui.flag(id("pl-full-stats-morph"), state.full_stats, if state.full_stats { 0.52 } else { 0.34 });
    if state.full_stats || stats_morph > 0.005 {
        let mut action = Action::None;
        let back_to_pl = id("pl-stats-back");
        if ui.clicked(back_to_pl) {
            state.full_stats = false;
        }
        if ui.clicked(id("pl-attr-frac")) {
            state.attribution = AttributionMode::Fractional;
        }
        if ui.clicked(id("pl-attr-prim")) {
            state.attribution = AttributionMode::Primary;
        }
        if ui.clicked(id("pl-attr-full")) {
            state.attribution = AttributionMode::Full;
        }
        let total_ranked = snap.map_or(0, |s| s.playlist_stats.values().filter(|st| st.rank > 0).count());
        if state.full_stats && state.analytics.is_none() && !state.analytics_loading && !all_songs.is_empty() {
            action = Action::RequestAnalytics(Box::new(AnalyticsRequest {
                id: pid.clone(),
                songs: all_songs.to_vec(),
                created_at: collection.and_then(|c| c.created_at),
                rank: rank_stat.map_or(0, |r| r.rank),
                total_ranked,
                tier: rank_stat.map(|r| r.tier.clone()).unwrap_or_default(),
            }));
        }
        let view = build_full_stats_screen(
            ui,
            covers,
            frame,
            title,
            state.analytics.as_deref(),
            activity,
            state.analytics_loading,
            state.attribution,
            stats_morph,
            back_to_pl,
            &mut action,
        );
        return (view, action);
    }

    let mut action = Action::None;
    let back_id = id("collection-back");
    if ui.clicked(back_id) {
        action = Action::Back;
    }
    if ui.clicked(id("pl-retry")) {
        action = Action::Retry;
    }
    if ui.clicked(id("pl-stats-card")) {
        state.full_stats = true;
        let total_ranked = snap.map_or(0, |s| s.playlist_stats.values().filter(|st| st.rank > 0).count());
        if !all_songs.is_empty() {
            action = Action::RequestAnalytics(Box::new(AnalyticsRequest {
                id: pid.clone(),
                songs: all_songs.to_vec(),
                created_at: collection.and_then(|c| c.created_at),
                rank: rank_stat.map_or(0, |r| r.rank),
                total_ranked,
                tier: rank_stat.map(|r| r.tier.clone()).unwrap_or_default(),
            }));
        }
    }

    // prune selected IDs that are no longer present
    if !all_songs.is_empty() && !state.selected.is_empty() {
        let valid: HashSet<&str> = all_songs.iter().map(|s| s.id.as_str()).collect();
        state.selected.retain(|sid| valid.contains(sid.as_str()));
    }

    // unified toolbar interactions: collapsible search, filter toggle, 3-mode view switcher
    let search_open_id = id("pl-search-open");
    let search_clear_id = id("pl-search-clear");
    let filter_btn_id = id("pl-filter-btn");
    let undo_btn_id = id("pl-undo-btn");
    let undo_close_id = id("pl-undo-close");
    let view_comfort_id = id("pl-view-comfort");
    let view_compact_id = id("pl-view-compact");
    let view_masonry_id = id("pl-view-masonry");
    let view_pinterest_id = id("pl-view-pinterest");
    let tab_tracks_id = id("pl-tab-tracks");
    let tab_albums_id = id("pl-tab-albums");
    let tab_artists_id = id("pl-tab-artists");
    let dir_toggle_id = id("pl-grid-dir");

    if ui.clicked(search_open_id) {
        state.search_open = true;
    }
    if ui.clicked(search_clear_id) {
        state.search.clear();
        state.search_open = false;
    }
    if ui.clicked(filter_btn_id) {
        state.filter_open = !state.filter_open;
    }
    if ui.clicked(undo_close_id) {
        state.undo = None;
    } else if ui.clicked(undo_btn_id) {
        if let Some(u) = state.undo.take() {
            action = Action::UndoRemove(u.playlist_id, u.playlist_name, u.songs);
        }
    }
    if ui.clicked(view_comfort_id) {
        state.view_mode = ViewMode::Comfort;
    }
    if ui.clicked(view_compact_id) {
        state.view_mode = ViewMode::Compact;
    }
    if ui.clicked(view_masonry_id) {
        state.view_mode = ViewMode::Masonry;
    }
    if ui.clicked(view_pinterest_id) {
        state.view_mode = ViewMode::Pinterest;
    }
    if ui.clicked(tab_tracks_id) {
        state.content_tab = ContentTab::Tracks;
    }
    if ui.clicked(tab_albums_id) {
        state.content_tab = ContentTab::Albums;
    }
    if ui.clicked(tab_artists_id) {
        state.content_tab = ContentTab::Artists;
    }
    if state.view_mode.is_grid() && ui.clicked(dir_toggle_id) {
        state.horizontal_grid = !state.horizontal_grid;
    }
    for i in 0..FILTERS.len() {
        if ui.clicked(id_at("pl-filter-chip", i)) {
            state.filter = i;
        }
    }

    // horizontal sort pills: clicking active non-manual sort flips ascending/descending direction
    for i in 0..SORTS.len() {
        if ui.clicked(id_at("pl-sort-chip", i)) {
            if state.sort == i && i != 0 {
                state.sort_desc = !state.sort_desc;
            } else {
                state.sort = i;
                // default natural direction: plays/recent/liked/duration descending, text ascending
                state.sort_desc = matches!(i, 4 | 5 | 6 | 7);
            }
        }
    }

    // apply text search + advanced filter
    let query = state.search.trim().to_lowercase();
    let mut visible_indices: Vec<usize> = all_songs
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            if !query.is_empty() {
                let matches_q = s.title.to_lowercase().contains(&query)
                    || s.artist_names().to_lowercase().contains(&query)
                    || s.album.as_ref().is_some_and(|a| a.name.to_lowercase().contains(&query));
                if !matches_q {
                    return false;
                }
            }
            let plays = snap.and_then(|x| x.song_stats.get(&s.id)).map_or(0, |x| x.plays);
            match state.filter {
                1 => liked_ids.contains(&s.id),
                2 => downloaded_ids.contains(&s.id) || s.source.as_deref().is_some_and(|src| src.starts_with("local:")),
                3 => plays == 0,
                4 => plays > 0,
                5 => s.duration.is_some_and(|d| d > 0 && d < 180),
                6 => s.duration.is_some_and(|d| d > 240),
                _ => true,
            }
        })
        .map(|(i, _)| i)
        .collect();

    if state.sort != 0 {
        let desc = state.sort_desc;
        visible_indices.sort_by(|&a, &b| {
            let sa = &all_songs[a];
            let sb = &all_songs[b];
            let ord = match state.sort {
                1 => sa.title.to_lowercase().cmp(&sb.title.to_lowercase()),
                2 => sa.artist_names().to_lowercase().cmp(&sb.artist_names().to_lowercase()),
                3 => {
                    let aa = sa.album.as_ref().map_or("", |x| x.name.as_str()).to_lowercase();
                    let ab = sb.album.as_ref().map_or("", |x| x.name.as_str()).to_lowercase();
                    aa.cmp(&ab).then_with(|| sa.title.to_lowercase().cmp(&sb.title.to_lowercase()))
                }
                4 => sa.duration.unwrap_or(0).cmp(&sb.duration.unwrap_or(0)),
                5 => {
                    let pa = snap.and_then(|x| x.song_stats.get(&sa.id)).map_or(0, |x| x.plays);
                    let pb = snap.and_then(|x| x.song_stats.get(&sb.id)).map_or(0, |x| x.plays);
                    pa.cmp(&pb)
                }
                6 => {
                    let la = snap.and_then(|x| x.song_stats.get(&sa.id)).and_then(|x| x.last_played_at).unwrap_or(0);
                    let lb = snap.and_then(|x| x.song_stats.get(&sb.id)).and_then(|x| x.last_played_at).unwrap_or(0);
                    la.cmp(&lb)
                }
                7 => liked_ids.contains(&sa.id).cmp(&liked_ids.contains(&sb.id)),
                _ => a.cmp(&b),
            };
            let directed = if desc { ord.reverse() } else { ord };
            directed.then_with(|| a.cmp(&b))
        });
    }

    // multi-select toolbar clicks
    let select_btn_id = id("pl-select-toggle");
    if ui.clicked(select_btn_id) {
        if state.selecting {
            state.clear_selection();
        } else {
            state.selecting = true;
        }
    }
    let batch_all_id = id("pl-batch-all");
    let batch_play_id = id("pl-batch-play");
    let batch_queue_id = id("pl-batch-queue");
    let batch_add_id = id("pl-batch-add");
    let batch_like_id = id("pl-batch-like");
    let batch_remove_id = id("pl-batch-remove");
    let batch_new_pl_id = id("pl-batch-new-pl");

    if state.selecting {
        if ui.clicked(batch_all_id) {
            let all_selected = !visible_indices.is_empty() && visible_indices.iter().all(|&i| state.selected.contains(&all_songs[i].id));
            if all_selected {
                state.selected.clear();
            } else {
                for &i in &visible_indices {
                    state.selected.insert(all_songs[i].id.clone());
                }
            }
        }
        let selected_songs: Vec<SongItem> = visible_indices
            .iter()
            .filter(|&&i| state.selected.contains(&all_songs[i].id))
            .map(|&i| all_songs[i].clone())
            .collect();
        if !selected_songs.is_empty() {
            if ui.clicked(batch_play_id) {
                action = Action::Play(selected_songs.clone(), 0);
                state.clear_selection();
            } else if ui.clicked(batch_queue_id) {
                action = Action::QueueSongs(selected_songs.clone());
                state.clear_selection();
            } else if ui.clicked(batch_like_id) {
                action = Action::LikeSongs(selected_songs.clone());
            } else if editable && ui.clicked(batch_remove_id) {
                let count = selected_songs.len();
                let label = if count == 1 {
                    format!("Taken out of the {title} playlist: \u{201c}{}\u{201d}", selected_songs[0].title)
                } else {
                    format!("Taken out of the {title} playlist: {count} tracks")
                };
                state.push_undo(label, pid.clone(), title.to_string(), selected_songs.clone());
                action = Action::RemoveSongs(pid.clone(), title.to_string(), selected_songs.clone());
                state.clear_selection();
            } else if ui.clicked(batch_add_id) {
                state.add_picker_open = !state.add_picker_open;
            }
            if state.add_picker_open {
                if ui.clicked(batch_new_pl_id) {
                    action = Action::NewPlaylistWithSongs(selected_songs.clone());
                    state.clear_selection();
                } else if let Some(s) = snap {
                    for (k, pl) in s.playlists.iter().enumerate() {
                        if ui.clicked(id_at("pl-batch-target", k)) {
                            action = Action::AddSongsToPlaylist(selected_songs.clone(), pl.id.clone(), pl.name.clone());
                            state.clear_selection();
                            break;
                        }
                    }
                }
            }
        } else {
            state.add_picker_open = false;
        }
    }

    let ordered_songs = || -> Vec<SongItem> { visible_indices.iter().map(|&i| all_songs[i].clone()).collect() };
    let can_reorder = editable
        && !state.view_mode.is_grid()
        && state.sort == 0
        && state.filter == 0
        && query.is_empty()
        && !state.selecting;

    // hero button clicks
    let play_id = id("pl-play");
    let shuffle_id = id("pl-shuffle");
    let swap_id = id("pl-swap-card");
    let edit_cover_id = id("pl-edit-cover");
    let more_id = id("pl-more");
    let local_id = id("pl-add-local");
    let download_id = id("pl-download");

    if !visible_indices.is_empty() && ui.clicked(play_id) {
        action = Action::Play(ordered_songs(), 0);
    }
    if !visible_indices.is_empty() && ui.clicked(shuffle_id) {
        action = Action::Shuffle(ordered_songs());
    }
    if ui.clicked(swap_id) {
        state.show_more_like = !state.show_more_like;
    }
    if editable && ui.clicked(edit_cover_id) {
        action = Action::Edit(pid.clone());
    }
    let can_add_local = !editable && pid != LOCAL_LIKED_ID && collection.is_some_and(|c| !c.songs.is_empty());
    let can_download = collection.is_some_and(|c| !c.songs.is_empty() || c.continuation.is_some());
    let dl_done_count = all_songs.iter().filter(|s| downloaded_ids.contains(&s.id)).count();
    let dl_active_count = all_songs.iter().filter(|s| active_download_ids.contains(&s.id)).count();
    let dl_is_active = dl_active_count > 0;
    let dl_all_done = !all_songs.is_empty() && dl_done_count >= all_songs.len();
    let dl_pct = if all_songs.is_empty() {
        0.0
    } else {
        (dl_done_count as f32 / all_songs.len() as f32).clamp(0.0, 1.0)
    };
    if can_add_local && ui.clicked(local_id) {
        action = Action::AddToLocal;
    }
    if can_download && ui.clicked(download_id) {
        action = if dl_is_active || dl_all_done {
            Action::OpenDownloads
        } else {
            Action::Download
        };
    }
    if ui.clicked(more_id) {
        action = Action::PlaylistMenu(more_id, false);
    }
    if ui.context_clicked(more_id) {
        action = Action::PlaylistMenu(more_id, true);
    }

    // metadata strings
    let description = collection.and_then(|c| c.description.as_deref()).unwrap_or("");
    let desc_extra = if description.trim().is_empty() { 0.0 } else { 42.0 };
    let is_liked = pid == LOCAL_LIKED_ID;
    // responsive split: only side-by-side when both width AND actual available height fit cleanly with zero clipping
    let usable = (frame.width - frame.content_x - frame.gutter).max(240.0);
    let avail_h = (area.h - frame.top - frame.bottom).max(320.0);
    let split = usable >= 860.0 && avail_h >= (540.0 + desc_extra * 0.5);
    let left_w = if split { (usable * 0.31).clamp(296.0, 352.0) } else { usable };
    let cover_size = if split {
        let by_width = left_w - CARD_PAD * 2.0 - 52.0;
        let by_height = (avail_h - 492.0 - desc_extra).max(88.0);
        by_width.min(by_height).clamp(88.0, 210.0)
    } else {
        (usable * 0.38).clamp(112.0, 164.0)
    };
    let is_mirrored = collection.and_then(|c| c.device_name.as_deref()).is_some();
    let creator_name = if is_liked {
        if profile_name.trim().is_empty() { "You".to_string() } else { profile_name.trim().to_string() }
    } else if let Some(dev) = collection.and_then(|c| c.device_name.as_deref()) {
        dev.to_string()
    } else if let Some(author) = collection.and_then(|c| c.creator.as_deref()) {
        author.to_string()
    } else if editable {
        if profile_name.trim().is_empty() { "You".to_string() } else { profile_name.trim().to_string() }
    } else {
        "YouTube Music".to_string()
    };
    let creator_initial = creator_name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "M".into());
    let year_part = collection.and_then(|c| c.created_at).map(epoch_ms_year);
    let meta_line = if is_liked {
        "Playlist · Liked songs".to_string()
    } else if let Some(dev) = collection.and_then(|c| c.device_name.as_deref()) {
        format!("Playlist · From {dev}")
    } else if editable {
        match year_part {
            Some(y) => format!("Playlist · Private · {y}"),
            None => "Playlist · Private".to_string(),
        }
    } else {
        "Playlist · YouTube".to_string()
    };
    let runtime_str = format_runtime(stats.total_runtime_secs);
    let count_line = match stats.total_tracks {
        0 => "No tracks yet".to_string(),
        1 if stats.total_runtime_secs > 0 => format!("1 track · {runtime_str}"),
        1 => "1 track".to_string(),
        n if stats.total_runtime_secs > 0 => format!("{n} tracks · {runtime_str}"),
        n => format!("{n} tracks"),
    };
    let created_line = collection.and_then(|c| c.created_at).map(|ts| format!("Created {}", epoch_ms_full_date(ts)));

    let playing_here = all_songs.iter().any(|s| Some(s.id.as_str()) == playing);
    let sounding_here = playing_here && sounding;

    // cover art
    let cover_art = build_cover(covers, pid_str, title, collection, opened.cover.as_deref(), all_songs, cover_size);
    let edit_cover_lit = hover(ui, edit_cover_id);
    let cover_wrap = div()
        .size(cover_size, cover_size)
        .no_shrink()
        .scale(motion.artwork_scale)
        .opacity(motion.artwork_progress.max(0.01))
        .child(cover_art)
        .child_if(editable, || {
            div()
                .id(edit_cover_id)
                .absolute(None, Some(8.0), Some(8.0), None)
                .size(34.0, 34.0)
                .radius(17.0)
                .center()
                .bg(Color::WHITE.lerp(*ACCENT, edit_cover_lit * 0.25))
                .shadow(4.0, 12.0, Color::BLACK.with_alpha(0.45))
                .child(icon("edit", 14.0, Color::BLACK))
        });

    let play_lit = hover(ui, play_id);
    let play_press = bounce(ui, play_id, 1.0, 0.93);
    let play_btn = row()
        .id(play_id)
        .size(44.0, 44.0)
        .radius(22.0)
        .center()
        .bg(ACCENT.with_alpha(0.92 + 0.08 * play_lit))
        .scale(play_press)
        .child(play_glyph(ui, play_id, sounding_here, (14.0, 16.0), *ACCENT_INK));

    let circle_btn = |ui: &mut Ui, btn_id: Id, icon_name: &'static str, tint: Color| -> El<'a> {
        let lit = hover(ui, btn_id);
        let press = bounce(ui, btn_id, 1.0, 0.93);
        row()
            .id(btn_id)
            .size(38.0, 38.0)
            .radius(19.0)
            .center()
            .bg(SURFACE_HOVER.with_alpha(0.75 + 0.25 * lit))
            .stroke(1.0, *BORDER_SUBTLE)
            .scale(press)
            .child(icon(icon_name, 15.0, tint))
    };

    let mut actions_row = row()
        .no_shrink()
        .gap(10.0)
        .align_center()
        .justify_center()
        .margin(4.0, 0.0, 0.0, 0.0)
        .scale(0.90 + 0.10 * motion.controls_progress)
        .opacity(motion.controls_progress.clamp(0.0, 1.0))
        .child(play_btn)
        .child(circle_btn(ui, shuffle_id, "shuffle", *TEXT));
    if can_download {
        let dl_lit = hover(ui, download_id);
        let dl_press = bounce(ui, download_id, 1.0, 0.93);
        let pct_int = (dl_pct * 100.0).round() as usize;
        let dl_inner = if dl_is_active {
            text(format!("{pct_int}%"), bold(9.5, *ACCENT).lines(1))
        } else if dl_all_done {
            icon("check", 15.0, *ACCENT)
        } else {
            icon("download", 15.0, *TEXT)
        };
        actions_row = actions_row.child(
            row()
                .id(download_id)
                .size(38.0, 38.0)
                .radius(19.0)
                .center()
                .bg(if dl_is_active || dl_all_done { ACCENT.with_alpha(0.14 + 0.08 * dl_lit) } else { SURFACE_HOVER.with_alpha(0.75 + 0.25 * dl_lit) })
                .stroke(1.0, if dl_is_active || dl_all_done { ACCENT.with_alpha(0.35) } else { *BORDER_SUBTLE })
                .scale(dl_press)
                .child(dl_inner),
        );
    }
    actions_row = actions_row.child(circle_btn(
        ui,
        swap_id,
        if state.show_more_like { "chart" } else { "playlistPlay" },
        *TEXT,
    ));
    if !editable && can_add_local {
        actions_row = actions_row.child(circle_btn(ui, local_id, "plus", *TEXT));
    }
    actions_row = actions_row.child(circle_btn(ui, more_id, "more", *TEXT));

    let back_lit = hover(ui, back_id);
    let back_btn = row()
        .id(back_id)
        .self_start()
        .h(30.0)
        .px(11.0)
        .gap(6.0)
        .radius(15.0)
        .align_center()
        .bg(SURFACE.lerp(*SURFACE_HOVER, back_lit))
        .stroke(1.0, *BORDER_SUBTLE)
        .child(icon("arrowLeft", 12.0, *TEXT))
        .child(text("Back", bold(12.0, *TEXT)));

    let creator_id = id("pl-creator");
    let can_open_profile = editable || is_liked;
    if can_open_profile && ui.clicked(creator_id) {
        action = Action::OpenProfile;
    }
    let creator_lit = if can_open_profile { hover(ui, creator_id) } else { 0.0 };
    let hero_base = col()
        .w_full()
        .clip()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.86))
        .stroke(1.0, Color::WHITE.with_alpha(0.08 + 0.14 * (1.0 - motion.hero_progress)))
        .pad(CARD_PAD, CARD_PAD, CARD_PAD, CARD_PAD)
        .align_center();
    let hero_card = if split {
        hero_base.grow(1.0).min_h(0.0).justify_between()
    } else {
        hero_base.no_shrink().gap(12.0)
    }
    .offset(-12.0 * (1.0 - motion.hero_progress), 0.0)
    .opacity(motion.hero_progress.clamp(0.0, 1.0))
    .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(back_btn)
                .child(
                    row()
                        .gap(6.0)
                        .align_center()
                        .child_opt(rank_stat.map(|rs| {
                            row()
                                .h(24.0)
                                .px(9.0)
                                .radius(12.0)
                                .align_center()
                                .bg(ACCENT.with_alpha(0.16))
                                .stroke(1.0, ACCENT.with_alpha(0.35))
                                .child(text(format!("#{} · {}", rs.rank, rs.tier), bold(10.5, *ACCENT)))
                        }))
                        .child_if(collection.is_some_and(|c| c.is_pinned), || {
                            row().h(24.0).px(8.0).gap(4.0).radius(12.0).align_center().bg(*PILL_ACTIVE).child(icon("pin", 11.0, *ACCENT)).child(text("Pinned", bold(10.5, *ACCENT)))
                        }),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(7.0)
                .align_center()
                .child(cover_wrap)
                .child(
                    text_raw(title, bold(22.0, *TEXT).line_height(1.12).lines(2))
                        .align_center()
                        .margin(4.0, 0.0, 0.0, 0.0)
                        .offset(0.0, 8.0 * (1.0 - motion.title_progress))
                        .opacity(motion.title_progress.clamp(0.0, 1.0)),
                )
                .child_if(!description.is_empty(), || {
                    text_raw(description, font(12.0, *TEXT_SECONDARY).lines(2))
                        .align_center()
                        .offset(0.0, 5.0 * (1.0 - motion.metadata_progress))
                        .opacity(motion.metadata_progress.clamp(0.0, 1.0))
                })
                .child(
                    row()
                        .id(creator_id)
                        .gap(7.0)
                        .px(8.0)
                        .py(3.0)
                        .radius(14.0)
                        .align_center()
                        .bg(SURFACE_HOVER.with_alpha(0.70 * creator_lit))
                        .offset(0.0, 5.0 * (1.0 - motion.metadata_progress))
                        .opacity(motion.metadata_progress.clamp(0.0, 1.0))
                        .child(row().size(20.0, 20.0).radius(10.0).center().bg(*PILL_ACTIVE).child(text(creator_initial, bold(10.5, *TEXT))))
                        .child(text(creator_name, font(12.5, *TEXT))),
                )
                .child(text(meta_line, font(11.5, *TEXT_SECONDARY)).offset(0.0, 5.0 * (1.0 - motion.metadata_progress)).opacity(motion.metadata_progress.clamp(0.0, 1.0)))
                .child(text(count_line, font(11.5, *TEXT_TERTIARY)).offset(0.0, 5.0 * (1.0 - motion.metadata_progress)).opacity(motion.metadata_progress.clamp(0.0, 1.0)))
                .child_opt(created_line.map(|line| text(line, font(10.5, *TEXT_TERTIARY)).opacity(motion.metadata_progress.clamp(0.0, 1.0))))
                .child_if(is_mirrored, || text("Synced read-only from your device", font(10.5, *TEXT_TERTIARY))),
        )
        .child(actions_row);

    // compact bottom-left bento card: toggles cleanly between Stats and More like this via the Swap button
    let more_like_card = build_more_like_card(ui, covers, pid_str, snap, &mut state.show_more_like, &mut action);
    let compact_stats_card = if state.show_more_like {
        more_like_card
    } else {
        build_compact_stats_card(ui, &stats, rank_stat, activity)
    }
    .offset(0.0, 12.0 * (1.0 - motion.stats_progress))
    .opacity(motion.stats_progress.clamp(0.0, 1.0));

    // unified STICKY toolbar inside the right Tracks bento card
    let show_search = state.search_open || !state.search.is_empty();
    let search_widget = if show_search {
        let (field, _, _) = text_field(
            ui,
            id("pl-search"),
            &mut state.search,
            TextFieldOpts { placeholder: "Filter tracks", max_len: 80, height: 32.0, radius: 16.0, ..TextFieldOpts::default() },
        );
        let clear_lit = hover(ui, search_clear_id);
        row()
            .gap(6.0)
            .align_center()
            .child(div().w(if split { 196.0 } else { 140.0 }).no_shrink().child(field))
            .child(
                row()
                    .id(search_clear_id)
                    .size(28.0, 28.0)
                    .radius(14.0)
                    .center()
                    .bg(SURFACE_HOVER.with_alpha(0.5 + 0.5 * clear_lit))
                    .child(icon("close", 12.0, TEXT_SECONDARY.lerp(*TEXT, clear_lit))),
            )
    } else {
        let s_lit = hover(ui, search_open_id);
        row()
            .id(search_open_id)
            .size(32.0, 32.0)
            .radius(16.0)
            .center()
            .bg(SURFACE_HOVER.with_alpha(0.65 + 0.35 * s_lit))
            .stroke(1.0, *BORDER_SUBTLE)
            .child(icon("search", 13.0, TEXT_SECONDARY.lerp(*TEXT, s_lit)))
    };

    let f_lit = hover(ui, filter_btn_id);
    let filter_active = state.filter_open || state.filter != 0;
    let filter_btn = row()
        .id(filter_btn_id)
        .h(32.0)
        .px(11.0)
        .gap(5.0)
        .radius(16.0)
        .align_center()
        .bg(if filter_active { *PILL_ACTIVE } else { SURFACE_HOVER.with_alpha(0.65 + 0.35 * f_lit) })
        .stroke(1.0, if state.filter != 0 { ACCENT.with_alpha(0.45) } else { *BORDER_SUBTLE })
        .child(icon("swap", 12.0, if filter_active { *ACCENT } else { *TEXT_SECONDARY }))
        .child(text(if state.filter == 0 { "Filter" } else { FILTERS[state.filter] }, bold(11.5, if filter_active { *ACCENT } else { *TEXT })));

    let sel_lit = hover(ui, select_btn_id);
    let select_btn = row()
        .id(select_btn_id)
        .h(32.0)
        .px(12.0)
        .gap(6.0)
        .radius(16.0)
        .align_center()
        .bg(if state.selecting { *ACCENT } else { SURFACE_HOVER.with_alpha(0.65 + 0.35 * sel_lit) })
        .stroke(1.0, if state.selecting { *ACCENT } else { *BORDER_SUBTLE })
        .child(icon("check", 12.0, if state.selecting { *ACCENT_INK } else { *TEXT }))
        .child(text(if state.selecting { "Done" } else { "Select" }, bold(12.0, if state.selecting { *ACCENT_INK } else { *TEXT })));

    let is_filtered = !query.is_empty() || state.filter != 0;
    // 7-second Undo alert banner with standout danger styling and countdown bar
    let undo_banner = state.undo.as_ref().map(|u| {
        let rem = u.expires_at.saturating_duration_since(std::time::Instant::now()).as_secs_f32();
        let frac = (rem / UNDO_SECS).clamp(0.0, 1.0);
        let secs_left = rem.ceil() as usize;
        let u_lit = hover(ui, undo_btn_id);
        let c_lit = hover(ui, undo_close_id);
        let alert = Color::hex(0xff6b6b);
        let alert_soft = Color::hex(0xffb4ad);
        let alert_bg = Color::hex(0x2d1719);
        let alert_ink = Color::hex(0x1a0708);
        col()
            .w_full()
            .no_shrink()
            .radius(12.0)
            .clip()
            .bg(alert_bg)
            .stroke(1.0, alert.with_alpha(0.62))
            .child(
                row()
                    .w_full()
                    .pad(8.0, 12.0, 8.0, 10.0)
                    .align_center()
                    .justify_between()
                    .gap(10.0)
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(8.0)
                            .align_center()
                            .child(
                                row()
                                    .size(22.0, 22.0)
                                    .radius(11.0)
                                    .no_shrink()
                                    .center()
                                    .bg(alert.with_alpha(0.20))
                                    .child(icon("close", 10.5, alert_soft)),
                            )
                            .child(text(u.label.clone(), bold(12.0, Color::hex(0xfff1f0)).lines(1)).grow(1.0).min_w(0.0))
                            .child(
                                row()
                                    .h(20.0)
                                    .px(7.0)
                                    .radius(10.0)
                                    .no_shrink()
                                    .center()
                                    .bg(alert.with_alpha(0.18))
                                    .child(text(format!("{secs_left}s"), bold(11.0, alert_soft))),
                            ),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .no_shrink()
                            .align_center()
                            .child(
                                row()
                                    .id(undo_btn_id)
                                    .h(26.0)
                                    .px(13.0)
                                    .radius(13.0)
                                    .center()
                                    .bg(alert.lerp(Color::hex(0xff9494), u_lit))
                                    .child(text("Undo", bold(11.5, alert_ink))),
                            )
                            .child(
                                row()
                                    .id(undo_close_id)
                                    .size(24.0, 24.0)
                                    .radius(12.0)
                                    .center()
                                    .bg(alert.with_alpha(0.10 + 0.16 * c_lit))
                                    .child(icon("close", 11.0, alert_soft)),
                            ),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .h(3.0)
                    .bg(alert.with_alpha(0.18))
                    .child_if(frac > 0.005, || div().grow(frac).h(3.0).bg(alert))
                    .child_if(frac < 0.995, || div().grow((1.0 - frac).max(0.001)).h(3.0)),
            )
    });

    let tab_seg = |ui: &mut Ui, btn_id: Id, label: &'static str, tab: ContentTab| -> El<'a> {
        let active = state.content_tab == tab;
        let lit = hover(ui, btn_id);
        row()
            .id(btn_id)
            .h(24.0)
            .px(11.0)
            .no_shrink()
            .radius(12.0)
            .center()
            .bg(if active { *ACCENT } else { SURFACE_HOVER.with_alpha(0.45 * lit) })
            .child(text(label, if active { bold(11.5, *ACCENT_INK) } else { font(11.5, TEXT_SECONDARY.lerp(*TEXT, lit)) }))
    };
    let content_tabs = row()
        .h(30.0)
        .no_shrink()
        .pad(3.0, 3.0, 3.0, 3.0)
        .gap(2.0)
        .radius(15.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.05))
        .stroke(1.0, *BORDER_SUBTLE)
        .child(tab_seg(ui, tab_tracks_id, "Tracks", ContentTab::Tracks))
        .child(tab_seg(ui, tab_albums_id, "Albums", ContentTab::Albums))
        .child(tab_seg(ui, tab_artists_id, "Artists", ContentTab::Artists));

    let toolbar_row_1 = row()
        .w_full()
        .no_shrink()
        .align_center()
        .justify_between()
        .gap(10.0)
        .child(
            row()
                .gap(10.0)
                .align_center()
                .child(select_btn)
                .child(text(
                    if is_filtered {
                        format!("{} of {} tracks", visible_indices.len(), all_songs.len())
                    } else {
                        format!("{} tracks", all_songs.len())
                    },
                    font(12.0, *TEXT_TERTIARY),
                )),
        )
        .child(content_tabs)
        .child(row().gap(8.0).align_center().child(search_widget).child(filter_btn));

    // Row 2: Sort pills (single-line horizontal scroll on narrow widths so toolbar height stays stable) + view switcher
    let mut sort_pills = row().grow(1.0).min_w(0.0).gap(6.0).scroll_x(id("pl-sort-strip")).align_center();
    for (i, label) in SORTS.iter().enumerate() {
        let chip_id = id_at("pl-sort-chip", i);
        let lit = hover(ui, chip_id);
        let active = state.sort == i;
        let display = if active && i != 0 {
            if state.sort_desc { format!("{label} ↓") } else { format!("{label} ↑") }
        } else {
            (*label).to_string()
        };
        sort_pills = sort_pills.child(
            row()
                .id(chip_id)
                .h(26.0)
                .px(11.0)
                .no_shrink()
                .radius(13.0)
                .center()
                .bg(if active { *ACCENT } else { Color::WHITE.with_alpha(0.05 + 0.06 * lit) })
                .stroke(1.0, if active { *ACCENT } else { *BORDER_SUBTLE })
                .child(text(display, if active { bold(11.0, *ACCENT_INK).lines(1) } else { font(11.0, TEXT_SECONDARY.lerp(*TEXT, lit)).lines(1) })),
        );
    }

    let view_seg = |ui: &mut Ui, btn_id: Id, ico: &'static str, mode: ViewMode| -> El<'a> {
        let active = state.view_mode == mode;
        let lit = hover(ui, btn_id);
        row()
            .id(btn_id)
            .size(24.0, 22.0)
            .no_shrink()
            .radius(11.0)
            .center()
            .bg(if active { *ACCENT } else { SURFACE_HOVER.with_alpha(0.55 * lit) })
            .child(icon(ico, 11.0, if active { *ACCENT_INK } else { TEXT_SECONDARY.lerp(*TEXT, lit) }))
    };
    let view_switcher = row()
        .h(28.0)
        .no_shrink()
        .pad(3.0, 3.0, 3.0, 3.0)
        .gap(1.0)
        .radius(14.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.05))
        .stroke(1.0, *BORDER_SUBTLE)
        .child(view_seg(ui, view_comfort_id, "list", ViewMode::Comfort))
        .child(view_seg(ui, view_compact_id, "swap", ViewMode::Compact))
        .child(view_seg(ui, view_masonry_id, "grid", ViewMode::Masonry))
        .child(view_seg(ui, view_pinterest_id, "sparkles", ViewMode::Pinterest));

    let dir_lit = hover(ui, dir_toggle_id);
    let right_controls = row()
        .gap(6.0)
        .no_shrink()
        .align_center()
        .child_if(state.view_mode.is_grid(), || {
            row()
                .id(dir_toggle_id)
                .h(28.0)
                .px(9.0)
                .gap(4.0)
                .no_shrink()
                .radius(14.0)
                .align_center()
                .bg(if state.horizontal_grid { *PILL_ACTIVE } else { Color::WHITE.with_alpha(0.05 + 0.06 * dir_lit) })
                .stroke(1.0, if state.horizontal_grid { ACCENT.with_alpha(0.45) } else { *BORDER_SUBTLE })
                .child(icon(if state.horizontal_grid { "arrowRight" } else { "chevron" }, 11.0, if state.horizontal_grid { *ACCENT } else { *TEXT_SECONDARY }))
                .child(text(if state.horizontal_grid { "Horiz" } else { "Vert" }, bold(10.5, if state.horizontal_grid { *ACCENT } else { *TEXT_SECONDARY })))
        })
        .child(view_switcher);

    let toolbar_row_2 = row()
        .w_full()
        .no_shrink()
        .align_center()
        .justify_between()
        .gap(10.0)
        .child(sort_pills)
        .child(right_controls);

    let filter_strip = if state.filter_open {
        let mut strip = row().w_full().no_shrink().gap(6.0).wrap().align_center().child(text("Filter:", font(11.0, *TEXT_TERTIARY)).margin(0.0, 4.0, 0.0, 2.0));
        for (i, label) in FILTERS.iter().enumerate() {
            let fid = id_at("pl-filter-chip", i);
            let lit = hover(ui, fid);
            let active = state.filter == i;
            strip = strip.child(
                row()
                    .id(fid)
                    .h(24.0)
                    .px(10.0)
                    .radius(12.0)
                    .center()
                    .bg(if active { ACCENT.with_alpha(0.18) } else { Color::WHITE.with_alpha(0.04 + 0.05 * lit) })
                    .stroke(1.0, if active { ACCENT.with_alpha(0.45) } else { *BORDER_SUBTLE })
                    .child(text(*label, if active { bold(11.0, *ACCENT) } else { font(11.0, *TEXT_SECONDARY) })),
            );
        }
        Some(strip)
    } else {
        None
    };

    // batch action bar when multi-select is active
    let batch_bar = if state.selecting {
        let sel_count = visible_indices.iter().filter(|&&i| state.selected.contains(&all_songs[i].id)).count();
        let all_selected = !visible_indices.is_empty() && sel_count == visible_indices.len();
        let pill = |ui: &mut Ui, btn_id: Id, label: &'static str, ico: &'static str, enabled: bool, danger: bool| -> El<'a> {
            let lit = if enabled { hover(ui, btn_id) } else { 0.0 };
            let fg = if !enabled {
                *TEXT_TERTIARY
            } else if danger {
                Color::hex(0xff8a80)
            } else {
                *TEXT
            };
            row()
                .id(btn_id)
                .h(28.0)
                .px(10.0)
                .gap(5.0)
                .radius(14.0)
                .align_center()
                .bg(if danger && enabled { Color::hex(0xff5252).with_alpha(0.14 + 0.12 * lit) } else { SURFACE_HOVER.with_alpha(0.75 + 0.25 * lit) })
                .stroke(1.0, *BORDER_SUBTLE)
                .opacity(if enabled { 1.0 } else { 0.5 })
                .child(icon(ico, 11.5, fg))
                .child(text(label, bold(11.0, fg)))
        };
        let enabled = sel_count > 0;
        let all_lit = hover(ui, batch_all_id);
        let mut bar = row()
            .w_full()
            .no_shrink()
            .radius(12.0)
            .bg(ACCENT.with_alpha(0.08))
            .stroke(1.0, ACCENT.with_alpha(0.24))
            .pad(7.0, 10.0, 7.0, 10.0)
            .gap(8.0)
            .wrap()
            .align_center()
            .justify_between()
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(text(format!("{sel_count} selected"), bold(11.5, *ACCENT)))
                    .child(
                        row()
                            .id(batch_all_id)
                            .h(24.0)
                            .px(9.0)
                            .radius(12.0)
                            .center()
                            .bg(SURFACE_HOVER.with_alpha(0.5 + 0.5 * all_lit))
                            .child(text(if all_selected { "Clear" } else { "Select all" }, font(11.0, *TEXT))),
                    ),
            )
            .child(
                row()
                    .gap(6.0)
                    .wrap()
                    .align_center()
                    .child(pill(ui, batch_play_id, "Play", "play", enabled, false))
                    .child(pill(ui, batch_queue_id, "Queue", "queueMusic", enabled, false))
                    .child(pill(ui, batch_add_id, "Add to", "playlistAdd", enabled, false))
                    .child(pill(ui, batch_like_id, "Like", "heart", enabled, false))
                    .child_if(editable, || pill(ui, batch_remove_id, "Remove", "close", enabled, true)),
            );
        if state.add_picker_open && enabled {
            let mut picker = row()
                .w_full()
                .no_shrink()
                .radius(10.0)
                .bg(*PANEL)
                .stroke(1.0, *BORDER_SUBTLE)
                .pad(8.0, 10.0, 8.0, 10.0)
                .gap(6.0)
                .wrap()
                .align_center()
                .child(
                    row()
                        .id(batch_new_pl_id)
                        .h(26.0)
                        .px(10.0)
                        .gap(5.0)
                        .radius(13.0)
                        .align_center()
                        .bg(*ACCENT)
                        .child(icon("plus", 11.0, *ACCENT_INK))
                        .child(text("New playlist", bold(11.0, *ACCENT_INK))),
                );
            if let Some(s) = snap {
                for (k, pl) in s.playlists.iter().enumerate() {
                    let tid = id_at("pl-batch-target", k);
                    let tlit = hover(ui, tid);
                    picker = picker.child(
                        row()
                            .id(tid)
                            .h(26.0)
                            .px(10.0)
                            .radius(13.0)
                            .center()
                            .bg(SURFACE_HOVER.with_alpha(0.65 + 0.35 * tlit))
                            .stroke(1.0, *BORDER_SUBTLE)
                            .child(text(pl.name.clone(), font(11.0, *TEXT).lines(1))),
                    );
                }
            }
            bar = bar.child(picker);
        }
        Some(bar)
    } else {
        None
    };

    let sticky_toolbar = col()
        .w_full()
        .no_shrink()
        .pad(14.0, 16.0, 12.0, 16.0)
        .gap(10.0)
        .child(toolbar_row_1.offset(0.0, -6.0 * (1.0 - motion.toolbar_progress)).opacity(motion.toolbar_progress.clamp(0.0, 1.0)))
        .child(toolbar_row_2.offset(8.0 * (1.0 - motion.sorting_progress), 0.0).opacity(motion.sorting_progress.clamp(0.0, 1.0)))
        .child_opt(filter_strip)
        .child_opt(batch_bar)
        .child_opt(undo_banner);

    let list_id = state.active_list_id();
    let est_right_w = if split { (usable - left_w - BENTO_GAP - 28.0).max(200.0) } else { (usable - 28.0).max(200.0) };
    let right_inner_w = ui
        .rect(list_id)
        .map(|r| (r.w - 28.0).max(160.0))
        .filter(|&w| (w - est_right_w).abs() < 260.0)
        .unwrap_or(est_right_w);
    let toolbar_h = 97.0
        + if state.filter_open { 34.0 } else { 0.0 }
        + if state.selecting { 50.0 } else { 0.0 }
        + if state.selecting && state.add_picker_open { 46.0 } else { 0.0 };
    // use the actual laid-out viewport height from the previous frame so rows always fill 100% cleanly at any size
    let fallback_h = (area.h - frame.top - frame.bottom - toolbar_h - 24.0).max(240.0);
    let right_inner_h = ui
        .rect(list_id)
        .map(|r| r.h)
        .filter(|&h| h > 80.0)
        .unwrap_or(fallback_h);
    let scroll_list = if matches!(state.content_tab, ContentTab::Albums | ContentTab::Artists) {
        build_grouped_scroll(
            ui,
            covers,
            loaded,
            all_songs,
            &visible_indices,
            &query,
            state.filter,
            state.content_tab == ContentTab::Artists,
            state.view_mode,
            state.horizontal_grid,
            snap,
            list_id,
            right_inner_w,
            right_inner_h,
            &mut action,
        )
    } else if state.view_mode.is_grid() {
        build_masonry_scroll(
            ui,
            covers,
            loaded,
            all_songs,
            &visible_indices,
            &query,
            state.filter,
            is_liked,
            editable,
            state.view_mode == ViewMode::Pinterest,
            state.horizontal_grid,
            state.selecting,
            &mut state.selected,
            snap,
            playing,
            sounding,
            liked_ids,
            list_id,
            right_inner_w,
            right_inner_h,
            &pid,
            state.loading_more,
            &mut action,
        )
    } else {
        build_tracks_scroll(
            ui,
            covers,
            loaded,
            all_songs,
            &visible_indices,
            &query,
            state.filter,
            is_liked,
            editable,
            can_reorder,
            state.view_mode == ViewMode::Compact,
            state.selecting,
            &mut state.selected,
            playing,
            sounding,
            liked_ids,
            drag,
            list_id,
            area.h,
            &pid,
            state.loading_more,
            &mut action,
        )
    };

    let tracks_card_base = col()
        .w_full()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.84))
        .stroke(1.0, Color::WHITE.with_alpha(0.08 + 0.14 * (1.0 - motion.toolbar_progress)))
        .clip()
        .offset(10.0 * (1.0 - motion.toolbar_progress), 0.0)
        .opacity(motion.toolbar_progress.max(0.01).clamp(0.0, 1.0))
        .child(sticky_toolbar)
        .child(div().w_full().h(1.0).no_shrink().bg(*BORDER_SUBTLE))
        .child(scroll_list.opacity(motion.tracks_progress.clamp(0.0, 1.0)));
    let tracks_card = if split {
        tracks_card_base.h_full().min_h(0.0)
    } else {
        tracks_card_base.h((area.h * 0.68).max(380.0)).no_shrink()
    };

    if split {
        // left column has NO scrollbar and fills exact same height as right card
        let left_pane = col()
            .w(left_w)
            .no_shrink()
            .h_full()
            .gap(BENTO_GAP)
            .pad(frame.top, 0.0, frame.bottom, frame.content_x)
            .child(hero_card)
            .child(compact_stats_card);
        let right_pane = div()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .pad(frame.top, frame.gutter, frame.bottom, 0.0)
            .child(tracks_card);
        let root = row().w_full().h_full().gap(BENTO_GAP).child(left_pane).child(right_pane);
        (root, action)
    } else {
        let root = col()
            .scroll_y(id("pl-mobile-scroll"))
            .w_full()
            .h_full()
            .gap(BENTO_GAP)
            .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
            .child(hero_card)
            .child(compact_stats_card)
            .child(tracks_card);
        (root, action)
    }
}

fn clean_artist_names(song: &SongItem) -> String {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(song.artists.len());
    for a in &song.artists {
        let name = a.name.trim();
        if !name.is_empty() && seen.insert(name.to_lowercase()) {
            out.push(name);
        }
    }
    out.join(", ")
}

fn build_more_like_card<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    current_pid: &str,
    snap: Option<&LibrarySnapshot>,
    show_more_like: &mut bool,
    action: &mut Action,
) -> El<'a> {
    struct PlCard {
        id: String,
        name: String,
        meta: String,
        cover: Option<String>,
        is_liked: bool,
        rank: Option<usize>,
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut others: Vec<PlCard> = Vec::new();
    if let Some(sn) = snap {
        if current_pid != LOCAL_LIKED_ID && !sn.liked_songs.is_empty() && seen.insert(LOCAL_LIKED_ID.to_string()) {
            let count = sn.liked_songs.len();
            others.push(PlCard {
                id: LOCAL_LIKED_ID.to_string(),
                name: "Liked songs".to_string(),
                meta: if count == 1 { "1 track".into() } else { format!("{count} tracks") },
                cover: sn.liked_songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty()),
                is_liked: true,
                rank: sn.playlist_stats.get(LOCAL_LIKED_ID).filter(|r| r.rank > 0).map(|r| r.rank),
            });
        }
        for pl in sn.playlists.iter().chain(sn.device_playlists.iter()) {
            if pl.id == current_pid || !seen.insert(pl.id.clone()) {
                continue;
            }
            let count = pl.song_ids.len();
            let cover = pl
                .cover
                .clone()
                .filter(|u| !u.is_empty())
                .or_else(|| pl.covers.first().cloned().filter(|u| !u.is_empty()));
            let meta = if let Some(dev) = pl.device_name.as_deref() {
                format!("{dev} · {count}")
            } else if count == 1 {
                "1 track".to_string()
            } else {
                format!("{count} tracks")
            };
            others.push(PlCard {
                id: pl.id.clone(),
                name: pl.name.clone(),
                meta,
                cover,
                is_liked: false,
                rank: sn.playlist_stats.get(&pl.id).filter(|r| r.rank > 0).map(|r| r.rank),
            });
        }
    }

    let hdr_swap_id = id("pl-mlt-swap");
    if ui.clicked(hdr_swap_id) {
        *show_more_like = false;
    }
    let swap_lit = hover(ui, hdr_swap_id);

    let body = if others.is_empty() {
        row()
            .w_full()
            .h(120.0)
            .radius(11.0)
            .center()
            .bg(Color::WHITE.with_alpha(0.03))
            .stroke(1.0, *BORDER_SUBTLE)
            .pad(10.0, 14.0, 10.0, 14.0)
            .child(text("No other playlists yet.", font(12.0, *TEXT_SECONDARY)).align_center())
    } else {
        let mut shelf = row()
            .scroll_x(id("pl-mlt-scroll"))
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .pad(0.0, 4.0, 4.0, 4.0)
            .align_start();
        for (i, pl) in others.iter().enumerate() {
            let cid = id_at("pl-mlt-pl", i);
            let lit = hover(ui, cid);
            let press = bounce(ui, cid, 1.0, 0.96);
            if ui.clicked(cid) {
                *action = Action::OpenPlaylist(Opened {
                    id: CollectionId::Playlist(pl.id.clone()),
                    title: pl.name.clone(),
                    cover: pl.cover.clone(),
                });
            }
            let art = if let Some(url) = pl.cover.as_deref() {
                match covers.get(url, 86.0, 86.0) {
                    Some(img) => image(img).size(86.0, 86.0).radius(10.0).no_shrink(),
                    None => row()
                        .size(86.0, 86.0)
                        .radius(10.0)
                        .no_shrink()
                        .center()
                        .bg(if pl.is_liked { ACCENT.with_alpha(0.18) } else { Color::WHITE.with_alpha(0.06) })
                        .child(icon(if pl.is_liked { "heart" } else { "music" }, 22.0, if pl.is_liked { *ACCENT } else { *TEXT_TERTIARY })),
                }
            } else {
                row()
                    .size(86.0, 86.0)
                    .radius(10.0)
                    .no_shrink()
                    .center()
                    .bg(if pl.is_liked { ACCENT.with_alpha(0.18) } else { Color::WHITE.with_alpha(0.06) })
                    .child(icon(if pl.is_liked { "heart" } else { "music" }, 22.0, if pl.is_liked { *ACCENT } else { *TEXT_TERTIARY }))
            };
            let tile = col()
                .id(cid)
                .w(98.0)
                .no_shrink()
                .pad(6.0, 6.0, 7.0, 6.0)
                .gap(5.0)
                .radius(12.0)
                .bg(Color::WHITE.with_alpha(0.03 + 0.055 * lit))
                .stroke(1.0, if lit > 0.05 { ACCENT.with_alpha(0.32 * lit) } else { *BORDER_SUBTLE })
                .scale(press)
                .child(
                    div()
                        .size(86.0, 86.0)
                        .no_shrink()
                        .radius(10.0)
                        .clip()
                        .child(art)
                        .child_opt(pl.rank.map(|r| {
                            row()
                                .absolute(Some(5.0), None, None, Some(5.0))
                                .h(16.0)
                                .px(5.0)
                                .radius(8.0)
                                .center()
                                .bg(Color::BLACK.with_alpha(0.68))
                                .child(text(format!("#{r}"), bold(9.0, Color::WHITE)))
                        })),
                )
                .child(text(pl.name.clone(), bold(11.5, *TEXT).lines(1)))
                .child(text(pl.meta.clone(), font(10.0, *TEXT_SECONDARY).lines(1)));
            shelf = shelf.child(tile);
        }
        shelf
    };

    col()
        .w_full()
        .no_shrink()
        .clip()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(13.0, 14.0, 14.0, 14.0)
        .gap(9.0)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(text("More like this", bold(13.0, *TEXT)))
                .child(
                    row()
                        .id(hdr_swap_id)
                        .gap(4.0)
                        .px(7.0)
                        .h(22.0)
                        .radius(11.0)
                        .align_center()
                        .bg(SURFACE_HOVER.with_alpha(0.45 + 0.45 * swap_lit))
                        .child(icon("chart", 10.5, TEXT_SECONDARY.lerp(*ACCENT, swap_lit)))
                        .child(text("Stats", font(11.0, TEXT_SECONDARY.lerp(*ACCENT, swap_lit)))),
                ),
        )
        .child(body)
}

// compact 2x2 metric card with subtle icons and crisp typographic hierarchy
fn build_compact_stats_card<'a>(
    ui: &mut Ui,
    stats: &PlaylistStats,
    rank_stat: Option<&EntityStat>,
    activity: Option<&mochy_core::library::PlaylistActivity>,
) -> El<'a> {
    let card_id = id("pl-stats-card");
    let lit = hover(ui, card_id);
    let press = bounce(ui, card_id, 1.0, 0.985);
    let now = mochy_core::stats::now_epoch_ms();
    let last_str = stats
        .last_played_at
        .map(|t| mochy_core::stats::format_relative_time(t, now))
        .unwrap_or_else(|| "—".into());

    let tile = |ico: &'static str, label: &'static str, value: String, hi: bool| -> El<'a> {
        row()
            .grow(1.0)
            .min_w(0.0)
            .h(48.0)
            .radius(11.0)
            .bg(Color::WHITE.with_alpha(0.035))
            .stroke(1.0, *BORDER_SUBTLE)
            .pad(6.0, 10.0, 6.0, 10.0)
            .gap(8.0)
            .align_center()
            .child(
                row()
                    .size(26.0, 26.0)
                    .no_shrink()
                    .radius(8.0)
                    .center()
                    .bg(if hi { ACCENT.with_alpha(0.14) } else { Color::WHITE.with_alpha(0.05) })
                    .child(icon(ico, 12.0, if hi { *ACCENT } else { *TEXT_SECONDARY })),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(label, font(9.5, *TEXT_TERTIARY).lines(1)))
                    .child(text(value, bold(14.0, if hi { *ACCENT } else { *TEXT }).lines(1))),
            )
    };

    col()
        .id(card_id)
        .w_full()
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.lerp(*SURFACE_HOVER, lit * 0.45).with_alpha(0.88))
        .stroke(1.0, if lit > 0.05 { ACCENT.with_alpha(0.35 * lit + 0.15) } else { *BORDER_SUBTLE })
        .pad(13.0, 14.0, 14.0, 14.0)
        .gap(9.0)
        .scale(press)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(text("Stats", bold(13.0, *TEXT)))
                .child(
                    row()
                        .gap(4.0)
                        .align_center()
                        .child(text("Full stats", font(11.0, TEXT_SECONDARY.lerp(*ACCENT, lit))))
                        .child(icon("chevron", 10.5, TEXT_SECONDARY.lerp(*ACCENT, lit))),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(tile(
                    "chart",
                    "PLAYLIST RANK",
                    match rank_stat {
                        Some(rs) => format!("#{} · {}", rs.rank, rs.tier),
                        None => "—".into(),
                    },
                    rank_stat.is_some(),
                ))
                .child(tile("play", "TOTAL PLAYS", format_num(stats.total_plays), false)),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(tile("clock", "LISTENING TIME", mochy_core::stats::format_short_duration(stats.total_listen_ms), false))
                .child(tile("music", "LAST PLAYED", last_str, false)),
        )
        .child_opt(activity.filter(|ac| ac.visits > 0 || ac.in_playlist_plays > 0).map(|ac| {
            row()
                .w_full()
                .justify_between()
                .pad(2.0, 2.0, 0.0, 2.0)
                .child(text(format!("{} visits", format_num(ac.visits)), font(10.5, *TEXT_TERTIARY)))
                .child(text(format!("{} played here", format_num(ac.in_playlist_plays)), font(10.5, *TEXT_TERTIARY)))
        }))
}

// dedicated full playlist analytics screen powered by mochy_core::playlist_analytics
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn build_full_stats_screen<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    frame: &Frame,
    title: &'a str,
    analytics: Option<&PlaylistAnalytics>,
    activity: Option<&mochy_core::library::PlaylistActivity>,
    loading: bool,
    attribution: AttributionMode,
    morph: f32,
    back_id: Id,
    action: &mut Action,
) -> El<'a> {
    let m = morph.clamp(0.0, 1.0);
    let ease_out = |x: f32| 1.0 - (1.0 - x).powi(3);
    let seg = |a: f32, b: f32| ease_out(((m - a) / (b - a).max(0.001)).clamp(0.0, 1.0));
    let chart_fill = seg(0.18, 0.96);
    let usable = (frame.width - frame.content_x - frame.gutter).max(260.0);
    let wide = usable >= 780.0;

    let back_lit = hover(ui, back_id);
    let back_btn = row()
        .id(back_id)
        .h(34.0)
        .px(14.0)
        .gap(7.0)
        .no_shrink()
        .radius(17.0)
        .align_center()
        .bg(SURFACE.lerp(*SURFACE_HOVER, back_lit))
        .stroke(1.0, *BORDER_SUBTLE)
        .child(icon("arrowLeft", 13.0, *TEXT))
        .child(text("Back to playlist", bold(13.0, *TEXT).lines(1)));

    let header = row()
        .w_full()
        .no_shrink()
        .align_center()
        .justify_between()
        .gap(12.0)
        .wrap()
        .child(
            row()
                .gap(14.0)
                .align_center()
                .child(back_btn)
                .child(
                    col()
                        .gap(2.0)
                        .child(text("PLAYLIST ANALYTICS", font(10.5, *ACCENT).lines(1)))
                        .child(text_raw(title, bold(22.0, *TEXT).lines(1))),
                ),
        )
        .child_opt(analytics.filter(|a| a.rank > 0).map(|a| {
            let pct_label = a.percentile.map(|p| format!("Top {:.0}%", p.max(1.0))).unwrap_or_default();
            row()
                .h(32.0)
                .px(14.0)
                .no_shrink()
                .radius(16.0)
                .align_center()
                .bg(ACCENT.with_alpha(0.16))
                .stroke(1.0, ACCENT.with_alpha(0.38))
                .child(text(
                    if pct_label.is_empty() {
                        format!("#{} of {} · {} Tier", a.rank, a.total_ranked_playlists, a.tier)
                    } else {
                        format!("#{} of {} · {} · {}", a.rank, a.total_ranked_playlists, a.tier, pct_label)
                    },
                    bold(12.0, *ACCENT).lines(1),
                ))
        }));

    let Some(a) = analytics else {
        return col()
            .scroll_y(id("pl-full-stats-scroll"))
            .w_full()
            .h_full()
            .gap(BENTO_GAP)
            .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
            .child(header)
            .child(
                row()
                    .w_full()
                    .h(180.0)
                    .radius(CARD_RADIUS)
                    .bg(SURFACE.with_alpha(0.86))
                    .stroke(1.0, *BORDER_SUBTLE)
                    .center()
                    .child(text(
                        if loading { "Computing playlist analytics…" } else { "No analytics available yet." },
                        font(13.5, *TEXT_SECONDARY),
                    )),
            );
    };

    let now = mochy_core::stats::now_epoch_ms();
    let last_str = a.last_played_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
    let first_str = a.first_played_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
    let created_str = a.created_at.map(epoch_ms_full_date).unwrap_or_else(|| "—".into());
    let actual_pct = if a.total_listen_ms > 0 {
        ((a.actual_listen_ms as f32 / a.total_listen_ms as f32) * 100.0).round() as usize
    } else {
        0
    };

    let metric_card = |label: &'static str, value: String, sub_label: String, hi: bool| -> El<'a> {
        col()
            .grow(1.0)
            .min_w(0.0)
            .h(108.0)
            .justify_center()
            .radius(CARD_RADIUS)
            .bg(if hi { ACCENT.with_alpha(0.11) } else { SURFACE.with_alpha(0.88) })
            .stroke(1.0, if hi { ACCENT.with_alpha(0.32) } else { *BORDER_SUBTLE })
            .pad(14.0, 16.0, 14.0, 16.0)
            .gap(4.0)
            .child(text(label, font(10.0, *TEXT_TERTIARY).lines(1)))
            .child(text(value, bold(22.0, if hi { *ACCENT } else { *TEXT }).lines(1)))
            .child(text(sub_label, font(11.0, *TEXT_SECONDARY).lines(1)))
    };

    let top_metrics = if wide {
        row()
            .w_full()
            .no_shrink()
            .gap(BENTO_GAP)
            .child(metric_card(
                "PLAYLIST RANK",
                if a.rank > 0 { format!("#{} of {}", a.rank, a.total_ranked_playlists) } else { "—".into() },
                if a.rank > 0 { format!("{} · {}", a.tier, a.tier_hint) } else { "Local & synced playlists".into() },
                a.rank > 0,
            ))
            .child(metric_card("AFFINITY SCORE", format!("{:.1}", a.score), "Plays here + Visits + Recency + Base".into(), false))
            .child(metric_card("TOTAL PLAYS", format_num(a.total_plays), format!("{} heard · {} unplayed", a.played_count, a.unplayed_tracks), false))
            .child(metric_card(
                "LISTENING TIME",
                mochy_core::stats::format_short_duration(a.total_listen_ms),
                format!("{} runtime · {actual_pct}% actual", format_runtime(a.total_runtime_secs)),
                false,
            ))
    } else {
        col()
            .w_full()
            .no_shrink()
            .gap(BENTO_GAP)
            .child(
                row()
                    .w_full()
                    .gap(BENTO_GAP)
                    .child(metric_card(
                        "PLAYLIST RANK",
                        if a.rank > 0 { format!("#{} of {}", a.rank, a.total_ranked_playlists) } else { "—".into() },
                        if a.rank > 0 { format!("{} · {}", a.tier, a.tier_hint) } else { "Unranked".into() },
                        a.rank > 0,
                    ))
                    .child(metric_card("AFFINITY SCORE", format!("{:.1}", a.score), "Plays here + Visits + Recency + Base".into(), false)),
            )
            .child(
                row()
                    .w_full()
                    .gap(BENTO_GAP)
                    .child(metric_card("TOTAL PLAYS", format_num(a.total_plays), format!("{} heard · {} unplayed", a.played_count, a.unplayed_tracks), false))
                    .child(metric_card(
                        "LISTENING TIME",
                        mochy_core::stats::format_short_duration(a.total_listen_ms),
                        format!("{} runtime · {actual_pct}% actual", format_runtime(a.total_runtime_secs)),
                        false,
                    )),
            )
    };

    let overview_card = {
        let gauge = |label: &'static str, right_val: String, pct: f32, tint: Color| -> El<'a> {
            let p = (pct.clamp(0.0, 1.0)) * chart_fill;
            col()
                .w_full()
                .gap(5.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .align_center()
                        .child(text(label, font(11.5, *TEXT_SECONDARY).lines(1)))
                        .child(text(right_val, bold(11.5, *TEXT).lines(1))),
                )
                .child(
                    row()
                        .w_full()
                        .h(8.0)
                        .radius(4.0)
                        .bg(Color::WHITE.with_alpha(0.07))
                        .clip()
                        .child_if(p > 0.005, || div().grow(p).h(8.0).radius(4.0).bg(tint))
                        .child_if(p < 0.995, || div().grow((1.0 - p).max(0.001)).h(8.0)),
                )
        };
        let chip = |k: &'static str, v: String| -> El<'a> {
            col()
                .grow(1.0)
                .min_w(0.0)
                .h(46.0)
                .justify_center()
                .radius(10.0)
                .bg(Color::WHITE.with_alpha(0.035))
                .stroke(1.0, *BORDER_SUBTLE)
                .pad(6.0, 10.0, 6.0, 10.0)
                .gap(1.0)
                .child(text(k, font(9.0, *TEXT_TERTIARY).lines(1)))
                .child(text(v, bold(12.5, *TEXT).lines(1)))
        };
        let comp = a.avg_completion_pct.unwrap_or(0.0);
        let short_s = a.shortest.as_ref().map(|(_, d)| clock(*d)).unwrap_or_else(|| "—".into());
        let long_s = a.longest.as_ref().map(|(_, d)| clock(*d)).unwrap_or_else(|| "—".into());
        col()
            .grow(1.0)
            .min_w(0.0)
            .h(258.0)
            .no_shrink()
            .radius(CARD_RADIUS)
            .bg(SURFACE.with_alpha(0.88))
            .stroke(1.0, *BORDER_SUBTLE)
            .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
            .justify_between()
            .child(
                row()
                    .w_full()
                    .align_center()
                    .justify_between()
                    .child(text("Playlist Vitals", bold(14.0, *TEXT)))
                    .child(text(format!("{} tracks", a.total_tracks), font(11.0, *TEXT_TERTIARY))),
            )
            .child(
                col()
                    .w_full()
                    .gap(11.0)
                    .child(gauge("Coverage", format!("{}/{} ({}%)", a.played_count, a.total_tracks, a.coverage_pct), a.coverage_pct as f32 / 100.0, *ACCENT))
                    .child(gauge("Artist diversity", format!("{} ({:.0}%)", a.unique_artists, a.artist_diversity_pct), a.artist_diversity_pct / 100.0, Color::hex(0x64d2ff)))
                    .child(gauge("Avg completion", format!("{comp:.0}%"), comp / 100.0, Color::hex(0x30d158)))
                    .child(gauge("Liked ratio", format!("{} ({}%)", a.liked_count, a.liked_pct), a.liked_pct as f32 / 100.0, Color::hex(0xff6b81))),
            )
            .child(
                row()
                    .w_full()
                    .gap(7.0)
                    .child(chip("ALBUMS", format_num(a.unique_albums)))
                    .child(chip("PLAYS/TRK", format!("{:.2}", a.avg_plays_per_track)))
                    .child(chip("AVG LEN", clock(a.avg_track_secs)))
                    .child(chip("RANGE", format!("{short_s}–{long_s}"))),
            )
    };

    // Interactive 14-day equalizer bar chart (right half, exact matching 258px height!)
    let recent_days: Vec<&mochy_core::playlist_analytics::HeatmapDay> = a.heatmap.iter().rev().take(14).rev().collect();
    let max_recent = recent_days.iter().map(|d| d.plays).max().unwrap_or(0).max(1) as f32;
    let mut hovered_bar: Option<(usize, usize, i64)> = None;
    let mut bars_row = row().w_full().h(132.0).gap(6.0).align_end();
    for (i, d) in recent_days.iter().enumerate() {
        let bid = id_at("pl-eq-bar", i);
        let lit = hover(ui, bid);
        if lit > 0.2 {
            hovered_bar = Some((i, d.plays, d.listen_ms));
        }
        let h_frac = if d.plays == 0 { 0.0 } else { (d.plays as f32 / max_recent).clamp(0.08, 1.0) };
        let bar_stagger = seg(0.12 + i as f32 * 0.035, 0.56 + i as f32 * 0.035);
        let bar_h = if d.plays == 0 { 6.0 } else { (h_frac * 124.0 * bar_stagger).round().max(8.0) };
        let bar_col = if d.plays == 0 {
            Color::WHITE.with_alpha(0.07 + 0.08 * lit)
        } else {
            ACCENT.with_alpha(0.55 + 0.45 * h_frac.max(lit))
        };
        bars_row = bars_row.child(
            col()
                .id(bid)
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .justify_end()
                .align_center()
                .child(div().w_full().h(bar_h).radius(6.0).bg(bar_col).scale(1.0 + 0.04 * lit)),
        );
    }
    let bar_readout = match hovered_bar {
        Some((_, p, ms)) if p > 0 => format!("{p} plays · {}", mochy_core::stats::format_short_duration(ms)),
        Some(_) => "No plays that day".into(),
        None => match (&a.most_active_day_label, a.most_active_day_plays) {
            (Some(d), p) if p > 0 => format!("Peak: {d} ({p})"),
            _ => "Hover a bar".into(),
        },
    };
    let coverage_card = col()
        .grow(1.0)
        .min_w(0.0)
        .h(258.0)
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .justify_between()
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .gap(8.0)
                .child(text("Last 14 Days", bold(14.0, *TEXT)))
                .child(text(bar_readout, bold(11.5, *ACCENT).lines(1))),
        )
        .child(bars_row)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text(format!("{} active days · {:.1} avg/day", a.active_days, a.avg_plays_per_active_day), font(11.0, *TEXT_SECONDARY).lines(1)))
                .child(text(format!("Last {last_str} · Since {created_str}"), font(11.0, *TEXT_TERTIARY).lines(1))),
        );

    // Full-width interactive 16-week Listening Activity Heatmap (zero empty right space!)
    let max_day_plays = a.heatmap.iter().map(|d| d.plays).max().unwrap_or(0).max(1) as f32;
    let mut hovered_hm: Option<(usize, i64)> = None;
    let mut hm_cols = row().w_full().no_shrink().gap(5.0);
    for (w_idx, week) in a.heatmap.chunks(7).enumerate() {
        let mut wk = col().grow(1.0).min_w(0.0).gap(5.0);
        for (d_idx, day) in week.iter().enumerate() {
            let cid = id_at("pl-hm-cell", w_idx * 7 + d_idx);
            let lit = hover(ui, cid);
            if lit > 0.2 {
                hovered_hm = Some((day.plays, day.listen_ms));
            }
            let level = if day.plays == 0 {
                0.0
            } else {
                (day.plays as f32 / max_day_plays).clamp(0.20, 1.0)
            };
            let cell_color = if level == 0.0 {
                Color::WHITE.with_alpha(0.055 + 0.08 * lit)
            } else {
                ACCENT.with_alpha((0.26 + 0.74 * level).min(1.0))
            };
            wk = wk.child(div().id(cid).w_full().h(16.0).no_shrink().radius(4.0).bg(cell_color).scale(1.0 + 0.10 * lit));
        }
        hm_cols = hm_cols.child(wk);
    }
    let hm_readout = match hovered_hm {
        Some((0, _)) => "No plays on this day".into(),
        Some((p, ms)) => format!("{p} plays · {}", mochy_core::stats::format_short_duration(ms)),
        None => format!("First played {first_str} · Hover any day"),
    };
    let heatmap_card = col()
        .w_full()
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .gap(8.0)
                .wrap()
                .child(row().gap(10.0).align_center().child(text("Listening Activity (16 Weeks)", bold(14.0, *TEXT))).child(text(hm_readout, font(11.5, *ACCENT).lines(1))))
                .child(
                    row()
                        .gap(5.0)
                        .align_center()
                        .child(text("Less", font(10.5, *TEXT_TERTIARY)))
                        .child(div().size(10.0, 10.0).radius(3.0).bg(Color::WHITE.with_alpha(0.06)))
                        .child(div().size(10.0, 10.0).radius(3.0).bg(ACCENT.with_alpha(0.32)))
                        .child(div().size(10.0, 10.0).radius(3.0).bg(ACCENT.with_alpha(0.62)))
                        .child(div().size(10.0, 10.0).radius(3.0).bg(*ACCENT))
                        .child(text("More", font(10.5, *TEXT_TERTIARY))),
                ),
        )
        .child(hm_cols);

    // Interactive Listening Distribution bar (hover any slice!)
    let top1_w = (a.top1_share_pct / 100.0).clamp(0.0, 1.0);
    let top2_5_pct = (a.top5_share_pct - a.top1_share_pct).max(0.0);
    let top2_5_w = (top2_5_pct / 100.0).clamp(0.0, 1.0);
    let rest_w = (a.rest_share_pct / 100.0).clamp(0.0, 1.0);
    let d1_lit = hover(ui, id("pl-dist-1"));
    let d2_lit = hover(ui, id("pl-dist-2"));
    let d3_lit = hover(ui, id("pl-dist-3"));
    let dist_card = col()
        .w_full()
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(text("Listening Distribution", bold(14.0, *TEXT)))
                .child(text(
                    if d1_lit > 0.2 {
                        format!("Top 1 holds {:.0}% of all plays", a.top1_share_pct)
                    } else if d2_lit > 0.2 {
                        format!("Tracks 2–5 hold {:.0}% of all plays", top2_5_pct)
                    } else if d3_lit > 0.2 {
                        format!("Remaining tracks hold {:.0}% of plays", a.rest_share_pct)
                    } else {
                        "Hover a segment to inspect".into()
                    },
                    font(11.5, *ACCENT).lines(1),
                )),
        )
        .child(
            row()
                .w_full()
                .h(16.0)
                .radius(8.0)
                .bg(Color::WHITE.with_alpha(0.06))
                .clip()
                .child_if(top1_w > 0.005, || div().id(id("pl-dist-1")).grow(top1_w).h(16.0).bg(ACCENT.with_alpha(0.82 + 0.18 * d1_lit)))
                .child_if(top2_5_w > 0.005, || div().id(id("pl-dist-2")).grow(top2_5_w).h(16.0).bg(Color::hex(0x64d2ff).with_alpha(0.68 + 0.32 * d2_lit)))
                .child_if(rest_w > 0.005, || div().id(id("pl-dist-3")).grow(rest_w).h(16.0).bg(Color::WHITE.with_alpha(0.18 + 0.18 * d3_lit))),
        )
        .child(
            row()
                .w_full()
                .gap(16.0)
                .wrap()
                .child(row().gap(6.0).align_center().child(div().size(8.0, 8.0).radius(4.0).bg(*ACCENT)).child(text(format!("Top 1: {:.0}%", a.top1_share_pct), font(11.5, *TEXT_SECONDARY))))
                .child(row().gap(6.0).align_center().child(div().size(8.0, 8.0).radius(4.0).bg(Color::hex(0x64d2ff))).child(text(format!("Top 2–5: {:.0}%", top2_5_pct), font(11.5, *TEXT_SECONDARY))))
                .child(row().gap(6.0).align_center().child(div().size(8.0, 8.0).radius(4.0).bg(Color::WHITE.with_alpha(0.28))).child(text(format!("Remaining: {:.0}%", a.rest_share_pct), font(11.5, *TEXT_SECONDARY)))),
        );

    // Symmetrical 148px Most Played & Most Skipped cards
    let most_played_card = col()
        .grow(1.0)
        .min_w(0.0)
        .h(148.0)
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .justify_between()
        .child(text("Most Played Track", bold(14.0, *TEXT)))
        .child(match &a.most_played {
            Some(tp) => {
                let mp_id = id("pl-full-mp");
                let lit = hover(ui, mp_id);
                if ui.clicked(mp_id) {
                    *action = Action::Play(vec![tp.song.clone()], 0);
                }
                let thumb = covers.get(&tp.song.thumbnail, 56.0, 56.0);
                let comp = tp.avg_completion_pct.map(|p| format!(" · {p:.0}% avg")).unwrap_or_default();
                row()
                    .id(mp_id)
                    .w_full()
                    .gap(14.0)
                    .pad(10.0, 12.0, 10.0, 12.0)
                    .radius(14.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.04 + 0.06 * lit))
                    .stroke(1.0, if lit > 0.1 { ACCENT.with_alpha(0.45 * lit) } else { *BORDER_SUBTLE })
                    .child(div().size(56.0, 56.0).no_shrink().radius(10.0).bg(*SURFACE_HOVER).clip().child_opt(thumb.map(|t| image(t).size(56.0, 56.0))))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(text(tp.song.title.clone(), bold(14.5, *TEXT).lines(1)))
                            .child(text(clean_artist_names(&tp.song), font(12.0, *TEXT_SECONDARY).lines(1)))
                            .child(text(format!("{} plays · {}{comp}", tp.plays, mochy_core::stats::format_short_duration(tp.listen_ms)), bold(11.5, *ACCENT).lines(1))),
                    )
            }
            None => text("No plays recorded in this playlist yet.", font(12.5, *TEXT_TERTIARY)),
        });

    let max_skips = a.most_skipped.first().map_or(1, |s| s.skips).max(1) as f32;
    let mut skipped_card = col()
        .grow(1.0)
        .min_w(0.0)
        .h(148.0)
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(8.0)
        .child(text("Most Skipped Tracks", bold(14.0, *TEXT)));
    if a.most_skipped.is_empty() {
        skipped_card = skipped_card.child(
            row()
                .grow(1.0)
                .w_full()
                .center()
                .child(text("Clean streak — no skips recorded!", font(12.5, Color::hex(0x30d158)))),
        );
    } else {
        for sk in a.most_skipped.iter().take(3) {
            let frac = (sk.skips as f32 / max_skips).clamp(0.08, 1.0);
            skipped_card = skipped_card.child(
                col()
                    .w_full()
                    .gap(3.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .gap(10.0)
                            .child(text(sk.song.title.clone(), font(12.0, *TEXT).lines(1)).grow(1.0).min_w(0.0))
                            .child(text(format!("{} skips", sk.skips), bold(11.0, Color::hex(0xff8a80)).lines(1)).no_shrink()),
                    )
                    .child(
                        row()
                            .w_full()
                            .h(5.0)
                            .radius(2.5)
                            .bg(Color::WHITE.with_alpha(0.06))
                            .clip()
                            .child(div().grow(frac).h(5.0).radius(2.5).bg(Color::hex(0xff6b81)))
                            .child_if(frac < 0.995, || div().grow((1.0 - frac).max(0.001)).h(5.0)),
                    ),
            );
        }
    }

    // Top Artists with explicit attribution mode switcher (Fractional | Primary | Full)
    let attr_pill = |ui: &mut Ui, btn_id: Id, label: &'static str, mode: AttributionMode| -> El<'a> {
        let active = attribution == mode;
        let lit = hover(ui, btn_id);
        row()
            .id(btn_id)
            .h(22.0)
            .px(8.0)
            .no_shrink()
            .radius(11.0)
            .center()
            .bg(if active { *ACCENT } else { Color::WHITE.with_alpha(0.05 + 0.05 * lit) })
            .child(text(label, if active { bold(10.0, *ACCENT_INK).lines(1) } else { font(10.0, *TEXT_SECONDARY).lines(1) }))
    };
    let artists = a.artists_for(attribution);
    let max_art = artists.first().map(|x| if x.plays_weighted > 0.0 { x.plays_weighted } else { x.unique_tracks as f32 }).unwrap_or(1.0).max(1.0);
    let mut artists_card = col()
        .grow(1.0)
        .min_w(0.0)
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .gap(8.0)
                .wrap()
                .child(text("Top Artists", bold(14.0, *TEXT)))
                .child(
                    row()
                        .gap(4.0)
                        .no_shrink()
                        .child(attr_pill(ui, id("pl-attr-frac"), "Fractional", AttributionMode::Fractional))
                        .child(attr_pill(ui, id("pl-attr-prim"), "Primary", AttributionMode::Primary))
                        .child(attr_pill(ui, id("pl-attr-full"), "Full", AttributionMode::Full)),
                ),
        );
    for (idx, ar) in artists.iter().enumerate() {
        let val = if ar.plays_weighted > 0.0 { ar.plays_weighted } else { ar.unique_tracks as f32 };
        let frac = (val / max_art).clamp(0.05, 1.0);
        let play_str = if ar.plays_weighted == ar.plays_weighted.round() {
            format!("{:.0}", ar.plays_weighted)
        } else {
            format!("{:.1}", ar.plays_weighted)
        };
        let label = format!("{play_str} plays · {} trk · {}", ar.unique_tracks, mochy_core::stats::format_short_duration(ar.listen_ms));
        artists_card = artists_card.child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .gap(10.0)
                        .child(
                            row()
                                .gap(8.0)
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(format!("#{}", idx + 1), bold(11.5, *TEXT_TERTIARY)).no_shrink())
                                .child(text(ar.name.clone(), font(12.5, *TEXT).lines(1)).grow(1.0).min_w(0.0)),
                        )
                        .child(text(label, font(10.5, *TEXT_SECONDARY).lines(1)).no_shrink()),
                )
                .child(
                    row()
                        .w_full()
                        .h(6.0)
                        .radius(3.0)
                        .bg(Color::WHITE.with_alpha(0.07))
                        .clip()
                        .child(div().grow(frac).h(6.0).radius(3.0).bg(ACCENT.with_alpha(0.88)))
                        .child_if(frac < 0.995, || div().grow((1.0 - frac).max(0.001)).h(6.0)),
                ),
        );
    }

    // Top Albums (keyed by album.id + primary artist)
    let max_alb = a.top_albums.first().map(|x| if x.plays > 0 { x.plays } else { x.unique_tracks }).unwrap_or(1).max(1) as f32;
    let mut albums_card = col()
        .grow(1.0)
        .min_w(0.0)
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, *BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(10.0)
        .child(text("Top Albums", bold(14.0, *TEXT)));
    for (idx, al) in a.top_albums.iter().enumerate() {
        let val = if al.plays > 0 { al.plays } else { al.unique_tracks } as f32;
        let frac = (val / max_alb).clamp(0.05, 1.0);
        let title_str = if al.artist.is_empty() { al.name.clone() } else { format!("{} · {}", al.name, al.artist) };
        let label = format!("{} plays · {} trk", al.plays, al.unique_tracks);
        albums_card = albums_card.child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .gap(10.0)
                        .child(
                            row()
                                .gap(8.0)
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(format!("#{}", idx + 1), bold(11.5, *TEXT_TERTIARY)).no_shrink())
                                .child(text(title_str, font(12.5, *TEXT).lines(1)).grow(1.0).min_w(0.0)),
                        )
                        .child(text(label, font(10.5, *TEXT_SECONDARY).lines(1)).no_shrink()),
                )
                .child(
                    row()
                        .w_full()
                        .h(6.0)
                        .radius(3.0)
                        .bg(Color::WHITE.with_alpha(0.07))
                        .clip()
                        .child(div().grow(frac).h(6.0).radius(3.0).bg(ACCENT.with_alpha(0.88)))
                        .child_if(frac < 0.995, || div().grow((1.0 - frac).max(0.001)).h(6.0)),
                ),
        );
    }

    let pair = |left: El<'a>, right: El<'a>| -> El<'a> {
        if wide {
            row().w_full().no_shrink().gap(BENTO_GAP).child(left).child(right)
        } else {
            col().w_full().no_shrink().gap(BENTO_GAP).child(left).child(right)
        }
    };

    let visits_card = activity.map(|ac| {
        let last_v = ac.last_visited_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
        let last_p = ac.last_in_playlist_play_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
        let share = if a.total_plays > 0 {
            ((ac.in_playlist_plays as f32 / a.total_plays as f32) * 100.0).min(100.0).round() as usize
        } else {
            0
        };
        let stat_box = |label: &'static str, val: String| -> El<'a> {
            col()
                .grow(1.0)
                .min_w(0.0)
                .h(54.0)
                .justify_center()
                .radius(11.0)
                .bg(Color::WHITE.with_alpha(0.035))
                .stroke(1.0, *BORDER_SUBTLE)
                .pad(8.0, 12.0, 8.0, 12.0)
                .gap(2.0)
                .child(text(label, font(9.5, *TEXT_TERTIARY).lines(1)))
                .child(text(val, bold(14.5, *TEXT).lines(1)))
        };
        col()
            .w_full()
            .no_shrink()
            .radius(CARD_RADIUS)
            .bg(SURFACE.with_alpha(0.88))
            .stroke(1.0, *BORDER_SUBTLE)
            .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .align_center()
                    .child(text("In-Playlist Activity", bold(14.0, *TEXT)))
                    .child(text(format!("{share}% of plays started here"), bold(11.5, *ACCENT))),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(stat_box("VISITS", format_num(ac.visits)))
                    .child(stat_box("PLAYED HERE", format_num(ac.in_playlist_plays)))
                    .child(stat_box("LAST VISIT", last_v))
                    .child(stat_box("LAST PLAY HERE", last_p)),
            )
    });

    col()
        .scroll_y(id("pl-full-stats-scroll"))
        .w_full()
        .h_full()
        .gap(BENTO_GAP)
        .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
        .scale(0.95 + 0.05 * ease_out(m))
        .opacity(ease_out(m).max(0.01))
        .child(header)
        .child(top_metrics)
        .child_opt(visits_card)
        .child(pair(overview_card, coverage_card))
        .child(heatmap_card)
        .child(dist_card)
        .child(pair(most_played_card, skipped_card))
        .child(pair(artists_card, albums_card))
}

fn build_cover<'a>(
    covers: &mut Covers<'_>,
    pid: &'a str,
    title: &'a str,
    collection: Option<&'a Collection>,
    fallback_cover: Option<&'a str>,
    songs: &'a [SongItem],
    size: f32,
) -> El<'a> {
    let raw_choice = collection.and_then(|c| c.cover_choice.as_deref());
    if let Some(choice) = parse_cover_choice(raw_choice) {
        return match choice {
            CoverChoice::Generated(style) => {
                let seed_art = songs.first().map(|s| s.thumbnail.as_str()).filter(|u| !u.is_empty());
                artwork::artwork(covers, Art::Generated { drawn: style, title, seed: pid, artwork: seed_art }, Shape::Rounded(16.0), size, size)
            }
            CoverChoice::Picked(_) => {
                let path = raw_choice.map(str::trim).unwrap_or("");
                artwork::artwork(covers, Art::Custom(path), Shape::Rounded(16.0), size, size)
            }
        };
    }

    let mut collage: Vec<&str> = Vec::with_capacity(4);
    for s in songs {
        let u = s.thumbnail.as_str();
        if !u.is_empty() && !collage.contains(&u) {
            collage.push(u);
            if collage.len() == 4 {
                break;
            }
        }
    }
    if collage.len() == 4 {
        let half = size * 0.5;
        let cell = |covers: &mut Covers<'_>, url: &str| -> El<'a> {
            match covers.get(url, half, half) {
                Some(tex) => image(tex).size(half, half).no_shrink(),
                None => div().size(half, half).no_shrink().bg(*SURFACE_HOVER),
            }
        };
        let t0 = cell(covers, collage[0]);
        let t1 = cell(covers, collage[1]);
        let t2 = cell(covers, collage[2]);
        let t3 = cell(covers, collage[3]);
        return col()
            .size(size, size)
            .no_shrink()
            .radius(16.0)
            .clip()
            .stroke(1.0, *BORDER_SUBTLE)
            .child(row().size(size, half).child(t0).child(t1))
            .child(row().size(size, half).child(t2).child(t3));
    }

    let url = collection.and_then(|c| c.cover.as_deref()).or(fallback_cover);
    match url.and_then(|u| covers.get(u, size, size)) {
        Some(tex) => image(tex).size(size, size).no_shrink().radius(16.0).stroke(1.0, *BORDER_SUBTLE),
        None => row()
            .size(size, size)
            .no_shrink()
            .radius(16.0)
            .center()
            .bg(*SURFACE_HOVER)
            .stroke(1.0, *BORDER_SUBTLE)
            .child(icon("music", 36.0, *TEXT_SECONDARY)),
    }
}

// unified Masonry (captioned) + Pinterest (frameless listen-time-sized) grid with Vertical & Horizontal scroll support
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_cd_thumb<'a>(d: f32, artwork: El<'a>) -> El<'a> {
    let outer_r = d * 0.5;
    let ring_d = (d * 0.29).max(10.0);
    let inner_ring_d = (ring_d * 0.72).max(7.0);
    let hole_d = (d * 0.135).max(4.5);

    div()
        .size(d, d)
        .no_shrink()
        .radius(outer_r)
        .clip()
        .bg(Color::hex(0x18181f))
        .stroke(1.5, Color::WHITE.with_alpha(0.22))
        .child(
            div()
                .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .child(artwork),
        )
        // subtle glossy polycarbonate sheen across the upper rim
        .child(
            div()
                .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(outer_r)
                .stroke(1.0, Color::WHITE.with_alpha(0.14)),
        )
        // translucent silver stacking ring
        .child(
            div()
                .absolute(Some((d - ring_d) * 0.5), None, None, Some((d - ring_d) * 0.5))
                .size(ring_d, ring_d)
                .radius(ring_d * 0.5)
                .bg(Color::WHITE.with_alpha(0.26))
                .stroke(1.0, Color::WHITE.with_alpha(0.35))
                .center()
                .child(
                    div()
                        .size(inner_ring_d, inner_ring_d)
                        .radius(inner_ring_d * 0.5)
                        .bg(Color::hex(0xcfd3dc).with_alpha(0.45))
                        .stroke(1.0, Color::BLACK.with_alpha(0.28))
                        .center()
                        // center spindle hole
                        .child(
                            div()
                                .size(hole_d, hole_d)
                                .radius(hole_d * 0.5)
                                .bg(Color::hex(0x121216))
                                .stroke(1.0, Color::WHITE.with_alpha(0.28)),
                        ),
                ),
        )
}

fn build_grouped_scroll<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    loaded: Option<&'a Result<Collection, String>>,
    all_songs: &'a [SongItem],
    visible_indices: &[usize],
    query: &str,
    filter: usize,
    by_artist: bool,
    view_mode: ViewMode,
    horizontal: bool,
    snap: Option<&LibrarySnapshot>,
    list_id: Id,
    inner_w: f32,
    viewport_h: f32,
    action: &mut Action,
) -> El<'a> {
    let scroll = if view_mode.is_grid() && horizontal {
        col().w_full().grow(1.0).min_h(0.0).pad(12.0, 0.0, 12.0, 0.0)
    } else {
        col().scroll_y(list_id).w_full().grow(1.0).min_h(0.0).pad(14.0, 14.0, 22.0, 14.0).gap(if view_mode == ViewMode::Compact { 4.0 } else { 8.0 })
    };
    if loaded.is_none() {
        return scroll.child(
            row()
                .w_full()
                .h(140.0)
                .center()
                .child(text("Loading…", font(13.0, *TEXT_SECONDARY))),
        );
    }
    if let Some(Err(message)) = loaded {
        return scroll.child(
            col()
                .w_full()
                .pad(36.0, 20.0, 36.0, 20.0)
                .align_center()
                .gap(12.0)
                .child(text_raw(crate::i18n::tr(message.as_str().into()), font(14.0, *TEXT_SECONDARY)))
                .child(
                    row()
                        .id(id("pl-retry"))
                        .h(36.0)
                        .px(18.0)
                        .radius(18.0)
                        .center()
                        .bg(*ACCENT)
                        .child(text("Try again", bold(13.0, *ACCENT_INK))),
                ),
        );
    }
    if visible_indices.is_empty() {
        return scroll.child(
            col()
                .w_full()
                .pad(56.0, 24.0, 56.0, 24.0)
                .align_center()
                .gap(8.0)
                .child(icon(if by_artist { "artist" } else { "album" }, 32.0, *TEXT_TERTIARY))
                .child(text(if !query.is_empty() || filter != 0 { "No matching items" } else if by_artist { "No artists yet" } else { "No albums yet" }, bold(15.5, *TEXT)))
                .child(text("Tracks in this playlist will be grouped here.", font(13.0, *TEXT_SECONDARY))),
        );
    }

    struct Group {
        id: String,
        title: String,
        subtitle: String,
        lead_song: String,
        cover: Option<String>,
        plays: usize,
        listen_ms: i64,
        songs: Vec<SongItem>,
    }

    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, Group> = std::collections::HashMap::new();
    for &idx in visible_indices {
        let song = &all_songs[idx];
        let (plays, listen_ms) = snap
            .and_then(|s| s.song_stats.get(&song.id))
            .map_or((0, 0), |st| (st.plays, st.play_time_ms));
        if by_artist {
            let mut seen_song_artists = HashSet::new();
            let refs: Vec<(String, String)> = if song.artists.is_empty() {
                vec![(String::new(), "Unknown artist".to_string())]
            } else {
                song.artists
                    .iter()
                    .filter_map(|a| {
                        let name = a.name.trim().to_string();
                        if !name.is_empty() && seen_song_artists.insert(name.to_lowercase()) {
                            Some((a.id.clone().unwrap_or_default(), name))
                        } else {
                            None
                        }
                    })
                    .collect()
            };
            for (aid, name) in refs {
                let key = name.to_lowercase();
                let entry = map.entry(key.clone()).or_insert_with(|| {
                    order.push(key);
                    Group {
                        id: aid.clone(),
                        title: name,
                        subtitle: String::new(),
                        lead_song: song.title.clone(),
                        cover: (!song.thumbnail.is_empty()).then(|| song.thumbnail.clone()),
                        plays: 0,
                        listen_ms: 0,
                        songs: Vec::new(),
                    }
                });
                if entry.id.trim().is_empty() && !aid.trim().is_empty() {
                    entry.id = aid;
                }
                entry.plays += plays;
                entry.listen_ms += listen_ms;
                if entry.cover.is_none() && !song.thumbnail.is_empty() {
                    entry.cover = Some(song.thumbnail.clone());
                }
                entry.songs.push(song.clone());
            }
        } else {
            let (key, alb_id, title) = match song.album.as_ref() {
                Some(alb) if !alb.name.trim().is_empty() => {
                    let k = if !alb.id.trim().is_empty() {
                        format!("id:{}", alb.id.trim())
                    } else {
                        format!("n:{}", alb.name.trim().to_lowercase())
                    };
                    (k, alb.id.trim().to_string(), alb.name.trim().to_string())
                }
                _ => ("_singles_".to_string(), String::new(), "Singles / Unknown album".to_string()),
            };
            let entry = map.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                Group {
                    id: alb_id.clone(),
                    title,
                    subtitle: clean_artist_names(song),
                    lead_song: song.title.clone(),
                    cover: (!song.thumbnail.is_empty()).then(|| song.thumbnail.clone()),
                    plays: 0,
                    listen_ms: 0,
                    songs: Vec::new(),
                }
            });
            if entry.id.trim().is_empty() && !alb_id.trim().is_empty() {
                entry.id = alb_id;
            }
            entry.plays += plays;
            entry.listen_ms += listen_ms;
            if entry.cover.is_none() && !song.thumbnail.is_empty() {
                entry.cover = Some(song.thumbnail.clone());
            }
            entry.songs.push(song.clone());
        }
    }

    let mut groups: Vec<Group> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
    groups.sort_by(|a, b| {
        b.listen_ms
            .cmp(&a.listen_ms)
            .then_with(|| b.plays.cmp(&a.plays))
            .then_with(|| b.songs.len().cmp(&a.songs.len()))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });

    let handle_group_click = |ui: &Ui, cid: Id, play_badge_id: Id, g: &Group, action: &mut Action| {
        if ui.clicked(play_badge_id) && !g.songs.is_empty() {
            *action = Action::Play(g.songs.clone(), 0);
        } else if ui.clicked(cid) {
            if by_artist {
                if !g.title.eq_ignore_ascii_case("Unknown artist") {
                    *action = Action::OpenArtist(g.id.clone(), g.title.clone());
                }
            } else if !g.title.eq_ignore_ascii_case("Singles / Unknown album") {
                let aid = if g.id.trim().is_empty() {
                    let lead = g.subtitle.split(',').next().unwrap_or("").trim();
                    format!("lookup:{}|{lead}|{}", g.title.trim(), g.lead_song.trim())
                } else {
                    g.id.clone()
                };
                *action = Action::OpenAlbum(Opened {
                    id: CollectionId::Album(aid),
                    title: g.title.clone(),
                    cover: g.cover.clone(),
                });
            }
        }
    };

    // 1. Comfort / Compact list rows for Albums & Artists
    if !view_mode.is_grid() {
        let compact = view_mode == ViewMode::Compact;
        let art_sz = if compact { 36.0 } else { 52.0 };
        let row_h = if compact { 46.0 } else { 66.0 };
        let mut out = scroll;
        for (idx, g) in groups.iter().enumerate() {
            let cid = id_at(if by_artist { "pl-grp-artist" } else { "pl-grp-album" }, idx);
            let play_badge_id = id_at(if by_artist { "pl-grp-artist-play" } else { "pl-grp-album-play" }, idx);
            let lit = hover(ui, cid);
            handle_group_click(ui, cid, play_badge_id, g, action);
            let art = if by_artist {
                let art_r = art_sz * 0.5;
                match g.cover.as_deref().and_then(|u| covers.get(u, art_sz, art_sz)) {
                    Some(img) => image(img).size(art_sz, art_sz).radius(art_r).no_shrink(),
                    None => row()
                        .size(art_sz, art_sz)
                        .radius(art_r)
                        .no_shrink()
                        .center()
                        .bg(Color::WHITE.with_alpha(0.06))
                        .child(icon("artist", if compact { 14.0 } else { 20.0 }, *TEXT_TERTIARY)),
                }
            } else {
                let inner_art = match g.cover.as_deref().and_then(|u| covers.get(u, art_sz, art_sz)) {
                    Some(img) => image(img).size(art_sz, art_sz),
                    None => row().size(art_sz, art_sz).center().bg(Color::WHITE.with_alpha(0.05)).child(icon("album", 14.0, *TEXT_TERTIARY)),
                };
                build_cd_thumb(art_sz, inner_art)
            };
            let count_lbl = if g.songs.len() == 1 { "1 track".to_string() } else { format!("{} tracks", g.songs.len()) };
            let meta_line = if by_artist {
                if g.plays > 0 { format!("{} plays", g.plays) } else { "Artist".to_string() }
            } else if g.subtitle.is_empty() {
                "Album".to_string()
            } else {
                g.subtitle.clone()
            };
            out = out.child(
                row()
                    .id(cid)
                    .w_full()
                    .h(row_h)
                    .no_shrink()
                    .px(10.0)
                    .gap(12.0)
                    .radius(12.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.025 + 0.055 * lit))
                    .stroke(1.0, if lit > 0.05 { ACCENT.with_alpha(0.28 * lit) } else { Color::TRANSPARENT })
                    .child(art)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(g.title.clone(), bold(if compact { 12.5 } else { 14.0 }, *TEXT).lines(1)))
                            .child(text(meta_line, font(if compact { 11.0 } else { 12.0 }, *TEXT_SECONDARY).lines(1))),
                    )
                    .child(text(count_lbl, font(11.5, *TEXT_TERTIARY)).no_shrink())
                    .child_if(lit > 0.08, || {
                        row()
                            .id(play_badge_id)
                            .size(28.0, 28.0)
                            .no_shrink()
                            .radius(14.0)
                            .center()
                            .bg(*ACCENT)
                            .child(icon("play", 11.0, *ACCENT_INK))
                    }),
            );
        }
        return out;
    }

    // 2. Masonry / Pinterest (vertical or 3-row horizontal) for Albums & Artists
    let pinterest = view_mode == ViewMode::Pinterest;
    let gap = 14.0;
    let max_listen_ms = groups.iter().map(|g| g.listen_ms).max().unwrap_or(0);
    let cols = if inner_w >= 1120.0 {
        5
    } else if inner_w >= 860.0 {
        4
    } else if inner_w >= 580.0 {
        3
    } else if inner_w >= 320.0 {
        2
    } else {
        1
    };
    let col_w = ((inner_w - gap * (cols - 1) as f32) / cols as f32).floor().max(64.0);
    let rows_count = 3;
    let row_h = ((viewport_h - gap * (rows_count - 1) as f32) / rows_count as f32).floor().max(84.0);
    let tracks_count = if horizontal { rows_count } else { cols };
    let mut track_lens = vec![0.0f32; tracks_count];
    let mut track_items: Vec<Vec<(usize, f32, f32)>> = vec![Vec::new(); tracks_count];

    for (idx, g) in groups.iter().enumerate() {
        let listen_norm = if max_listen_ms > 0 {
            (g.listen_ms as f32 / max_listen_ms as f32).sqrt().clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (item_w, art_h, metric) = if horizontal {
            // both circular artists and CD albums are crisp 1:1 discs sized by listening time
            let max_d = if pinterest { row_h.max(88.0) } else { (row_h - 42.0).max(74.0) };
            let d = (max_d * (0.68 + 0.32 * listen_norm)).round().max(68.0);
            (d, d, d + gap)
        } else {
            // circular artists and CD albums in vertical Masonry/Pinterest sized by listening time
            let d = (col_w * (0.68 + 0.32 * listen_norm)).round().max(72.0);
            let extra = if pinterest { 0.0 } else { 44.0 };
            (d, d, d + extra + gap)
        };
        let best = track_lens
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
            .unwrap_or(0);
        track_items[best].push((idx, item_w, art_h));
        track_lens[best] += metric;
    }

    let mut built_tracks: Vec<El<'a>> = Vec::with_capacity(tracks_count);
    for items in track_items {
        let mut tr = if horizontal {
            row().h(row_h).no_shrink().gap(gap).align_start()
        } else {
            col().w(col_w).no_shrink().gap(gap)
        };
        for (idx, item_w, art_h) in items {
            let g = &groups[idx];
            let cid = id_at(if by_artist { "pl-grp-artist" } else { "pl-grp-album" }, idx);
            let play_badge_id = id_at(if by_artist { "pl-grp-artist-play" } else { "pl-grp-album-play" }, idx);
            let lit = hover(ui, cid);
            let press = bounce(ui, cid, 1.0, 0.97);
            handle_group_click(ui, cid, play_badge_id, g, action);

            let art_r = item_w.min(art_h) * 0.5;
            let art_el = if by_artist {
                match g.cover.as_deref().and_then(|u| covers.get(u, item_w, art_h)) {
                    Some(img) => image(img).size(item_w, art_h).radius(art_r).no_shrink(),
                    None => row()
                        .size(item_w, art_h)
                        .radius(art_r)
                        .no_shrink()
                        .center()
                        .bg(Color::WHITE.with_alpha(0.06))
                        .child(icon("artist", 26.0, *TEXT_TERTIARY)),
                }
            } else {
                let d = item_w.min(art_h);
                let inner_art = match g.cover.as_deref().and_then(|u| covers.get(u, d, d)) {
                    Some(img) => image(img).size(d, d),
                    None => row().size(d, d).center().bg(Color::WHITE.with_alpha(0.05)).child(icon("album", 26.0, *TEXT_TERTIARY)),
                };
                build_cd_thumb(d, inner_art)
            };
            let count_lbl = if g.songs.len() == 1 { "1 track".to_string() } else { format!("{} tracks", g.songs.len()) };
            let meta_line = if by_artist {
                if g.plays > 0 { format!("{count_lbl} · {} plays", g.plays) } else { count_lbl.clone() }
            } else if g.subtitle.is_empty() {
                count_lbl.clone()
            } else {
                format!("{} · {count_lbl}", g.subtitle)
            };

            let art_box = div()
                .size(item_w, art_h)
                .no_shrink()
                .radius(art_r)
                .clip()
                .child(art_el)
                .child_if(!pinterest && lit > 0.08, || {
                    row()
                        .id(play_badge_id)
                        .absolute(
                            if by_artist { Some((art_h - 36.0) * 0.5) } else { None },
                            if by_artist { None } else { Some(10.0) },
                            if by_artist { None } else { Some(10.0) },
                            if by_artist { Some((item_w - 36.0) * 0.5) } else { None },
                        )
                        .size(if by_artist { 36.0 } else { 30.0 }, if by_artist { 36.0 } else { 30.0 })
                        .radius(if by_artist { 18.0 } else { 15.0 })
                        .center()
                        .bg(ACCENT.with_alpha(lit.clamp(0.0, 1.0)))
                        .child(icon("play", if by_artist { 14.0 } else { 12.0 }, *ACCENT_INK))
                })
                .child_if(pinterest && lit > 0.05, || {
                    let hpad = (item_w * 0.12).clamp(12.0, 26.0);
                    col()
                        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .gap(6.0)
                        .pad(12.0, hpad, 12.0, hpad)
                        .bg(Color::BLACK.with_alpha(0.68 * lit))
                        .child(
                            row()
                                .id(play_badge_id)
                                .size(38.0, 38.0)
                                .no_shrink()
                                .radius(19.0)
                                .center()
                                .bg(ACCENT.with_alpha(lit.clamp(0.0, 1.0)))
                                .child(icon("play", 14.0, *ACCENT_INK)),
                        )
                        .child(
                            text(g.title.clone(), bold(13.5, Color::WHITE.with_alpha(lit.clamp(0.0, 1.0))).lines(2))
                                .align_center(),
                        )
                        .child(
                            text(meta_line.clone(), font(11.0, Color::WHITE.with_alpha(0.88 * lit.clamp(0.0, 1.0))).lines(1))
                                .align_center(),
                        )
                });

            let card = if pinterest {
                art_box.id(cid).scale(press)
            } else {
                col()
                    .id(cid)
                    .w(item_w)
                    .no_shrink()
                    .gap(6.0)
                    .scale(press)
                    .child(art_box)
                    .child(
                        col()
                            .w_full()
                            .gap(1.0)
                            .child(text(g.title.clone(), bold(12.0, *TEXT).lines(1)))
                            .child(text(meta_line, font(10.5, *TEXT_SECONDARY).lines(1))),
                    )
            };
            tr = tr.child(card);
        }
        built_tracks.push(tr);
    }

    if horizontal {
        let mut shelf = col().scroll_x(list_id).w_full().grow(1.0).min_h(0.0).gap(gap).pad(0.0, 14.0, 0.0, 14.0);
        for tr in built_tracks {
            shelf = shelf.child(tr);
        }
        scroll.child(shelf)
    } else {
        let mut grid = row().w_full().gap(gap).align_start();
        for tr in built_tracks {
            grid = grid.child(tr);
        }
        scroll.child(grid)
    }
}

fn build_masonry_scroll<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    loaded: Option<&'a Result<Collection, String>>,
    all_songs: &'a [SongItem],
    visible_indices: &[usize],
    query: &str,
    filter: usize,
    is_liked: bool,
    editable: bool,
    pinterest: bool,
    horizontal: bool,
    selecting: bool,
    selected: &mut HashSet<String>,
    snap: Option<&LibrarySnapshot>,
    playing: Option<&str>,
    sounding: bool,
    liked_ids: &HashSet<String>,
    list_id: Id,
    inner_w: f32,
    viewport_h: f32,
    pid: &str,
    loading_more: bool,
    action: &mut Action,
) -> El<'a> {
    let gap = 14.0;
    let pin_gap = if pinterest { 14.0 } else { 18.0 };
    let cols = if inner_w >= 1120.0 {
        5
    } else if inner_w >= 860.0 {
        4
    } else if inner_w >= 580.0 {
        3
    } else if inner_w >= 320.0 {
        2
    } else {
        1
    };
    let col_w = ((inner_w - gap * (cols - 1) as f32) / cols as f32).floor().max(64.0);

    // horizontal gallery mode: exact 3 rows derived from actual laid-out viewport height (no cap, no gap, no overflow)
    let rows_count = 3;
    let row_h = ((viewport_h - gap * (rows_count - 1) as f32) / rows_count as f32).floor().max(84.0);

    let scroll = if horizontal {
        col().w_full().grow(1.0).min_h(0.0).pad(12.0, 0.0, 12.0, 0.0)
    } else {
        col().scroll_y(list_id).w_full().grow(1.0).min_h(0.0).pad(14.0, 14.0, 22.0, 14.0).gap(14.0)
    };

    match loaded {
        None => {
            let mut columns: Vec<El<'a>> = (0..cols).map(|_| col().w(col_w).no_shrink().gap(pin_gap)).collect();
            for i in 0..(cols * 2) {
                let c_idx = i % cols;
                let skeleton = col()
                    .w(col_w)
                    .no_shrink()
                    .gap(6.0)
                    .child(div().w(col_w).h(col_w).no_shrink().radius(14.0).bg(Color::WHITE.with_alpha(0.05)))
                    .child(div().w(col_w * 0.72).h(10.0).radius(5.0).bg(Color::WHITE.with_alpha(0.05)));
                let cur = std::mem::replace(&mut columns[c_idx], div());
                columns[c_idx] = cur.child(skeleton);
            }
            let mut grid = row().w_full().gap(gap).align_start();
            for c in columns {
                grid = grid.child(c);
            }
            scroll.child(grid)
        }
        Some(Err(message)) => scroll.child(
            col()
                .w_full()
                .pad(36.0, 20.0, 36.0, 20.0)
                .align_center()
                .gap(12.0)
                .child(text_raw(crate::i18n::tr(message.as_str().into()), font(14.0, *TEXT_SECONDARY)))
                .child(
                    row()
                        .id(id("pl-retry"))
                        .h(36.0)
                        .px(18.0)
                        .radius(18.0)
                        .center()
                        .bg(*ACCENT)
                        .child(text("Try again", bold(13.0, *ACCENT_INK))),
                ),
        ),
        Some(Ok(collection)) => {
            if visible_indices.is_empty() {
                let (heading, body) = if !query.is_empty() || filter != 0 {
                    ("No matching tracks", "Try a different search or clear your filter.")
                } else if is_liked {
                    ("No liked songs yet", "Tap the heart on any song to collect it here.")
                } else if editable {
                    ("This playlist is empty", "Use the menu on any song to add it here.")
                } else {
                    ("No tracks available", "This playlist doesn't have any playable tracks right now.")
                };
                return scroll.child(
                    col()
                        .w_full()
                        .pad(56.0, 24.0, 56.0, 24.0)
                        .align_center()
                        .gap(8.0)
                        .child(icon("music", 32.0, *TEXT_TERTIARY))
                        .child(text(heading, bold(15.5, *TEXT)))
                        .child(text(body, font(13.0, *TEXT_SECONDARY))),
                );
            }

            // normalize listening time across visible tracks so every pin scales smoothly with zero outliers
            let max_listen_ms = visible_indices
                .iter()
                .filter_map(|&idx| snap.and_then(|s| s.song_stats.get(&all_songs[idx].id)).map(|st| st.play_time_ms))
                .max()
                .unwrap_or(0);

            let dots_h = 20.0;
            let tracks_count = if horizontal { rows_count } else { cols };
            let mut track_lens = vec![0.0f32; tracks_count];
            let mut track_items: Vec<Vec<(usize, usize, f32, f32, i64)>> = vec![Vec::new(); tracks_count];

            for (vis_i, &src_i) in visible_indices.iter().enumerate() {
                let song = &all_songs[src_i];
                let listen_ms = snap.and_then(|s| s.song_stats.get(&song.id)).map_or(0, |st| st.play_time_ms);
                let (item_w, item_h, metric) = if horizontal {
                    let ratio = pinterest_aspect(&song.id, listen_ms, max_listen_ms);
                    let w = (row_h * ratio).round().clamp(140.0, row_h * 1.45);
                    let art_h = if pinterest { (row_h - dots_h).max(110.0) } else { (row_h - 46.0).max(100.0) };
                    (w, art_h, w + gap)
                } else {
                    let ratio = pinterest_aspect(&song.id, listen_ms, max_listen_ms);
                    let h = (col_w * ratio).round().max(84.0);
                    let extra = if pinterest { dots_h } else { 44.0 };
                    (col_w, h, h + extra + pin_gap)
                };

                let best = track_lens
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                track_items[best].push((vis_i, src_i, item_w, item_h, listen_ms));
                track_lens[best] += metric;
            }

            // trigger remote continuation pagination near the end of the longest track
            if let Some(token) = collection.continuation.as_ref() {
                let max_len = track_lens.iter().copied().fold(0.0f32, f32::max);
                let scroll_pos = ui.scroll_offset(list_id);
                let extent = if horizontal { inner_w } else { viewport_h };
                if !loading_more && scroll_pos + extent >= max_len - 360.0 {
                    *action = Action::LoadMore(pid.to_string(), token.clone());
                }
            }

            let mut built_tracks: Vec<El<'a>> = Vec::with_capacity(tracks_count);
            for items in track_items {
                let mut track_el = if horizontal {
                    row().h(row_h).no_shrink().gap(gap).align_start()
                } else {
                    col().w(col_w).no_shrink().gap(pin_gap)
                };
                for (vis_i, src_i, item_w, art_h, listen_ms) in items {
                    let song = &all_songs[src_i];
                    let me = id_at("pl-mcard", src_i);
                    let more = id_at("pl-mcard-more", src_i);
                    let like = id_at("pl-mcard-like", src_i);
                    let is_checked = selected.contains(&song.id);

                    if ui.clicked(me) {
                        if selecting {
                            if is_checked {
                                selected.remove(&song.id);
                            } else {
                                selected.insert(song.id.clone());
                            }
                        } else {
                            let ordered: Vec<SongItem> = visible_indices.iter().map(|&idx| all_songs[idx].clone()).collect();
                            *action = Action::Play(ordered, vis_i);
                        }
                    }
                    if !selecting {
                        if ui.clicked(like) {
                            *action = Action::ToggleLike(song.clone());
                        }
                        if ui.clicked(more) {
                            *action = Action::RowMenu(song.clone(), more, false);
                        }
                        if ui.context_clicked(me) || ui.context_clicked(more) {
                            *action = Action::RowMenu(song.clone(), more, true);
                        }
                    }

                    let lit = hover(ui, me).max(hover(ui, like));
                    let more_lit = hover(ui, more);
                    let like_lit = hover(ui, like);
                    let current = Some(song.id.as_str()) == playing;
                    let liked = liked_ids.contains(&song.id);

                    // sharp cover-cropped high-res artwork (never stretched)
                    let side = item_w.max(art_h);
                    let off_x = ((item_w - side) * 0.5).round();
                    let off_y = ((art_h - side) * 0.5).round();
                    let tex = covers.get(&song.thumbnail, side, side);
                    let listen_label = if listen_ms > 0 {
                        mochy_core::stats::format_short_duration(listen_ms)
                    } else {
                        String::new()
                    };

                    let mut art = div()
                        .id(me)
                        .w(item_w)
                        .h(art_h)
                        .no_shrink()
                        .radius(if pinterest { 16.0 } else { 14.0 })
                        .clip()
                        .bg(*SURFACE_HOVER)
                        .child_opt(tex.map(|t| image(t).size(side, side).offset(off_x, off_y)));

                    if selecting && is_checked {
                        art = art.stroke(2.0, *ACCENT);
                    } else if current {
                        art = art.stroke(2.0, ACCENT.with_alpha(0.85));
                    } else if !pinterest && lit > 0.05 {
                        art = art.stroke(1.0, Color::WHITE.with_alpha(0.22 * lit));
                    }

                    let art = art
                        .child_if(selecting, || {
                            row()
                                .absolute(Some(10.0), None, None, Some(10.0))
                                .size(22.0, 22.0)
                                .radius(7.0)
                                .center()
                                .bg(if is_checked { *ACCENT } else { Color::BLACK.with_alpha(0.55) })
                                .stroke(1.5, if is_checked { *ACCENT } else { Color::WHITE.with_alpha(0.8) })
                                .child_if(is_checked, || icon("check", 12.0, *ACCENT_INK))
                        })
                        .child_if(!selecting && (current || lit > 0.04), || {
                            let overlay_alpha = if current { 0.90 } else { lit };
                            div()
                                .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                                .opacity(overlay_alpha)
                                .bg(Color::BLACK.with_alpha(if pinterest { 0.40 } else { 0.28 }))
                                .child(
                                    row()
                                        .id(like)
                                        .absolute(Some(10.0), Some(10.0), None, None)
                                        .size(30.0, 30.0)
                                        .radius(15.0)
                                        .center()
                                        .bg(Color::BLACK.with_alpha(0.55 + 0.25 * like_lit))
                                        .child(icon(if liked { "heartFilled" } else { "heart" }, 13.5, if liked { *ACCENT } else { Color::WHITE })),
                                )
                                .child(
                                    div()
                                        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                                        .center()
                                        .child(
                                            row()
                                                .size(40.0, 40.0)
                                                .radius(20.0)
                                                .center()
                                                .bg(if current { *ACCENT } else { Color::WHITE.with_alpha(0.92) })
                                                .shadow(4.0, 14.0, Color::BLACK.with_alpha(0.45))
                                                .child(icon(if current && sounding { "pause" } else { "play" }, 15.0, if current { *ACCENT_INK } else { Color::BLACK })),
                                        ),
                                )
                                .child_if(pinterest, || {
                                    col()
                                        .absolute(None, Some(12.0), Some(10.0), Some(12.0))
                                        .gap(2.0)
                                        .child(text_raw(song.title.as_str(), bold(12.0, Color::WHITE).lines(1)))
                                        .child(
                                            row()
                                                .w_full()
                                                .align_center()
                                                .justify_between()
                                                .gap(6.0)
                                                .child(text(clean_artist_names(song), font(10.5, Color::WHITE.with_alpha(0.82)).lines(1)).grow(1.0).min_w(0.0))
                                                .child_if(!listen_label.is_empty(), || text(listen_label.clone(), bold(10.5, *ACCENT).lines(1)).no_shrink()),
                                        )
                                })
                        });

                    let node = if pinterest {
                        // Pinterest: pure frameless art + quiet bottom-right "•••"
                        let dots = row()
                            .w(item_w)
                            .h(dots_h)
                            .no_shrink()
                            .justify_end()
                            .align_center()
                            .child(
                                row()
                                    .id(more)
                                    .size(24.0, 18.0)
                                    .radius(9.0)
                                    .center()
                                    .bg(SURFACE_HOVER.with_alpha(more_lit * 0.85))
                                    .child(icon("more", 13.5, TEXT_TERTIARY.lerp(*TEXT, lit.max(more_lit)))),
                            );
                        col().w(item_w).no_shrink().child(art).child(dots)
                    } else {
                        // Masonry: clean captioned pin with title + artist · time + quiet menu
                        let time_str = song.duration.map(clock).unwrap_or_default();
                        let sub_line = if time_str.is_empty() {
                            clean_artist_names(song)
                        } else {
                            format!("{} · {time_str}", clean_artist_names(song))
                        };
                        col()
                            .w(item_w)
                            .no_shrink()
                            .gap(6.0)
                            .child(art)
                            .child(
                                row()
                                    .w(item_w)
                                    .px(2.0)
                                    .gap(6.0)
                                    .align_center()
                                    .child(
                                        col()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .gap(2.0)
                                            .child(text_raw(song.title.as_str(), bold(11.5, if current { *ACCENT } else { *TEXT }).lines(1)))
                                            .child(text(sub_line, font(10.0, *TEXT_TERTIARY).lines(1))),
                                    )
                                    .child(
                                        row()
                                            .id(more)
                                            .size(22.0, 22.0)
                                            .no_shrink()
                                            .radius(11.0)
                                            .center()
                                            .bg(SURFACE_HOVER.with_alpha(more_lit * 0.85))
                                            .opacity(if lit > 0.05 { 1.0 } else { 0.45 })
                                            .child(icon("more", 12.0, TEXT_TERTIARY.lerp(*TEXT, lit.max(more_lit)))),
                                    ),
                            )
                    };

                    track_el = track_el.child(node);
                }
                built_tracks.push(track_el);
            }

            if horizontal {
                let mut rows_wrap = col()
                    .scroll_x(list_id)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .gap(gap)
                    .pad(0.0, 14.0, 0.0, 14.0);
                for r in built_tracks {
                    rows_wrap = rows_wrap.child(r);
                }
                scroll.child(rows_wrap)
            } else {
                let mut grid = row().w_full().gap(gap).align_start();
                for c in built_tracks {
                    grid = grid.child(c);
                }
                let out = scroll.child(grid);
                if loading_more {
                    out.child(row().w_full().h(44.0).center().child(text("Loading more tracks…", font(12.5, *TEXT_TERTIARY))))
                } else {
                    out
                }
            }
        }
    }
}

// sizes each Pinterest pin smoothly by listening time (sqrt curve avoids one outlier dominating)
fn pinterest_aspect(id: &str, listen_ms: i64, max_listen_ms: i64) -> f32 {
    if max_listen_ms > 0 && listen_ms > 0 {
        let t = (listen_ms as f32 / max_listen_ms as f32).clamp(0.0, 1.0).sqrt();
        return 0.78 + t * 0.64; // 0.78x (light) .. 1.42x (most listened)
    }
    let mut hash: u64 = 14695981039346656037;
    for b in id.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    match hash % 4 {
        0 => 0.82,
        1 => 0.96,
        2 => 1.12,
        _ => 0.88,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_tracks_scroll<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    loaded: Option<&'a Result<Collection, String>>,
    all_songs: &'a [SongItem],
    visible_indices: &[usize],
    query: &str,
    filter: usize,
    is_liked: bool,
    editable: bool,
    can_reorder: bool,
    compact: bool,
    selecting: bool,
    selected: &mut HashSet<String>,
    playing: Option<&str>,
    sounding: bool,
    liked_ids: &HashSet<String>,
    drag: &Reorder,
    list_id: Id,
    viewport_h: f32,
    pid: &str,
    loading_more: bool,
    action: &mut Action,
) -> El<'a> {
    let (thumb_sz, row_h, row_gap, stride) = if compact {
        (THUMB_COMPACT, ROW_H_COMPACT, ROW_GAP_COMPACT, STRIDE_COMPACT)
    } else {
        (THUMB, ROW_H, ROW_GAP, STRIDE)
    };
    let title_sz = if compact { 13.0 } else { 14.0 };
    let sub_sz = if compact { 11.5 } else { 12.5 };

    let mut list = col()
        .scroll_y(list_id)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(10.0, 14.0, 16.0, 14.0)
        .gap(row_gap);

    match loaded {
        None => {
            let block = |w: f32| div().h(12.0).w(w).radius(6.0).bg(Color::WHITE.with_alpha(0.07));
            let skeleton = move |_| {
                row()
                    .h(row_h)
                    .no_shrink()
                    .px(10.0)
                    .gap(NAME_GAP)
                    .align_center()
                    .child(div().size(thumb_sz, thumb_sz).radius(10.0).bg(Color::WHITE.with_alpha(0.07)))
                    .child(col().gap(6.0).child(block(220.0)).child(block(145.0)))
            };
            list.children((0..10).map(skeleton))
        }
        Some(Err(message)) => list.child(
            col()
                .w_full()
                .pad(36.0, 20.0, 36.0, 20.0)
                .align_center()
                .gap(12.0)
                .child(text_raw(crate::i18n::tr(message.as_str().into()), font(14.0, *TEXT_SECONDARY)))
                .child(
                    row()
                        .id(id("pl-retry"))
                        .h(36.0)
                        .px(18.0)
                        .radius(18.0)
                        .center()
                        .bg(*ACCENT)
                        .child(text("Try again", bold(13.0, *ACCENT_INK))),
                ),
        ),
        Some(Ok(collection)) => {
            let count = visible_indices.len();
            if count == 0 {
                let (heading, body) = if !query.is_empty() || filter != 0 {
                    ("No matching tracks", "Try a different search or clear your filter.")
                } else if is_liked {
                    ("No liked songs yet", "Tap the heart on any song to collect it here.")
                } else if editable {
                    ("This playlist is empty", "Use the menu on any song to add it here.")
                } else {
                    ("No tracks available", "This playlist doesn't have any playable tracks right now.")
                };
                return list.child(
                    col()
                        .w_full()
                        .pad(56.0, 24.0, 56.0, 24.0)
                        .align_center()
                        .gap(8.0)
                        .child(icon("music", 32.0, *TEXT_TERTIARY))
                        .child(text(heading, bold(15.5, *TEXT)))
                        .child(text(body, font(13.0, *TEXT_SECONDARY))),
                );
            }

            let scroll_y = ui.scroll_offset(list_id);
            let start = ((scroll_y / stride).floor() as isize - 3).clamp(0, count as isize) as usize;
            let end = (((scroll_y + viewport_h) / stride).ceil() as isize + 3).clamp(start as isize, count as isize) as usize;

            if let Some(token) = collection.continuation.as_ref() {
                let total_h = count as f32 * stride;
                if !loading_more && scroll_y + viewport_h >= total_h - stride * 5.0 {
                    *action = Action::LoadMore(pid.to_string(), token.clone());
                }
            }

            if start > 0 {
                list = list.child(div().h((start as f32 * stride - row_gap).max(0.0)).no_shrink());
            }

            for vis_i in start..end {
                let src_i = visible_indices[vis_i];
                let song = &all_songs[src_i];
                let me = id_at("pl-row", src_i);
                let more = id_at("pl-row-more", src_i);
                let like = id_at("pl-row-like", src_i);
                let is_checked = selected.contains(&song.id);

                if ui.clicked(me) {
                    if selecting {
                        if is_checked {
                            selected.remove(&song.id);
                        } else {
                            selected.insert(song.id.clone());
                        }
                    } else {
                        let ordered: Vec<SongItem> = visible_indices.iter().map(|&idx| all_songs[idx].clone()).collect();
                        *action = Action::Play(ordered, vis_i);
                    }
                }
                if !selecting {
                    if ui.clicked(like) {
                        *action = Action::ToggleLike(song.clone());
                    }
                    if ui.clicked(more) {
                        *action = Action::RowMenu(song.clone(), more, false);
                    }
                    if ui.context_clicked(me) || ui.context_clicked(more) {
                        *action = Action::RowMenu(song.clone(), more, true);
                    }
                }

                let lit = hover(ui, me).max(hover(ui, more)).max(hover(ui, like));
                let more_lit = hover(ui, more);
                let like_lit = hover(ui, like);
                let current = Some(song.id.as_str()) == playing;
                let liked = liked_ids.contains(&song.id);

                let thumb = covers.get(&song.thumbnail, thumb_sz, thumb_sz);
                let show_overlay = !selecting && (current || lit > 0.05);
                let art = div()
                    .size(thumb_sz, thumb_sz)
                    .no_shrink()
                    .radius(if compact { 8.0 } else { 10.0 })
                    .bg(*SURFACE_HOVER)
                    .clip()
                    .child_opt(thumb.map(|t| image(t).size(thumb_sz, thumb_sz)))
                    .child_if(show_overlay, || {
                        div()
                            .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .center()
                            .bg(Color::BLACK.with_alpha(if current { 0.58 } else { 0.45 * lit }))
                            .child(icon(if current && sounding { "volume" } else { "play" }, if compact { 14.0 } else { 15.0 }, *TEXT))
                    });

                let album_name = song.album.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty());
                let subtitle = match album_name {
                    Some(alb) => format!("{} · {alb}", clean_artist_names(song)),
                    None => clean_artist_names(song),
                };

                let row_bg = if selecting && is_checked {
                    ACCENT.with_alpha(0.14)
                } else if current {
                    *PILL_ACTIVE
                } else {
                    SURFACE_HOVER.with_alpha(lit * 0.72)
                };

                let mut line = row()
                    .id(me)
                    .w_full()
                    .h(row_h)
                    .no_shrink()
                    .px(10.0)
                    .gap(NAME_GAP)
                    .radius(if compact { 10.0 } else { 12.0 })
                    .align_center()
                    .bg(row_bg)
                    .child_if(selecting, || {
                        row()
                            .w(CHECK_W)
                            .no_shrink()
                            .justify_center()
                            .child(
                                row()
                                    .size(20.0, 20.0)
                                    .radius(6.0)
                                    .center()
                                    .bg(if is_checked { *ACCENT } else { Color::TRANSPARENT })
                                    .stroke(1.5, if is_checked { *ACCENT } else { *TEXT_TERTIARY })
                                    .child_if(is_checked, || icon("check", 12.0, *ACCENT_INK)),
                            )
                    })
                    .child(art)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.5)
                            .child(text_raw(song.title.as_str(), bold(title_sz, if current { *ACCENT } else { *TEXT }).lines(1)))
                            .child(text(subtitle, font(sub_sz, *TEXT_SECONDARY).lines(1))),
                    );

                if !selecting {
                    let like_btn = row()
                        .id(like)
                        .w(LIKE_W)
                        .h(30.0)
                        .no_shrink()
                        .radius(8.0)
                        .center()
                        .opacity(if liked { 1.0 } else { lit })
                        .bg(SURFACE_HOVER.with_alpha(like_lit))
                        .child(icon(if liked { "heartFilled" } else { "heart" }, 14.5, if liked { *ACCENT } else { TEXT_SECONDARY.lerp(*TEXT, like_lit) }));
                    let more_btn = row()
                        .id(more)
                        .w(MORE_W)
                        .h(30.0)
                        .no_shrink()
                        .radius(8.0)
                        .center()
                        .opacity(if lit > 0.02 { lit } else { 0.0 })
                        .bg(SURFACE_HOVER.with_alpha(more_lit))
                        .child(icon("more", 14.5, TEXT_SECONDARY.lerp(*TEXT, more_lit)));
                    line = line.child(like_btn).child(more_btn);
                }

                line = line.child(text(song.duration.map(clock).unwrap_or_default(), font(12.0, *TEXT_TERTIARY).lines(1)).w(TIME_W).no_shrink());

                if can_reorder {
                    let grip = id_at("collection-grip", src_i);
                    let grip_lit = hover(ui, grip);
                    line = line.child(
                        row()
                            .id(grip)
                            .w(GRIP_W)
                            .h(30.0)
                            .no_shrink()
                            .radius(8.0)
                            .center()
                            .opacity(if lit > 0.02 { 0.85 } else { 0.22 })
                            .bg(SURFACE_HOVER.with_alpha(grip_lit))
                            .child(icon("list", 14.0, TEXT_TERTIARY.lerp(*TEXT, lit.max(grip_lit)))),
                    );
                    let shift = ui.reorder_shift(drag, src_i, id(&song.id), stride);
                    if drag.lifts(src_i) {
                        line = line.bg(LIFTED).shadow(10.0, 24.0, Color::BLACK.with_alpha(0.45));
                    }
                    line = line.offset(0.0, shift);
                }

                list = list.child(line);
            }

            if end < count {
                list = list.child(div().h(((count - end) as f32 * stride - row_gap).max(0.0)).no_shrink());
            }
            if loading_more {
                list = list.child(
                    row()
                        .w_full()
                        .h(44.0)
                        .center()
                        .child(text("Loading more tracks…", font(12.5, *TEXT_TERTIARY))),
                );
            }
            list
        }
    }
}

fn clock(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

fn format_runtime(seconds: i64) -> String {
    let total = seconds.max(0);
    let h = total / 3600;
    let m = (total % 3600) / 60;
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{total}s")
    }
}

fn format_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn civil_year_month_day(epoch_ms: i64) -> (i32, u32, u32) {
    let days = epoch_ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32, d as u32)
}

fn epoch_ms_year(epoch_ms: i64) -> String {
    civil_year_month_day(epoch_ms).0.to_string()
}

fn epoch_ms_full_date(epoch_ms: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, m, d) = civil_year_month_day(epoch_ms);
    let label = MONTHS.get(m.saturating_sub(1) as usize).copied().unwrap_or("");
    format!("{label} {d}, {y}")
}
