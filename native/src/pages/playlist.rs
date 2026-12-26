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
use mochy_core::youtube::models::SongItem;
use std::collections::{HashMap, HashSet};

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

pub const FILTERS: [&str; 6] = [
    "All",
    "Liked",
    "Unplayed",
    "Played",
    "< 3 min",
    "> 4 min",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Comfort,
    Compact,
    Masonry,
}

#[derive(Default)]
pub struct PlaylistUiState {
    pub sort: usize,
    pub sort_desc: bool,
    pub filter: usize,
    pub filter_open: bool,
    pub search_open: bool,
    pub view_mode: ViewMode,
    pub search: String,
    pub loading_more: bool,
    pub full_stats: bool,
    pub selecting: bool,
    pub selected: HashSet<String>,
    pub add_picker_open: bool,
    last_id: String,
}

impl PlaylistUiState {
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
}

pub enum Action {
    None,
    Back,
    Retry,
    Play(Vec<SongItem>, usize),
    Shuffle(Vec<SongItem>),
    Edit(String),
    Download,
    AddToLocal,
    PlaylistMenu(Id, bool),
    ToggleLike(SongItem),
    RowMenu(SongItem, Id, bool),
    LoadMore(String, String),
    // batch actions from multi-select mode
    QueueSongs(Vec<SongItem>),
    LikeSongs(Vec<SongItem>),
    RemoveSongs(String, Vec<String>),
    AddSongsToPlaylist(Vec<SongItem>, String, String),
    NewPlaylistWithSongs(Vec<SongItem>),
}

// rich playlist stats computed directly from the existing LibrarySnapshot
struct PlaylistStats {
    total_tracks: usize,
    total_runtime_secs: i64,
    total_plays: usize,
    total_listen_ms: i64,
    liked_count: usize,
    played_count: usize,
    avg_plays: f32,
    avg_track_secs: i64,
    shortest: Option<(String, i64)>,
    longest: Option<(String, i64)>,
    score: f32,
    last_played_at: Option<i64>,
    first_played_at: Option<i64>,
    most_played: Option<(SongItem, usize)>,
    top_artists: Vec<(String, usize, usize)>,
    top_albums: Vec<(String, usize, usize)>,
    unique_artists: usize,
    unique_albums: usize,
}

impl PlaylistStats {
    fn compute(songs: &[SongItem], snap: Option<&LibrarySnapshot>, liked_ids: &HashSet<String>) -> Self {
        let total_tracks = songs.len();
        let mut total_runtime_secs = 0i64;
        let mut timed_tracks = 0usize;
        let mut shortest: Option<(String, i64)> = None;
        let mut longest: Option<(String, i64)> = None;
        let mut total_plays = 0usize;
        let mut total_listen_ms = 0i64;
        let mut liked_count = 0usize;
        let mut played_count = 0usize;
        let mut last_played_at: Option<i64> = None;
        let mut first_played_at: Option<i64> = None;
        let mut most_played: Option<(SongItem, usize)> = None;
        let mut artist_map: HashMap<String, (usize, usize)> = HashMap::new();
        let mut album_map: HashMap<String, (String, usize, usize)> = HashMap::new();

        for song in songs {
            if let Some(d) = song.duration.filter(|&d| d > 0) {
                total_runtime_secs += d;
                timed_tracks += 1;
                if shortest.as_ref().is_none_or(|(_, s)| d < *s) {
                    shortest = Some((song.title.clone(), d));
                }
                if longest.as_ref().is_none_or(|(_, l)| d > *l) {
                    longest = Some((song.title.clone(), d));
                }
            }
            if liked_ids.contains(&song.id) {
                liked_count += 1;
            }
            let st: Option<&EntityStat> = snap.and_then(|s| s.song_stats.get(&song.id));
            let plays = st.map_or(0, |x| x.plays);
            let listen_ms = st.map_or(0, |x| x.play_time_ms);
            if plays > 0 {
                played_count += 1;
                total_plays += plays;
                total_listen_ms += listen_ms;
                if most_played.as_ref().is_none_or(|(_, best)| plays > *best) {
                    most_played = Some((song.clone(), plays));
                }
            }
            if let Some(lp) = st.and_then(|x| x.last_played_at) {
                last_played_at = Some(last_played_at.map_or(lp, |cur| cur.max(lp)));
            }
            if let Some(fp) = st.and_then(|x| x.first_played_at) {
                first_played_at = Some(first_played_at.map_or(fp, |cur| cur.min(fp)));
            }
            for artist in &song.artists {
                let name = artist.name.trim();
                if !name.is_empty() {
                    let entry = artist_map.entry(name.to_string()).or_insert((0, 0));
                    entry.0 += plays;
                    entry.1 += 1;
                }
            }
            if let Some(album) = &song.album {
                let name = album.name.trim();
                if !name.is_empty() {
                    let entry = album_map.entry(name.to_lowercase()).or_insert_with(|| (name.to_string(), 0, 0));
                    entry.1 += plays;
                    entry.2 += 1;
                }
            }
        }

        let unique_artists = artist_map.len();
        let unique_albums = album_map.len();

        let mut top_artists: Vec<(String, usize, usize)> = artist_map
            .into_iter()
            .map(|(name, (plays, tracks))| (name, plays, tracks))
            .collect();
        top_artists.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0)));
        top_artists.truncate(5);

        let mut top_albums: Vec<(String, usize, usize)> = album_map
            .into_iter()
            .map(|(_, (name, plays, tracks))| (name, plays, tracks))
            .collect();
        top_albums.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0)));
        top_albums.truncate(5);

        let avg_plays = if total_tracks > 0 { total_plays as f32 / total_tracks as f32 } else { 0.0 };
        let avg_track_secs = if timed_tracks > 0 { total_runtime_secs / timed_tracks as i64 } else { 0 };
        let score = mochy_core::library::rank_score(total_plays, total_listen_ms);

        Self {
            total_tracks,
            total_runtime_secs,
            total_plays,
            total_listen_ms,
            liked_count,
            played_count,
            avg_plays,
            avg_track_secs,
            shortest,
            longest,
            score,
            last_played_at,
            first_played_at,
            most_played,
            top_artists,
            top_albums,
            unique_artists,
            unique_albums,
        }
    }
}

pub fn backdrop(scene: &mut Scene, covers: &mut Covers<'_>, cover: Option<&str>, area: Rect, theme: Color) {
    if let Some(u) = cover {
        let _ = covers.get(u, THEME_SAMPLE, THEME_SAMPLE);
    }
    let wash = Rect::new(area.x, area.y, area.w, area.h.min(360.0));
    scene.fill(
        wash,
        0.0,
        Fill::Linear {
            from: (wash.x, wash.y),
            to: (wash.x, wash.bottom()),
            start: theme.with_alpha(0.28),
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
    playing: Option<&str>,
    sounding: bool,
    drag: &Reorder,
) -> (El<'a>, Action) {
    let pid_str: &'a str = match &opened.id {
        CollectionId::Playlist(id) => id.as_str(),
        CollectionId::Album(id) => id.as_str(),
    };
    let pid = pid_str.to_string();
    state.reset_for(pid_str);

    let collection = loaded.and_then(|r| r.as_ref().ok());
    let all_songs = collection.map_or(&[][..], |c| c.songs.as_slice());
    let stats = PlaylistStats::compute(all_songs, snap, liked_ids);
    let rank_stat = snap.and_then(|s| s.playlist_stats.get(pid_str)).filter(|st| st.rank > 0);
    let title = collection.map_or(opened.title.as_str(), |c| c.title.as_str());

    // dedicated full stats screen when user clicks the compact stats card
    if state.full_stats {
        let mut action = Action::None;
        let back_to_pl = id("pl-stats-back");
        if ui.clicked(back_to_pl) {
            state.full_stats = false;
        }
        let view = build_full_stats_screen(
            ui,
            covers,
            frame,
            title,
            &stats,
            rank_stat,
            collection.and_then(|c| c.created_at),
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
    let view_comfort_id = id("pl-view-comfort");
    let view_compact_id = id("pl-view-compact");
    let view_masonry_id = id("pl-view-masonry");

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
    if ui.clicked(view_comfort_id) {
        state.view_mode = ViewMode::Comfort;
    }
    if ui.clicked(view_compact_id) {
        state.view_mode = ViewMode::Compact;
    }
    if ui.clicked(view_masonry_id) {
        state.view_mode = ViewMode::Masonry;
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
                2 => plays == 0,
                3 => plays > 0,
                4 => s.duration.is_some_and(|d| d > 0 && d < 180),
                5 => s.duration.is_some_and(|d| d > 240),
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
                let ids: Vec<String> = selected_songs.iter().map(|s| s.id.clone()).collect();
                action = Action::RemoveSongs(pid.clone(), ids);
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
        && state.view_mode != ViewMode::Masonry
        && state.sort == 0
        && state.filter == 0
        && query.is_empty()
        && !state.selecting;

    // hero button clicks
    let play_id = id("pl-play");
    let shuffle_id = id("pl-shuffle");
    let edit_id = id("pl-edit");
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
    if editable && (ui.clicked(edit_id) || ui.clicked(edit_cover_id)) {
        action = Action::Edit(pid.clone());
    }
    let can_add_local = !editable && pid != LOCAL_LIKED_ID && collection.is_some_and(|c| !c.songs.is_empty());
    let can_download = collection.is_some_and(|c| !c.songs.is_empty() || c.continuation.is_some());
    if can_add_local && ui.clicked(local_id) {
        action = Action::AddToLocal;
    }
    if can_download && ui.clicked(download_id) {
        action = Action::Download;
    }
    if ui.clicked(more_id) {
        action = Action::PlaylistMenu(more_id, false);
    }
    if ui.context_clicked(more_id) {
        action = Action::PlaylistMenu(more_id, true);
    }

    // responsive split & auto-fitted cover size so left column NEVER needs a scrollbar
    let usable = (frame.width - frame.content_x - frame.gutter).max(260.0);
    let split = usable >= 860.0;
    let left_w = if split { (usable * 0.32).clamp(306.0, 352.0) } else { usable };
    let avail_h = (area.h - frame.top - frame.bottom).max(400.0);
    let cover_size = if split {
        let by_width = left_w - CARD_PAD * 2.0 - 44.0;
        // reserve space for stats card (~166px) + gap (14px) + hero chrome (~242px)
        let by_height = (avail_h - 422.0).max(120.0);
        by_width.min(by_height).clamp(120.0, 224.0)
    } else {
        160.0
    };

    // metadata strings
    let description = collection.and_then(|c| c.description.as_deref()).unwrap_or("");
    let is_liked = pid == LOCAL_LIKED_ID;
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

    let playing_here = all_songs.iter().any(|s| Some(s.id.as_str()) == playing);
    let sounding_here = playing_here && sounding;

    // cover art
    let cover_art = build_cover(covers, pid_str, title, collection, opened.cover.as_deref(), all_songs, cover_size);
    let edit_cover_lit = hover(ui, edit_cover_id);
    let cover_wrap = div()
        .size(cover_size, cover_size)
        .no_shrink()
        .child(cover_art)
        .child_if(editable, || {
            div()
                .id(edit_cover_id)
                .absolute(None, Some(8.0), Some(8.0), None)
                .size(34.0, 34.0)
                .radius(17.0)
                .center()
                .bg(Color::WHITE.lerp(ACCENT, edit_cover_lit * 0.25))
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
        .child(play_glyph(ui, play_id, sounding_here, (14.0, 16.0), ACCENT_INK));

    let circle_btn = |ui: &mut Ui, btn_id: Id, icon_name: &'static str, tint: Color| -> El<'a> {
        let lit = hover(ui, btn_id);
        let press = bounce(ui, btn_id, 1.0, 0.93);
        row()
            .id(btn_id)
            .size(38.0, 38.0)
            .radius(19.0)
            .center()
            .bg(SURFACE_HOVER.with_alpha(0.75 + 0.25 * lit))
            .stroke(1.0, BORDER_SUBTLE)
            .scale(press)
            .child(icon(icon_name, 15.0, tint))
    };

    let mut actions_row = row()
        .gap(10.0)
        .align_center()
        .justify_center()
        .margin(4.0, 0.0, 0.0, 0.0)
        .child(play_btn)
        .child(circle_btn(ui, shuffle_id, "shuffle", TEXT));
    if editable {
        actions_row = actions_row.child(circle_btn(ui, edit_id, "edit", TEXT));
    } else if can_add_local {
        actions_row = actions_row.child(circle_btn(ui, local_id, "plus", TEXT));
    } else if can_download {
        actions_row = actions_row.child(circle_btn(ui, download_id, "download", TEXT));
    }
    actions_row = actions_row.child(circle_btn(ui, more_id, "more", TEXT));

    let back_lit = hover(ui, back_id);
    let back_btn = row()
        .id(back_id)
        .self_start()
        .h(30.0)
        .px(11.0)
        .gap(6.0)
        .radius(15.0)
        .align_center()
        .bg(SURFACE.lerp(SURFACE_HOVER, back_lit))
        .stroke(1.0, BORDER_SUBTLE)
        .child(icon("arrowLeft", 12.0, TEXT))
        .child(text("Back", bold(12.0, TEXT)));

    let hero_card = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.86))
        .stroke(1.0, BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD, CARD_PAD, CARD_PAD)
        .justify_between()
        .align_center()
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
                                .child(text(format!("#{} · {}", rs.rank, rs.tier), bold(10.5, ACCENT)))
                        }))
                        .child_if(collection.is_some_and(|c| c.is_pinned), || {
                            row().h(24.0).px(8.0).gap(4.0).radius(12.0).align_center().bg(PILL_ACTIVE).child(icon("pin", 11.0, ACCENT)).child(text("Pinned", bold(10.5, ACCENT)))
                        }),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(7.0)
                .align_center()
                .child(cover_wrap)
                .child(text_raw(title, bold(22.0, TEXT).line_height(1.12).lines(2)).align_center().margin(4.0, 0.0, 0.0, 0.0))
                .child_if(!description.is_empty(), || text_raw(description, font(12.0, TEXT_SECONDARY).lines(2)).align_center())
                .child(
                    row()
                        .gap(7.0)
                        .align_center()
                        .child(row().size(20.0, 20.0).radius(10.0).center().bg(PILL_ACTIVE).child(text(creator_initial, bold(10.5, TEXT))))
                        .child(text(creator_name, font(12.5, TEXT))),
                )
                .child(text(meta_line, font(11.5, TEXT_SECONDARY)))
                .child(text(count_line, font(11.5, TEXT_TERTIARY)))
                .child_if(is_mirrored, || text("Synced read-only from your device", font(10.5, TEXT_TERTIARY))),
        )
        .child(actions_row);

    // compact metric card anchored flush to the bottom of the left column
    let compact_stats_card = build_compact_stats_card(ui, &stats, rank_stat);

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
                    .child(icon("close", 12.0, TEXT_SECONDARY.lerp(TEXT, clear_lit))),
            )
    } else {
        let s_lit = hover(ui, search_open_id);
        row()
            .id(search_open_id)
            .size(32.0, 32.0)
            .radius(16.0)
            .center()
            .bg(SURFACE_HOVER.with_alpha(0.65 + 0.35 * s_lit))
            .stroke(1.0, BORDER_SUBTLE)
            .child(icon("search", 13.0, TEXT_SECONDARY.lerp(TEXT, s_lit)))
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
        .bg(if filter_active { PILL_ACTIVE } else { SURFACE_HOVER.with_alpha(0.65 + 0.35 * f_lit) })
        .stroke(1.0, if state.filter != 0 { ACCENT.with_alpha(0.45) } else { BORDER_SUBTLE })
        .child(icon("swap", 12.0, if filter_active { ACCENT } else { TEXT_SECONDARY }))
        .child(text(if state.filter == 0 { "Filter" } else { FILTERS[state.filter] }, bold(11.5, if filter_active { ACCENT } else { TEXT })));

    let sel_lit = hover(ui, select_btn_id);
    let select_btn = row()
        .id(select_btn_id)
        .h(32.0)
        .px(12.0)
        .gap(6.0)
        .radius(16.0)
        .align_center()
        .bg(if state.selecting { ACCENT } else { SURFACE_HOVER.with_alpha(0.65 + 0.35 * sel_lit) })
        .stroke(1.0, if state.selecting { ACCENT } else { BORDER_SUBTLE })
        .child(icon("check", 12.0, if state.selecting { ACCENT_INK } else { TEXT }))
        .child(text(if state.selecting { "Done" } else { "Select" }, bold(12.0, if state.selecting { ACCENT_INK } else { TEXT })));

    let is_filtered = !query.is_empty() || state.filter != 0;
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
                    font(12.0, TEXT_TERTIARY),
                )),
        )
        .child(row().gap(8.0).align_center().child(search_widget).child(filter_btn));

    // Row 2: Sort pills (with clear active direction arrow) + View density option
    let mut sort_pills = row().grow(1.0).min_w(0.0).gap(6.0).wrap().align_center();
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
                .radius(13.0)
                .center()
                .bg(if active { ACCENT } else { Color::WHITE.with_alpha(0.05 + 0.06 * lit) })
                .stroke(1.0, if active { ACCENT } else { BORDER_SUBTLE })
                .child(text(display, if active { bold(11.0, ACCENT_INK) } else { font(11.0, TEXT_SECONDARY.lerp(TEXT, lit)) })),
        );
    }

    let view_seg = |ui: &mut Ui, btn_id: Id, ico: &'static str, mode: ViewMode| -> El<'a> {
        let active = state.view_mode == mode;
        let lit = hover(ui, btn_id);
        row()
            .id(btn_id)
            .size(26.0, 22.0)
            .radius(11.0)
            .center()
            .bg(if active { ACCENT } else { SURFACE_HOVER.with_alpha(0.55 * lit) })
            .child(icon(ico, 11.5, if active { ACCENT_INK } else { TEXT_SECONDARY.lerp(TEXT, lit) }))
    };
    let view_switcher = row()
        .h(28.0)
        .no_shrink()
        .pad(3.0, 3.0, 3.0, 3.0)
        .gap(2.0)
        .radius(14.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.05))
        .stroke(1.0, BORDER_SUBTLE)
        .child(view_seg(ui, view_comfort_id, "list", ViewMode::Comfort))
        .child(view_seg(ui, view_compact_id, "swap", ViewMode::Compact))
        .child(view_seg(ui, view_masonry_id, "grid", ViewMode::Masonry));

    let toolbar_row_2 = row()
        .w_full()
        .no_shrink()
        .align_center()
        .justify_between()
        .gap(10.0)
        .child(sort_pills)
        .child(view_switcher);

    let filter_strip = if state.filter_open {
        let mut strip = row().w_full().no_shrink().gap(6.0).wrap().align_center().child(text("Filter:", font(11.0, TEXT_TERTIARY)).margin(0.0, 4.0, 0.0, 2.0));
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
                    .stroke(1.0, if active { ACCENT.with_alpha(0.45) } else { BORDER_SUBTLE })
                    .child(text(*label, if active { bold(11.0, ACCENT) } else { font(11.0, TEXT_SECONDARY) })),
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
                TEXT_TERTIARY
            } else if danger {
                Color::hex(0xff8a80)
            } else {
                TEXT
            };
            row()
                .id(btn_id)
                .h(28.0)
                .px(10.0)
                .gap(5.0)
                .radius(14.0)
                .align_center()
                .bg(if danger && enabled { Color::hex(0xff5252).with_alpha(0.14 + 0.12 * lit) } else { SURFACE_HOVER.with_alpha(0.75 + 0.25 * lit) })
                .stroke(1.0, BORDER_SUBTLE)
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
                    .child(text(format!("{sel_count} selected"), bold(11.5, ACCENT)))
                    .child(
                        row()
                            .id(batch_all_id)
                            .h(24.0)
                            .px(9.0)
                            .radius(12.0)
                            .center()
                            .bg(SURFACE_HOVER.with_alpha(0.5 + 0.5 * all_lit))
                            .child(text(if all_selected { "Clear" } else { "Select all" }, font(11.0, TEXT))),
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
                .bg(PANEL)
                .stroke(1.0, BORDER_SUBTLE)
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
                        .bg(ACCENT)
                        .child(icon("plus", 11.0, ACCENT_INK))
                        .child(text("New playlist", bold(11.0, ACCENT_INK))),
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
                            .stroke(1.0, BORDER_SUBTLE)
                            .child(text(pl.name.clone(), font(11.0, TEXT).lines(1))),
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
        .child(toolbar_row_1)
        .child(toolbar_row_2)
        .child_opt(filter_strip)
        .child_opt(batch_bar);

    let list_id = id("pl-rows");
    let right_inner_w = if split { (usable - left_w - BENTO_GAP - 28.0).max(240.0) } else { (usable - 28.0).max(240.0) };
    let scroll_list = if state.view_mode == ViewMode::Masonry {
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
            state.selecting,
            &mut state.selected,
            snap,
            playing,
            sounding,
            liked_ids,
            list_id,
            right_inner_w,
            area.h,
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

    let tracks_card = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.84))
        .stroke(1.0, BORDER_SUBTLE)
        .clip()
        .child(sticky_toolbar)
        .child(div().w_full().h(1.0).no_shrink().bg(BORDER_SUBTLE))
        .child(scroll_list);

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

// compact 2x2 metric card with subtle icons and crisp typographic hierarchy
fn build_compact_stats_card<'a>(ui: &mut Ui, stats: &PlaylistStats, rank_stat: Option<&EntityStat>) -> El<'a> {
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
            .stroke(1.0, BORDER_SUBTLE)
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
                    .child(icon(ico, 12.0, if hi { ACCENT } else { TEXT_SECONDARY })),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(label, font(9.5, TEXT_TERTIARY).lines(1)))
                    .child(text(value, bold(14.0, if hi { ACCENT } else { TEXT }).lines(1))),
            )
    };

    col()
        .id(card_id)
        .w_full()
        .no_shrink()
        .radius(CARD_RADIUS)
        .bg(SURFACE.lerp(SURFACE_HOVER, lit * 0.45).with_alpha(0.88))
        .stroke(1.0, if lit > 0.05 { ACCENT.with_alpha(0.35 * lit + 0.15) } else { BORDER_SUBTLE })
        .pad(13.0, 14.0, 14.0, 14.0)
        .gap(9.0)
        .scale(press)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(text("Stats", bold(13.0, TEXT)))
                .child(
                    row()
                        .gap(4.0)
                        .align_center()
                        .child(text("Full stats", font(11.0, TEXT_SECONDARY.lerp(ACCENT, lit))))
                        .child(icon("chevron", 10.5, TEXT_SECONDARY.lerp(ACCENT, lit))),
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
}

// dedicated full playlist stats screen rendered in-place with spacious bento cards
#[allow(clippy::too_many_arguments)]
fn build_full_stats_screen<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    frame: &Frame,
    title: &'a str,
    stats: &PlaylistStats,
    rank_stat: Option<&EntityStat>,
    created_at: Option<i64>,
    back_id: Id,
    action: &mut Action,
) -> El<'a> {
    let now = mochy_core::stats::now_epoch_ms();
    let liked_pct = if stats.total_tracks > 0 {
        (stats.liked_count as f32 / stats.total_tracks as f32 * 100.0).round() as usize
    } else {
        0
    };
    let heard_ratio = if stats.total_tracks > 0 {
        (stats.played_count as f32 / stats.total_tracks as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let heard_pct = (heard_ratio * 100.0).round() as usize;
    let last_str = stats.last_played_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
    let first_str = stats.first_played_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
    let created_str = created_at.map(epoch_ms_month_year).unwrap_or_else(|| "—".into());

    let back_lit = hover(ui, back_id);
    let back_btn = row()
        .id(back_id)
        .h(34.0)
        .px(14.0)
        .gap(7.0)
        .radius(17.0)
        .align_center()
        .bg(SURFACE.lerp(SURFACE_HOVER, back_lit))
        .stroke(1.0, BORDER_SUBTLE)
        .child(icon("arrowLeft", 13.0, TEXT))
        .child(text("Back to playlist", bold(13.0, TEXT)));

    let metric_card = |label: &'static str, value: String, sub_label: String, hi: bool| -> El<'a> {
        col()
            .grow(1.0)
            .min_w(0.0)
            .h(104.0)
            .justify_center()
            .radius(CARD_RADIUS)
            .bg(if hi { ACCENT.with_alpha(0.11) } else { SURFACE.with_alpha(0.88) })
            .stroke(1.0, if hi { ACCENT.with_alpha(0.32) } else { BORDER_SUBTLE })
            .pad(16.0, 18.0, 16.0, 18.0)
            .gap(4.0)
            .child(text(label, font(10.5, TEXT_TERTIARY).lines(1)))
            .child(text(value, bold(24.0, if hi { ACCENT } else { TEXT }).lines(1)))
            .child(text(sub_label, font(11.5, TEXT_SECONDARY).lines(1)))
    };

    let kv = |label: &'static str, value: String| -> El<'a> {
        row()
            .w_full()
            .h(30.0)
            .align_center()
            .justify_between()
            .child(text(label, font(12.5, TEXT_SECONDARY)))
            .child(text(value, bold(12.5, TEXT).lines(1)))
    };

    let header = row()
        .w_full()
        .align_center()
        .justify_between()
        .gap(12.0)
        .child(
            row()
                .gap(14.0)
                .align_center()
                .child(back_btn)
                .child(
                    col()
                        .gap(2.0)
                        .child(text("FULL PLAYLIST STATS", font(10.5, ACCENT)))
                        .child(text_raw(title, bold(22.0, TEXT).lines(1))),
                ),
        )
        .child_opt(rank_stat.map(|rs| {
            row()
                .h(32.0)
                .px(14.0)
                .radius(16.0)
                .align_center()
                .bg(ACCENT.with_alpha(0.16))
                .stroke(1.0, ACCENT.with_alpha(0.38))
                .child(text(format!("#{} · {} Tier", rs.rank, rs.tier), bold(12.5, ACCENT)))
        }));

    let top_metrics = row()
        .w_full()
        .gap(BENTO_GAP)
        .child(metric_card(
            "PLAYLIST RANK",
            match rank_stat {
                Some(rs) => format!("#{}", rs.rank),
                None => "—".into(),
            },
            match rank_stat {
                Some(rs) => format!("{} Tier overall", rs.tier),
                None => "Local & synced playlists".into(),
            },
            rank_stat.is_some(),
        ))
        .child(metric_card("AFFINITY SCORE", format!("{:.1}", stats.score), format!("{:.1} avg plays/track", stats.avg_plays), false))
        .child(metric_card("TOTAL PLAYS", format_num(stats.total_plays), format!("{} tracks heard", stats.played_count), false))
        .child(metric_card("LISTENING TIME", mochy_core::stats::format_short_duration(stats.total_listen_ms), format!("{} runtime", format_runtime(stats.total_runtime_secs)), false));

    let overview_card = col()
        .grow(1.0)
        .min_w(0.0)
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(4.0)
        .child(text("Overview & Diversity", bold(14.5, TEXT)).margin(0.0, 0.0, 6.0, 0.0))
        .child(kv("Total tracks", format_num(stats.total_tracks)))
        .child(kv("Liked tracks", format!("{} ({}%)", stats.liked_count, liked_pct)))
        .child(kv("Unique artists", format_num(stats.unique_artists)))
        .child(kv("Unique albums", format_num(stats.unique_albums)))
        .child(kv("Average track length", clock(stats.avg_track_secs)))
        .child(kv(
            "Longest track",
            stats.longest.as_ref().map(|(t, d)| format!("{} ({})", t, clock(*d))).unwrap_or_else(|| "—".into()),
        ))
        .child(kv(
            "Shortest track",
            stats.shortest.as_ref().map(|(t, d)| format!("{} ({})", t, clock(*d))).unwrap_or_else(|| "—".into()),
        ));

    let coverage_card = col()
        .grow(1.0)
        .min_w(0.0)
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(10.0)
        .child(text("Coverage & Timeline", bold(14.5, TEXT)))
        .child(
            col()
                .w_full()
                .gap(7.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(text("Tracks played at least once", font(12.5, TEXT_SECONDARY)))
                        .child(text(format!("{}/{} ({heard_pct}%)", stats.played_count, stats.total_tracks), bold(12.5, ACCENT))),
                )
                .child(
                    row()
                        .w_full()
                        .h(10.0)
                        .radius(5.0)
                        .bg(Color::WHITE.with_alpha(0.08))
                        .clip()
                        .child_if(heard_ratio > 0.005, || div().grow(heard_ratio).h(10.0).radius(5.0).bg(ACCENT))
                        .child_if(heard_ratio < 0.995, || div().grow((1.0 - heard_ratio).max(0.001)).h(10.0)),
                ),
        )
        .child(col().w_full().gap(2.0).child(kv("Last played", last_str)).child(kv("First played", first_str)).child(kv("Created", created_str)));

    let most_played_card = col()
        .grow(1.0)
        .min_w(0.0)
        .radius(CARD_RADIUS)
        .bg(SURFACE.with_alpha(0.88))
        .stroke(1.0, BORDER_SUBTLE)
        .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
        .gap(12.0)
        .child(text("Most Played Track", bold(14.5, TEXT)))
        .child(match &stats.most_played {
            Some((song, plays)) => {
                let mp_id = id("pl-full-mp");
                let lit = hover(ui, mp_id);
                if ui.clicked(mp_id) {
                    *action = Action::Play(vec![song.clone()], 0);
                }
                let thumb = covers.get(&song.thumbnail, 60.0, 60.0);
                row()
                    .id(mp_id)
                    .w_full()
                    .gap(14.0)
                    .pad(12.0, 14.0, 12.0, 14.0)
                    .radius(14.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.04 + 0.05 * lit))
                    .stroke(1.0, BORDER_SUBTLE)
                    .child(
                        div()
                            .size(60.0, 60.0)
                            .no_shrink()
                            .radius(10.0)
                            .bg(SURFACE_HOVER)
                            .clip()
                            .child_opt(thumb.map(|t| image(t).size(60.0, 60.0))),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(text(song.title.clone(), bold(15.0, TEXT).lines(1)))
                            .child(text(song.artist_names(), font(12.5, TEXT_SECONDARY).lines(1)))
                            .child(text(format!("{plays} plays"), bold(12.0, ACCENT))),
                    )
            }
            None => text("No plays recorded in this playlist yet.", font(12.5, TEXT_TERTIARY)),
        });

    let bar_list = |heading: &'static str, items: &[(String, usize, usize)]| -> El<'a> {
        let mut c = col()
            .grow(1.0)
            .min_w(0.0)
            .radius(CARD_RADIUS)
            .bg(SURFACE.with_alpha(0.88))
            .stroke(1.0, BORDER_SUBTLE)
            .pad(CARD_PAD, CARD_PAD + 2.0, CARD_PAD, CARD_PAD + 2.0)
            .gap(10.0)
            .child(text(heading, bold(14.5, TEXT)));
        if items.is_empty() {
            return c.child(text("No data yet.", font(12.5, TEXT_TERTIARY)));
        }
        let max_val = items.first().map(|a| if a.1 > 0 { a.1 } else { a.2 }).unwrap_or(1).max(1) as f32;
        for (idx, (name, plays, tracks)) in items.iter().enumerate() {
            let val = if *plays > 0 { *plays } else { *tracks };
            let frac = (val as f32 / max_val).clamp(0.05, 1.0);
            let label = if *plays > 0 {
                format!("{plays} plays · {tracks} trk")
            } else if *tracks == 1 {
                "1 track".to_string()
            } else {
                format!("{tracks} tracks")
            };
            c = c.child(
                col()
                    .w_full()
                    .gap(5.0)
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
                                    .child(text(format!("#{}", idx + 1), bold(12.0, TEXT_TERTIARY)).no_shrink())
                                    .child(text(name.clone(), font(13.0, TEXT).lines(1)).grow(1.0).min_w(0.0)),
                            )
                            .child(text(label, font(11.5, TEXT_SECONDARY).lines(1)).no_shrink()),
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
        c
    };

    col()
        .scroll_y(id("pl-full-stats-scroll"))
        .w_full()
        .h_full()
        .gap(BENTO_GAP)
        .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
        .child(header)
        .child(top_metrics)
        .child(row().w_full().gap(BENTO_GAP).child(overview_card).child(coverage_card))
        .child(most_played_card)
        .child(
            row()
                .w_full()
                .gap(BENTO_GAP)
                .child(bar_list("Top Artists in This Playlist", &stats.top_artists))
                .child(bar_list("Top Albums in This Playlist", &stats.top_albums)),
        )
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
                artwork::artwork(covers, Art::Generated { style, title, seed: pid, artwork: seed_art }, Shape::Rounded(16.0), size, size)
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
                None => div().size(half, half).no_shrink().bg(SURFACE_HOVER),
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
            .stroke(1.0, BORDER_SUBTLE)
            .child(row().size(size, half).child(t0).child(t1))
            .child(row().size(size, half).child(t2).child(t3));
    }

    let url = collection.and_then(|c| c.cover.as_deref()).or(fallback_cover);
    match url.and_then(|u| covers.get(u, size, size)) {
        Some(tex) => image(tex).size(size, size).no_shrink().radius(16.0).stroke(1.0, BORDER_SUBTLE),
        None => row()
            .size(size, size)
            .no_shrink()
            .radius(16.0)
            .center()
            .bg(SURFACE_HOVER)
            .stroke(1.0, BORDER_SUBTLE)
            .child(icon("music", 36.0, TEXT_SECONDARY)),
    }
}

// true Pinterest-style masonry: equal fixed-width columns, natural uncropped aspect ratios, image-dominant pins with wrapped captions
#[allow(clippy::too_many_arguments)]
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
    let pin_gap = 18.0;
    let cols = if inner_w >= 1120.0 {
        5
    } else if inner_w >= 860.0 {
        4
    } else if inner_w >= 580.0 {
        3
    } else {
        2
    };
    let col_w = ((inner_w - gap * (cols - 1) as f32) / cols as f32).floor().max(120.0);

    let scroll = col()
        .scroll_y(list_id)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(14.0, 14.0, 22.0, 14.0)
        .gap(14.0);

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
                .child(text_raw(crate::i18n::tr(message.as_str().into()), font(14.0, TEXT_SECONDARY)))
                .child(
                    row()
                        .id(id("pl-retry"))
                        .h(36.0)
                        .px(18.0)
                        .radius(18.0)
                        .center()
                        .bg(ACCENT)
                        .child(text("Try again", bold(13.0, ACCENT_INK))),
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
                        .child(icon("music", 32.0, TEXT_TERTIARY))
                        .child(text(heading, bold(15.5, TEXT)))
                        .child(text(body, font(13.0, TEXT_SECONDARY))),
                );
            }

            // normalize listening time across visible tracks so every pin scales smoothly with zero outliers
            let max_listen_ms = visible_indices
                .iter()
                .filter_map(|&idx| snap.and_then(|s| s.song_stats.get(&all_songs[idx].id)).map(|st| st.play_time_ms))
                .max()
                .unwrap_or(0);

            let dots_h = 20.0;
            // exact greedy shortest-column waterfall placement (no variable text height -> zero unexpected gaps)
            let mut col_heights = vec![0.0f32; cols];
            let mut col_items: Vec<Vec<(usize, usize, f32, i64)>> = vec![Vec::new(); cols];

            for (vis_i, &src_i) in visible_indices.iter().enumerate() {
                let song = &all_songs[src_i];
                let listen_ms = snap.and_then(|s| s.song_stats.get(&song.id)).map_or(0, |st| st.play_time_ms);
                let ratio = pinterest_aspect(&song.id, listen_ms, max_listen_ms);
                let art_h = (col_w * ratio).round().max(84.0);
                let pin_h = art_h + dots_h + pin_gap;

                let best = col_heights
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                col_items[best].push((vis_i, src_i, art_h, listen_ms));
                col_heights[best] += pin_h;
            }

            // trigger remote continuation pagination near the bottom of the tallest column
            if let Some(token) = collection.continuation.as_ref() {
                let max_h = col_heights.iter().copied().fold(0.0f32, f32::max);
                let scroll_y = ui.scroll_offset(list_id);
                if !loading_more && scroll_y + viewport_h >= max_h - 320.0 {
                    *action = Action::LoadMore(pid.to_string(), token.clone());
                }
            }

            let mut columns: Vec<El<'a>> = Vec::with_capacity(cols);
            for items in col_items {
                // explicit fixed width on every column prevents any single column from stretching wider
                let mut col_el = col().w(col_w).no_shrink().gap(pin_gap);
                for (vis_i, src_i, art_h, listen_ms) in items {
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

                    // sharp cover-cropped high-res artwork centered inside frameless rounded bounds (never stretched)
                    let side = col_w.max(art_h);
                    let off_x = ((col_w - side) * 0.5).round();
                    let off_y = ((art_h - side) * 0.5).round();
                    let tex = covers.get(&song.thumbnail, side, side);
                    let listen_label = if listen_ms > 0 {
                        mochy_core::stats::format_short_duration(listen_ms)
                    } else {
                        String::new()
                    };

                    // pure frameless rounded image: zero border/frame at rest
                    let mut art = div()
                        .id(me)
                        .w(col_w)
                        .h(art_h)
                        .no_shrink()
                        .radius(16.0)
                        .clip()
                        .bg(SURFACE_HOVER)
                        .child_opt(tex.map(|t| image(t).size(side, side).offset(off_x, off_y)));

                    if selecting && is_checked {
                        art = art.stroke(2.0, ACCENT);
                    } else if current {
                        art = art.stroke(2.0, ACCENT.with_alpha(0.85));
                    }

                    let art = art
                        .child_if(selecting, || {
                            row()
                                .absolute(Some(10.0), None, None, Some(10.0))
                                .size(22.0, 22.0)
                                .radius(7.0)
                                .center()
                                .bg(if is_checked { ACCENT } else { Color::BLACK.with_alpha(0.55) })
                                .stroke(1.5, if is_checked { ACCENT } else { Color::WHITE.with_alpha(0.8) })
                                .child_if(is_checked, || icon("check", 12.0, ACCENT_INK))
                        })
                        .child_if(!selecting && (current || lit > 0.04), || {
                            let overlay_alpha = if current { 0.90 } else { lit };
                            div()
                                .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                                .opacity(overlay_alpha)
                                .bg(Color::BLACK.with_alpha(0.40))
                                .child(
                                    row()
                                        .id(like)
                                        .absolute(Some(10.0), Some(10.0), None, None)
                                        .size(30.0, 30.0)
                                        .radius(15.0)
                                        .center()
                                        .bg(Color::BLACK.with_alpha(0.55 + 0.25 * like_lit))
                                        .child(icon(if liked { "heartFilled" } else { "heart" }, 13.5, if liked { ACCENT } else { Color::WHITE })),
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
                                                .bg(if current { ACCENT } else { Color::WHITE.with_alpha(0.92) })
                                                .shadow(4.0, 14.0, Color::BLACK.with_alpha(0.45))
                                                .child(icon(if current && sounding { "pause" } else { "play" }, 15.0, if current { ACCENT_INK } else { Color::BLACK })),
                                        ),
                                )
                                .child(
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
                                                .child(text(song.artist_names(), font(10.5, Color::WHITE.with_alpha(0.82)).lines(1)).grow(1.0).min_w(0.0))
                                                .child_if(!listen_label.is_empty(), || text(listen_label, bold(10.5, ACCENT).lines(1)).no_shrink()),
                                        ),
                                )
                        });

                    // quiet Pinterest "•••" tucked directly under bottom-right of the frameless artwork
                    let dots = row()
                        .w(col_w)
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
                                .child(icon("more", 13.5, TEXT_TERTIARY.lerp(TEXT, lit.max(more_lit)))),
                        );

                    col_el = col_el.child(col().w(col_w).no_shrink().child(art).child(dots));
                }
                columns.push(col_el);
            }

            let mut grid = row().w_full().gap(gap).align_start();
            for c in columns {
                grid = grid.child(c);
            }
            let out = scroll.child(grid);
            if loading_more {
                out.child(row().w_full().h(44.0).center().child(text("Loading more tracks…", font(12.5, TEXT_TERTIARY))))
            } else {
                out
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
                .child(text_raw(crate::i18n::tr(message.as_str().into()), font(14.0, TEXT_SECONDARY)))
                .child(
                    row()
                        .id(id("pl-retry"))
                        .h(36.0)
                        .px(18.0)
                        .radius(18.0)
                        .center()
                        .bg(ACCENT)
                        .child(text("Try again", bold(13.0, ACCENT_INK))),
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
                        .child(icon("music", 32.0, TEXT_TERTIARY))
                        .child(text(heading, bold(15.5, TEXT)))
                        .child(text(body, font(13.0, TEXT_SECONDARY))),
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
                    .bg(SURFACE_HOVER)
                    .clip()
                    .child_opt(thumb.map(|t| image(t).size(thumb_sz, thumb_sz)))
                    .child_if(show_overlay, || {
                        div()
                            .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .center()
                            .bg(Color::BLACK.with_alpha(if current { 0.58 } else { 0.45 * lit }))
                            .child(icon(if current && sounding { "volume" } else { "play" }, if compact { 14.0 } else { 15.0 }, TEXT))
                    });

                let album_name = song.album.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty());
                let subtitle = match album_name {
                    Some(alb) => format!("{} · {alb}", song.artist_names()),
                    None => song.artist_names(),
                };

                let row_bg = if selecting && is_checked {
                    ACCENT.with_alpha(0.14)
                } else if current {
                    PILL_ACTIVE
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
                                    .bg(if is_checked { ACCENT } else { Color::TRANSPARENT })
                                    .stroke(1.5, if is_checked { ACCENT } else { TEXT_TERTIARY })
                                    .child_if(is_checked, || icon("check", 12.0, ACCENT_INK)),
                            )
                    })
                    .child(art)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.5)
                            .child(text_raw(song.title.as_str(), bold(title_sz, if current { ACCENT } else { TEXT }).lines(1)))
                            .child(text(subtitle, font(sub_sz, TEXT_SECONDARY).lines(1))),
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
                        .child(icon(if liked { "heartFilled" } else { "heart" }, 14.5, if liked { ACCENT } else { TEXT_SECONDARY.lerp(TEXT, like_lit) }));
                    let more_btn = row()
                        .id(more)
                        .w(MORE_W)
                        .h(30.0)
                        .no_shrink()
                        .radius(8.0)
                        .center()
                        .opacity(if lit > 0.02 { lit } else { 0.0 })
                        .bg(SURFACE_HOVER.with_alpha(more_lit))
                        .child(icon("more", 14.5, TEXT_SECONDARY.lerp(TEXT, more_lit)));
                    line = line.child(like_btn).child(more_btn);
                }

                line = line.child(text(song.duration.map(clock).unwrap_or_default(), font(12.0, TEXT_TERTIARY).lines(1)).w(TIME_W).no_shrink());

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
                            .child(icon("list", 14.0, TEXT_TERTIARY.lerp(TEXT, lit.max(grip_lit)))),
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
                        .child(text("Loading more tracks…", font(12.5, TEXT_TERTIARY))),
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

fn civil_year_month(epoch_ms: i64) -> (i32, u32) {
    let days = epoch_ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32)
}

fn epoch_ms_year(epoch_ms: i64) -> String {
    civil_year_month(epoch_ms).0.to_string()
}

fn epoch_ms_month_year(epoch_ms: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, m) = civil_year_month(epoch_ms);
    let label = MONTHS.get(m.saturating_sub(1) as usize).copied().unwrap_or("");
    format!("{label} {y}")
}
