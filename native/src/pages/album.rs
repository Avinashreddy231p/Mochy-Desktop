// True 5-tile Album Bento Grid screen:
//   Row 1 (60/40): Hero (sleeve + peeking CD disc) | Album Pulse (2x2 KPIs -> Full Stats)
//   Row 2 (66/34): Tracklist (Tracks | Artists, search, sort, heat bars) | Spotlight & Info
//   Row 3 (100%):  More like this (always-visible horizontal CD disc shelf)
// Adapts cleanly across wide (>= 980), medium (680..979), and narrow (< 680) viewports.

use super::playlist::{build_cd_thumb, PlaylistMotion};
use super::shelves::Frame;
use super::{Covers, Opened};
use crate::backend::{Collection, CollectionId};
use crate::gfx::{Color, Rect};
use crate::theme::{bold, font, ACCENT, ACCENT_INK, BORDER_SUBTLE, PILL_ACTIVE, SURFACE, SURFACE_HOVER, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};
use mochy_core::library::{EntityStat, LibrarySnapshot};
use mochy_core::local::LocalTrack;
use mochy_core::youtube::models::SongItem;
use std::collections::{HashMap, HashSet};

const GAP: f32 = 14.0;
const CARD_R: f32 = 20.0;
const PAD: f32 = 18.0;

const SORTS: [&str; 6] = ["Track #", "Title", "Artist", "Duration", "Plays", "Liked"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumViewMode {
    #[default]
    Comfort,
    Compact,
    Masonry,
    Pinterest,
}

impl AlbumViewMode {
    pub fn is_grid(self) -> bool {
        matches!(self, Self::Masonry | Self::Pinterest)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumTab {
    #[default]
    Tracks,
    Artists,
}

#[derive(Default)]
pub struct AlbumUiState {
    pub sort: usize,
    pub sort_desc: bool,
    pub search_open: bool,
    pub search: String,
    pub content_tab: AlbumTab,
    pub view_mode: AlbumViewMode,
    pub horizontal_grid: bool,
    pub full_stats: bool,
    pub chart_days: usize,
    pub chart_metric_time: bool,
    pub selected_day_idx: Option<usize>,
    pub artist_avatars: HashMap<String, String>,
    pub analytics: Option<Box<mochy_core::playlist_analytics::PlaylistAnalytics>>,
    analytics_loading: bool,
    avatars_requested: bool,
    last_id: String,
}

impl AlbumUiState {
    pub fn reset_for(&mut self, aid: &str) {
        if self.last_id != aid {
            self.last_id = aid.to_string();
            self.sort = 0;
            self.sort_desc = false;
            self.search_open = false;
            self.search.clear();
            self.content_tab = AlbumTab::Tracks;
            self.full_stats = false;
            self.selected_day_idx = None;
            self.analytics = None;
            self.analytics_loading = false;
            self.avatars_requested = false;
        }
        if self.chart_days == 0 {
            self.chart_days = 14;
        }
    }

    pub fn accept_analytics(&mut self, data: mochy_core::playlist_analytics::PlaylistAnalytics) {
        self.analytics_loading = false;
        let expected = format!("album:{}", self.last_id);
        if data.playlist_id == expected {
            self.analytics = Some(Box::new(data));
        }
    }

    pub fn accept_avatars(&mut self, found: Vec<(String, String)>) {
        for (name_low, url) in found {
            self.artist_avatars.insert(name_low, url);
        }
    }
}

pub enum Action {
    None,
    Back,
    Retry,
    Play(Vec<SongItem>, usize),
    Shuffle(Vec<SongItem>),
    Download,
    OpenDownloads,
    AlbumMenu(Id, bool),
    ToggleLike(SongItem),
    RowMenu(SongItem, Id, bool),
    OpenArtist(String, String),
    OpenAlbum(Opened),
    OpenOnline,
    FetchArtistAvatars(Vec<(Option<String>, String)>),
    RequestAnalytics(String, Vec<SongItem>, usize, usize, String),
}

struct AlbumSummary {
    total_tracks: usize,
    heard_tracks: usize,
    total_runtime_secs: i64,
    total_plays: usize,
    total_listen_ms: i64,
    first_played_at: Option<i64>,
    last_played_at: Option<i64>,
    max_track_plays: usize,
    top_track_idx: Option<usize>,
}

impl AlbumSummary {
    fn compute(songs: &[SongItem], snap: Option<&LibrarySnapshot>) -> Self {
        let mut heard_tracks = 0usize;
        let mut total_runtime_secs = 0i64;
        let mut total_plays = 0usize;
        let mut total_listen_ms = 0i64;
        let mut first_played_at: Option<i64> = None;
        let mut last_played_at: Option<i64> = None;
        let mut max_track_plays = 0usize;
        let mut top_track_idx: Option<usize> = None;
        for (i, s) in songs.iter().enumerate() {
            if let Some(d) = s.duration.filter(|&d| d > 0) {
                total_runtime_secs += d;
            }
            if let Some(st) = snap.and_then(|sn| sn.song_stats.get(&s.id)) {
                if st.plays > 0 {
                    heard_tracks += 1;
                }
                total_plays += st.plays;
                total_listen_ms += st.play_time_ms;
                if st.plays > max_track_plays {
                    max_track_plays = st.plays;
                    top_track_idx = Some(i);
                }
                if let Some(fp) = st.first_played_at {
                    first_played_at = Some(first_played_at.map_or(fp, |c| c.min(fp)));
                }
                if let Some(lp) = st.last_played_at {
                    last_played_at = Some(last_played_at.map_or(lp, |c| c.max(lp)));
                }
            }
        }
        Self {
            total_tracks: songs.len(),
            heard_tracks,
            total_runtime_secs,
            total_plays,
            total_listen_ms,
            first_played_at,
            last_played_at,
            max_track_plays,
            top_track_idx,
        }
    }
}

fn clean_artist_names(song: &SongItem) -> String {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(song.artists.len());
    for a in &song.artists {
        let n = a.name.trim();
        if !n.is_empty() && seen.insert(n.to_lowercase()) {
            out.push(n);
        }
    }
    out.join(", ")
}

fn album_type_badge(title: &str, count: usize) -> &'static str {
    let low = title.to_lowercase();
    if low.contains("soundtrack") || low.contains("ost") {
        "Soundtrack"
    } else if count > 0 && count <= 2 {
        "Single"
    } else if (3..=6).contains(&count) {
        "EP"
    } else {
        "Album"
    }
}

fn fmt_num(n: usize) -> String {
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

fn fmt_dur(secs: i64) -> String {
    let s = secs.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

fn fmt_runtime(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    let mins = (secs + 30) / 60;
    let hrs = mins / 60;
    let rem = mins % 60;
    if hrs > 0 { format!("{hrs}h {rem}m") } else { format!("{mins} min") }
}

fn bento_tile<'a>() -> El<'a> {
    col()
        .min_w(0.0)
        .radius(CARD_R)
        .clip()
        .bg(SURFACE.with_alpha(0.86))
        .stroke(1.0, *BORDER_SUBTLE)
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    state: &'a mut AlbumUiState,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    frame: &Frame,
    _area: Rect,
    opened: &'a Opened,
    loaded: Option<&'a Result<Collection, String>>,
    snap: Option<&LibrarySnapshot>,
    album_stat: Option<&EntityStat>,
    local_tracks: &[LocalTrack],
    liked_ids: &HashSet<String>,
    downloaded_ids: &HashSet<String>,
    active_download_ids: &HashSet<String>,
    playing: Option<&str>,
    sounding: bool,
    is_local: bool,
    motion: PlaylistMotion,
) -> (El<'a>, Action) {
    let aid_str = match &opened.id {
        CollectionId::Album(id) => id.as_str(),
        CollectionId::Playlist(id) => id.as_str(),
    };
    state.reset_for(aid_str);

    let collection = loaded.and_then(|r| r.as_ref().ok());
    let all_songs = collection.map_or(&[][..], |c| c.songs.as_slice());
    let title = collection.map_or(opened.title.as_str(), |c| c.title.as_str());
    let summary = AlbumSummary::compute(all_songs, snap);
    let mut action = Action::None;

    // Smooth reversible morph into Full Album Stats
    let stats_morph = ui.flag(id("alb-full-stats-morph"), state.full_stats, if state.full_stats { 0.45 } else { 0.28 });
    if state.full_stats || stats_morph > 0.005 {
        if ui.clicked(id("alb-stats-back")) {
            state.full_stats = false;
        }
        if state.full_stats && state.analytics.is_none() && !state.analytics_loading && !all_songs.is_empty() {
            state.analytics_loading = true;
            let total_ranked = snap.map_or(0, |s| s.album_stats.values().filter(|st| st.rank > 0).count());
            action = Action::RequestAnalytics(
                format!("album:{aid_str}"),
                all_songs.to_vec(),
                album_stat.map_or(0, |r| r.rank),
                total_ranked,
                album_stat.map(|r| r.tier.clone()).unwrap_or_default(),
            );
        }
        let activity = snap.and_then(|s| s.playlist_activity.get(&format!("album:{aid_str}")));
        let el = build_full_stats(
            state,
            ui,
            covers,
            frame,
            title,
            all_songs,
            &summary,
            album_stat,
            activity,
            snap,
            liked_ids,
            stats_morph,
            &mut action,
        );
        return (el, action);
    }

    // Input handling
    let back_id = id("collection-back");
    let play_id = id("alb-play");
    let shuffle_id = id("alb-shuffle");
    let dl_id = id("alb-dl");
    let more_id = id("alb-more");
    let online_id = id("alb-open-online");
    let pulse_id = id("alb-pulse-tile");
    let search_open_id = id("alb-search-open");
    let search_clear_id = id("alb-search-clear");
    let tab_tracks_id = id("alb-tab-tracks");
    let tab_artists_id = id("alb-tab-artists");
    let view_comfort_id = id("alb-v-comfort");
    let view_compact_id = id("alb-v-compact");
    let view_masonry_id = id("alb-v-masonry");
    let view_pin_id = id("alb-v-pin");
    let dir_toggle_id = id("alb-grid-dir");

    if ui.clicked(back_id) {
        action = Action::Back;
    }
    if ui.clicked(id("alb-retry")) {
        action = Action::Retry;
    }
    if ui.clicked(pulse_id) {
        state.full_stats = true;
    }
    if is_local && ui.clicked(online_id) {
        action = Action::OpenOnline;
    }
    if ui.clicked(search_open_id) {
        state.search_open = true;
    }
    if ui.clicked(search_clear_id) {
        state.search.clear();
        state.search_open = false;
    }
    if ui.clicked(tab_tracks_id) {
        state.content_tab = AlbumTab::Tracks;
    }
    if ui.clicked(tab_artists_id) {
        state.content_tab = AlbumTab::Artists;
    }
    if ui.clicked(view_comfort_id) {
        state.view_mode = AlbumViewMode::Comfort;
    }
    if ui.clicked(view_compact_id) {
        state.view_mode = AlbumViewMode::Compact;
    }
    if ui.clicked(view_masonry_id) {
        state.view_mode = AlbumViewMode::Masonry;
    }
    if ui.clicked(view_pin_id) {
        state.view_mode = AlbumViewMode::Pinterest;
    }
    if state.view_mode.is_grid() && ui.clicked(dir_toggle_id) {
        state.horizontal_grid = !state.horizontal_grid;
    }
    for i in 0..SORTS.len() {
        if ui.clicked(id_at("alb-sort", i)) {
            if state.sort == i && i != 0 {
                state.sort_desc = !state.sort_desc;
            } else {
                state.sort = i;
                state.sort_desc = matches!(i, 4 | 5);
            }
        }
    }

    // Deduplicated artists sorted by album-artist match, then track count across the album
    let subtitle_hint = collection.map(|c| c.subtitle.as_str()).unwrap_or("");
    let album_artist_hint: Option<String> = subtitle_hint
        .split('·')
        .map(str::trim)
        .find(|part| {
            let low = part.to_lowercase();
            !part.is_empty()
                && !(part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit()))
                && !matches!(low.as_str(), "album" | "ep" | "single" | "soundtrack" | "playlist")
                && !low.ends_with("tracks")
                && !low.ends_with("track")
                && !low.ends_with("songs")
                && !low.ends_with("song")
        })
        .map(|s| s.to_lowercase());
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut artist_order: Vec<(String, String, usize)> = Vec::new();
    for s in all_songs {
        let mut seen_song = HashSet::new();
        for a in &s.artists {
            let n = a.name.trim();
            if n.is_empty() {
                continue;
            }
            let k = n.to_lowercase();
            if !seen_song.insert(k.clone()) {
                continue;
            }
            if let Some(cnt) = artist_counts.get_mut(&k) {
                *cnt += 1;
            } else {
                artist_counts.insert(k, 1);
                artist_order.push((a.id.clone().unwrap_or_default(), n.to_string(), artist_order.len()));
            }
        }
    }
    let is_album_artist = |name: &str| -> bool {
        let low = name.trim().to_lowercase();
        if let Some(ref hint) = album_artist_hint {
            hint == &low || hint.contains(&low) || low.contains(hint.as_str())
        } else {
            false
        }
    };
    artist_order.sort_by(|a, b| {
        let a_match = is_album_artist(&a.1);
        let b_match = is_album_artist(&b.1);
        let a_cnt = artist_counts.get(&a.1.to_lowercase()).copied().unwrap_or(0);
        let b_cnt = artist_counts.get(&b.1.to_lowercase()).copied().unwrap_or(0);
        b_match
            .cmp(&a_match)
            .then_with(|| b_cnt.cmp(&a_cnt))
            .then_with(|| a.2.cmp(&b.2))
    });
    let primary_artist_key = artist_order.first().map(|(_, n, _)| n.to_lowercase());
    let all_album_artists: Vec<(String, String)> = artist_order.into_iter().map(|(id, n, _)| (id, n)).collect();
    let extra_artists = all_album_artists.len().saturating_sub(3);
    let album_artists: Vec<(String, String)> = all_album_artists.into_iter().take(3).collect();
    for (i, (aid, name)) in album_artists.iter().enumerate() {
        if ui.clicked(id_at("alb-hero-artist", i)) {
            action = Action::OpenArtist(aid.clone(), name.clone());
        }
    }
    if extra_artists > 0 && ui.clicked(id("alb-hero-artist-more")) {
        state.content_tab = AlbumTab::Artists;
    }

    // Filter + sort visible tracks
    let query = state.search.trim().to_lowercase();
    let mut visible: Vec<usize> = all_songs
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            query.is_empty()
                || s.title.to_lowercase().contains(&query)
                || clean_artist_names(s).to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();
    if state.sort != 0 {
        visible.sort_by(|&a, &b| {
            let sa = &all_songs[a];
            let sb = &all_songs[b];
            let ord = match state.sort {
                1 => sa.title.to_lowercase().cmp(&sb.title.to_lowercase()),
                2 => clean_artist_names(sa).to_lowercase().cmp(&clean_artist_names(sb).to_lowercase()),
                3 => sa.duration.unwrap_or(0).cmp(&sb.duration.unwrap_or(0)),
                4 => {
                    let pa = snap.and_then(|sn| sn.song_stats.get(&sa.id)).map_or(0, |st| st.plays);
                    let pb = snap.and_then(|sn| sn.song_stats.get(&sb.id)).map_or(0, |st| st.plays);
                    pa.cmp(&pb)
                }
                5 => liked_ids.contains(&sa.id).cmp(&liked_ids.contains(&sb.id)),
                _ => a.cmp(&b),
            };
            if state.sort_desc { ord.reverse() } else { ord }
        });
    }

    let ordered_songs = || -> Vec<SongItem> { visible.iter().map(|&i| all_songs[i].clone()).collect() };
    if !visible.is_empty() && ui.clicked(play_id) {
        action = Action::Play(ordered_songs(), 0);
    }
    if !visible.is_empty() && ui.clicked(shuffle_id) {
        action = Action::Shuffle(ordered_songs());
    }
    let can_dl = !is_local && !all_songs.is_empty();
    let dl_done = all_songs.iter().filter(|s| downloaded_ids.contains(&s.id)).count();
    let dl_active = all_songs.iter().any(|s| active_download_ids.contains(&s.id));
    let dl_all = !all_songs.is_empty() && dl_done >= all_songs.len();
    let dl_pct = if all_songs.is_empty() { 0.0 } else { (dl_done as f32 / all_songs.len() as f32).clamp(0.0, 1.0) };
    if can_dl && ui.clicked(dl_id) {
        action = if dl_active || dl_all { Action::OpenDownloads } else { Action::Download };
    }
    if ui.clicked(more_id) {
        action = Action::AlbumMenu(more_id, false);
    }
    if ui.context_clicked(more_id) {
        action = Action::AlbumMenu(more_id, true);
    }

    // Responsive breakpoints based on actual usable width
    let usable = (frame.width - frame.content_x - frame.gutter).max(260.0);
    let wide = usable >= 980.0;
    let medium = usable >= 680.0;

    let sleeve_sz = if wide {
        134.0
    } else if medium {
        110.0
    } else {
        92.0
    };
    let disc_d = sleeve_sz * 0.90;
    let cd_peek = sleeve_sz * 0.50;
    let cover_url = collection.and_then(|c| c.cover.as_deref()).or(opened.cover.as_deref());
    let playing_here = all_songs.iter().any(|s| Some(s.id.as_str()) == playing);
    let sounding_here = playing_here && sounding;

    // roll-out ease on open + continuous rolling spin in place when actively playing
    let roll_t = {
        let p = motion.artwork_progress.clamp(0.0, 1.0);
        1.0 - (1.0 - p).powi(3)
    };
    if sounding_here {
        ui.keep_moving();
    }
    let spin_angle = if sounding_here {
        ui.time() * 2.1
    } else {
        // settle neatly based on open roll-out so the disc physically rolls out from behind the sleeve
        roll_t * std::f32::consts::PI * 1.5
    };
    let vinyl_slide_x = -cd_peek * (1.0 - roll_t);

    // ── TILE 1: ALBUM HERO (Sleeve + rolling grooved vinyl + printed label) ──
    let sleeve_art = match cover_url.and_then(|u| covers.get(u, sleeve_sz, sleeve_sz)) {
        Some(img) => image(img).size(sleeve_sz, sleeve_sz).radius(12.0).no_shrink(),
        None => row().size(sleeve_sz, sleeve_sz).radius(12.0).no_shrink().center().bg(Color::WHITE.with_alpha(0.06)).child(icon("album", 32.0, *TEXT_TERTIARY)),
    };
    let label_d = disc_d * 0.44;
    let vinyl_label = match cover_url.and_then(|u| covers.get(u, label_d, label_d)) {
        Some(img) => image(img).size(label_d, label_d).radius(label_d * 0.5),
        None => row().size(label_d, label_d).radius(label_d * 0.5).center().bg(Color::hex(0x2c2c36)).child(icon("album", 14.0, *TEXT_TERTIARY)),
    };
    let vinyl_disc = {
        let mut v = div()
            .size(disc_d, disc_d)
            .no_shrink()
            .radius(disc_d * 0.5)
            .clip()
            .bg(Color::hex(0x0c0c10))
            .stroke(1.0, Color::WHITE.with_alpha(0.18));
        // subtle concentric vinyl grooves
        for &(frac, alpha) in &[(0.91f32, 0.10f32), (0.81, 0.065), (0.71, 0.09), (0.61, 0.06), (0.52, 0.08)] {
            let gd = disc_d * frac;
            v = v.child(
                div()
                    .absolute(Some((disc_d - gd) * 0.5), None, None, Some((disc_d - gd) * 0.5))
                    .size(gd, gd)
                    .radius(gd * 0.5)
                    .stroke(1.0, Color::WHITE.with_alpha(alpha)),
            );
        }
        // rolling specular shimmer markers traveling around the grooves
        let cx = disc_d * 0.5;
        let cy = disc_d * 0.5;
        for &(r_frac, phase, dot_sz, alpha) in &[
            (0.84f32, 0.0f32, 5.0f32, 0.34f32),
            (0.84, std::f32::consts::PI, 5.0, 0.26),
            (0.74, 0.35, 4.0, 0.24),
            (0.74, std::f32::consts::PI + 0.35, 4.0, 0.20),
            (0.64, -0.3, 3.5, 0.22),
            (0.64, std::f32::consts::PI - 0.3, 3.5, 0.18),
            (0.55, 1.1, 3.5, 0.30),
        ] {
            let a = spin_angle + phase;
            let rad = disc_d * 0.5 * r_frac;
            let dx = cx + rad * a.cos() - dot_sz * 0.5;
            let dy = cy + rad * a.sin() - dot_sz * 0.5;
            v = v.child(
                div()
                    .absolute(Some(dy), None, None, Some(dx))
                    .size(dot_sz, dot_sz)
                    .radius(dot_sz * 0.5)
                    .bg(Color::WHITE.with_alpha(alpha)),
            );
        }
        let hole_d = (disc_d * 0.085).max(5.0);
        // orbiting strobe pip on label rim so continuous spin reads clearly
        let pip_r = label_d * 0.42;
        let pip_sz = 3.0f32;
        let pip_x = label_d * 0.5 + pip_r * spin_angle.cos() - pip_sz * 0.5;
        let pip_y = label_d * 0.5 + pip_r * spin_angle.sin() - pip_sz * 0.5;
        let short_label = title.split('(').next().unwrap_or(title).trim();
        let label_text = if short_label.is_empty() { title } else { short_label };
        v.child(
            div()
                .absolute(Some((disc_d - label_d) * 0.5), None, None, Some((disc_d - label_d) * 0.5))
                .size(label_d, label_d)
                .radius(label_d * 0.5)
                .clip()
                .stroke(1.0, Color::WHITE.with_alpha(0.20))
                .child(vinyl_label)
                .child(
                    div()
                        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .bg(Color::BLACK.with_alpha(0.50)),
                )
                .child(
                    div()
                        .absolute(Some(pip_y), None, None, Some(pip_x))
                        .size(pip_sz, pip_sz)
                        .radius(pip_sz * 0.5)
                        .bg(ACCENT.with_alpha(if sounding_here { 0.95 } else { 0.55 })),
                )
                // printed album name on the lower half of the vinyl label
                .child(
                    col()
                        .absolute(Some(label_d * 0.58), Some(5.0), Some(4.0), Some(5.0))
                        .align_center()
                        .child(text_raw(label_text, bold(6.5, Color::WHITE).lines(2)).align_center()),
                )
                .child(
                    div()
                        .absolute(Some((label_d - hole_d) * 0.5), None, None, Some((label_d - hole_d) * 0.5))
                        .size(hole_d, hole_d)
                        .radius(hole_d * 0.5)
                        .bg(Color::hex(0x0c0c10))
                        .stroke(1.0, Color::WHITE.with_alpha(0.28)),
                ),
        )
    };
    let art_stage = div()
        .size(sleeve_sz + cd_peek, sleeve_sz)
        .no_shrink()
        .scale(motion.artwork_scale)
        .opacity(motion.artwork_progress.max(0.01))
        .child(
            div()
                .absolute(Some((sleeve_sz - disc_d) * 0.5), Some(0.0), None, None)
                .size(disc_d, disc_d)
                .offset(vinyl_slide_x, 0.0)
                .child(vinyl_disc),
        )
        .child(div().absolute(Some(0.0), None, None, Some(0.0)).size(sleeve_sz, sleeve_sz).radius(12.0).clip().shadow(8.0, 22.0, Color::BLACK.with_alpha(0.45)).child(sleeve_art));

    let type_lbl = if is_local { "Offline" } else { album_type_badge(title, all_songs.len()) };
    let runtime_str = fmt_runtime(summary.total_runtime_secs);
    let subtitle_str = collection.map(|c| c.subtitle.as_str()).unwrap_or("");
    let year_str = subtitle_str
        .split('·')
        .map(str::trim)
        .find(|part| part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit()));
    let base_count = match (summary.total_tracks, runtime_str.is_empty()) {
        (0, _) => "No tracks".to_string(),
        (1, true) => "1 track".to_string(),
        (1, false) => format!("1 track · {runtime_str}"),
        (n, true) => format!("{n} tracks"),
        (n, false) => format!("{n} tracks · {runtime_str}"),
    };
    let count_line = match year_str {
        Some(y) if summary.total_tracks > 0 => format!("{y} · {base_count}"),
        _ => base_count,
    };

    let back_lit = hover(ui, back_id);
    let back_btn = row()
        .id(back_id)
        .h(28.0)
        .px(10.0)
        .gap(5.0)
        .radius(14.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.05 + 0.06 * back_lit))
        .stroke(1.0, *BORDER_SUBTLE)
        .child(icon("arrowLeft", 11.5, *TEXT))
        .child(text("Back", bold(11.5, *TEXT)));

    let mut artist_chips = row().wrap().gap(6.0).align_center();
    for (i, (_, name)) in album_artists.iter().enumerate() {
        let cid = id_at("alb-hero-artist", i);
        let lit = hover(ui, cid);
        let is_primary = primary_artist_key.as_deref() == Some(name.to_lowercase().as_str())
            && (is_album_artist(name) || artist_counts.get(&name.to_lowercase()).copied().unwrap_or(0) > 1);
        artist_chips = artist_chips.child(
            row()
                .id(cid)
                .h(24.0)
                .px(9.0)
                .gap(4.0)
                .radius(12.0)
                .align_center()
                .bg(if is_primary {
                    ACCENT.with_alpha(0.14 + 0.08 * lit)
                } else {
                    Color::WHITE.with_alpha(0.06 + 0.07 * lit)
                })
                .stroke(1.0, if is_primary { ACCENT.with_alpha(0.38) } else { *BORDER_SUBTLE })
                .child_if(is_primary, || div().size(5.0, 5.0).radius(2.5).bg(*ACCENT))
                .child(text(name.clone(), bold(11.5, if is_primary { *ACCENT } else { TEXT.lerp(*ACCENT, lit) }).lines(1))),
        );
    }
    if extra_artists > 0 {
        let mid = id("alb-hero-artist-more");
        let ml = hover(ui, mid);
        artist_chips = artist_chips.child(
            row()
                .id(mid)
                .h(24.0)
                .px(8.0)
                .radius(12.0)
                .align_center()
                .bg(ACCENT.with_alpha(0.08 + 0.08 * ml))
                .stroke(1.0, ACCENT.with_alpha(0.24 + 0.16 * ml))
                .child(text(format!("+{extra_artists} more"), bold(10.5, *ACCENT))),
        );
    }

    // Extra album details for hero card
    let hero_liked_count = all_songs.iter().filter(|s| liked_ids.contains(&s.id)).count();
    let has_explicit = all_songs.iter().any(|s| s.explicit);
    let hero_avg_secs = if summary.total_tracks > 0 { summary.total_runtime_secs / summary.total_tracks as i64 } else { 0 };
    let hero_now = mochy_core::stats::now_epoch_ms();
    let hero_quality = is_local.then(|| {
        let needle = title.trim().to_lowercase();
        local_tracks.iter().find(|t| t.album.trim().to_lowercase() == needle).and_then(|t| {
            let f = t.format.to_uppercase();
            if f.is_empty() { None } else {
                let b = t.bit_depth.map(|x| format!(" · {x}-bit")).unwrap_or_default();
                let r = t.sample_rate.map(|x| format!(" {:.1} kHz", x as f32 / 1000.0)).unwrap_or_default();
                Some(format!("{f}{b}{r}"))
            }
        })
    }).flatten();
    let hero_activity = snap.and_then(|s| s.playlist_activity.get(&format!("album:{aid_str}")));
    let mut detail_pills = row().wrap().gap(5.0).justify_center().align_center();
    let has_detail_pills = summary.total_tracks > 0 || has_explicit || hero_quality.is_some();
    if has_explicit {
        detail_pills = detail_pills.child(
            row()
                .h(20.0)
                .px(6.0)
                .radius(6.0)
                .center()
                .bg(Color::WHITE.with_alpha(0.08))
                .stroke(1.0, *BORDER_SUBTLE)
                .child(text("E", bold(9.5, *TEXT_SECONDARY))),
        );
    }
    if let Some(ref q) = hero_quality {
        detail_pills = detail_pills.child(
            row()
                .h(20.0)
                .px(7.0)
                .radius(10.0)
                .align_center()
                .bg(ACCENT.with_alpha(0.11))
                .stroke(1.0, ACCENT.with_alpha(0.28))
                .child(text(q.clone(), bold(9.5, *ACCENT))),
        );
    }
    if hero_avg_secs > 0 {
        detail_pills = detail_pills.child(
            row()
                .h(20.0)
                .px(7.0)
                .radius(10.0)
                .align_center()
                .bg(Color::WHITE.with_alpha(0.045))
                .stroke(1.0, *BORDER_SUBTLE)
                .child(text(format!("Avg {}", fmt_dur(hero_avg_secs)), font(9.5, *TEXT_SECONDARY))),
        );
    }
    if hero_liked_count > 0 {
        detail_pills = detail_pills.child(
            row()
                .h(20.0)
                .px(7.0)
                .gap(4.0)
                .radius(10.0)
                .align_center()
                .bg(Color::WHITE.with_alpha(0.045))
                .stroke(1.0, *BORDER_SUBTLE)
                .child(icon("heartFilled", 9.0, *ACCENT))
                .child(text(format!("{hero_liked_count}"), bold(9.5, *TEXT_SECONDARY))),
        );
    }
    if summary.total_tracks > 0 {
        let heard_lbl = if summary.heard_tracks >= summary.total_tracks {
            "100% heard".to_string()
        } else {
            format!("{}/{} heard", summary.heard_tracks, summary.total_tracks)
        };
        detail_pills = detail_pills.child(
            row()
                .h(20.0)
                .px(7.0)
                .radius(10.0)
                .align_center()
                .bg(Color::WHITE.with_alpha(0.045))
                .stroke(1.0, *BORDER_SUBTLE)
                .child(text(heard_lbl, font(9.5, *TEXT_SECONDARY))),
        );
    }
    let hero_timeline_line = {
        let mut parts: Vec<String> = Vec::new();
        if let Some(fp) = summary.first_played_at {
            parts.push(format!("First {}", fmt_date_short(fp)));
        }
        if let Some(lp) = summary.last_played_at {
            parts.push(format!("Last {}", mochy_core::stats::format_relative_time(lp, hero_now)));
        }
        if let Some(a) = hero_activity.filter(|a| a.visits > 0) {
            parts.push(if a.visits == 1 { "1 open".into() } else { format!("{} opens", a.visits) });
        }
        if parts.is_empty() { None } else { Some(parts.join(" · ")) }
    };

    let cbtn = |ui: &mut Ui, bid: Id, ico: &'static str, tint: Color| -> El<'a> {
        let l = hover(ui, bid);
        row()
            .id(bid)
            .size(36.0, 36.0)
            .no_shrink()
            .radius(18.0)
            .center()
            .bg(SURFACE_HOVER.with_alpha(0.75 + 0.25 * l))
            .stroke(1.0, *BORDER_SUBTLE)
            .scale(bounce(ui, bid, 1.0, 0.93))
            .child(icon(ico, 14.0, tint))
    };

    let play_lit = hover(ui, play_id);
    let mut hero_actions = row()
        .wrap()
        .gap(8.0)
        .align_center()
        .child(
            row()
                .id(play_id)
                .h(36.0)
                .px(16.0)
                .gap(7.0)
                .radius(18.0)
                .no_shrink()
                .align_center()
                .bg(ACCENT.with_alpha(0.92 + 0.08 * play_lit))
                .scale(bounce(ui, play_id, 1.0, 0.95))
                .child(icon(if sounding_here { "pause" } else { "play" }, 13.0, *ACCENT_INK))
                .child(text(if sounding_here { "Pause" } else { "Play" }, bold(12.5, *ACCENT_INK))),
        )
        .child(cbtn(ui, shuffle_id, "shuffle", *TEXT));
    if can_dl {
        let dl_lit = hover(ui, dl_id);
        let pct_i = (dl_pct * 100.0).round() as usize;
        hero_actions = hero_actions.child(
            row()
                .id(dl_id)
                .size(36.0, 36.0)
                .no_shrink()
                .radius(18.0)
                .center()
                .bg(if dl_active || dl_all { ACCENT.with_alpha(0.14 + 0.08 * dl_lit) } else { SURFACE_HOVER.with_alpha(0.75 + 0.25 * dl_lit) })
                .stroke(1.0, if dl_active || dl_all { ACCENT.with_alpha(0.35) } else { *BORDER_SUBTLE })
                .scale(bounce(ui, dl_id, 1.0, 0.93))
                .child(if dl_active {
                    text(format!("{pct_i}%"), bold(9.5, *ACCENT))
                } else if dl_all {
                    icon("check", 14.0, *ACCENT)
                } else {
                    icon("download", 14.0, *TEXT)
                }),
        );
    }
    hero_actions = hero_actions.child(cbtn(ui, more_id, "more", *TEXT));

    let hero_tile = bento_tile()
        .pad(14.0, 16.0, 14.0, 16.0)
        .gap(10.0)
        .justify_between()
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
                        .child_opt(album_stat.filter(|r| r.rank > 0).map(|rs| {
                            row().h(24.0).px(9.0).radius(12.0).align_center().bg(ACCENT.with_alpha(0.16)).stroke(1.0, ACCENT.with_alpha(0.35)).child(text(format!("#{} · {}", rs.rank, rs.tier), bold(10.5, *ACCENT)))
                        }))
                        .child(row().h(24.0).px(9.0).radius(12.0).align_center().bg(*PILL_ACTIVE).child(text(type_lbl, bold(10.5, *TEXT)))),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(7.0)
                .align_center()
                .child(art_stage)
                .child(text_raw(title, bold(19.0, *TEXT).line_height(1.12).lines(2)).align_center().margin(2.0, 0.0, 0.0, 0.0))
                .child_if(!album_artists.is_empty(), || artist_chips.justify_center())
                .child_if(album_artists.is_empty() && !subtitle_str.is_empty(), || text_raw(subtitle_str, font(11.5, *TEXT_SECONDARY).lines(1)).align_center())
                .child(text(count_line, font(11.0, *TEXT_TERTIARY)))
                .child_if(has_detail_pills, || detail_pills)
                .child_opt(hero_timeline_line.map(|tl| text(tl, font(10.0, *TEXT_TERTIARY).lines(1)).align_center()))
                .child_if(is_local, || {
                    let ol = hover(ui, online_id);
                    row()
                        .id(online_id)
                        .h(26.0)
                        .px(11.0)
                        .gap(5.0)
                        .radius(13.0)
                        .align_center()
                        .bg(SURFACE_HOVER.with_alpha(0.75 + 0.25 * ol))
                        .stroke(1.0, *BORDER_SUBTLE)
                        .child(icon("album", 11.5, *TEXT))
                        .child(text("Open online", bold(11.0, *TEXT)))
                }),
        )
        .child(hero_actions.justify_center().w_full());

    // ── TILE 2: ALBUM PULSE + INTEGRATED SPOTLIGHT (click opens Full Album Stats) ──
    let p_lit = hover(ui, pulse_id);
    let now = mochy_core::stats::now_epoch_ms();
    let last_str = summary.last_played_at.map(|t| mochy_core::stats::format_relative_time(t, now)).unwrap_or_else(|| "—".into());
    let quality = is_local.then(|| {
        let needle = title.trim().to_lowercase();
        local_tracks.iter().find(|t| t.album.trim().to_lowercase() == needle).and_then(|t| {
            let f = t.format.to_uppercase();
            if f.is_empty() { None } else {
                let b = t.bit_depth.map(|x| format!(" · {x}-bit")).unwrap_or_default();
                let r = t.sample_rate.map(|x| format!(" {:.1} kHz", x as f32 / 1000.0)).unwrap_or_default();
                Some(format!("{f}{b}{r}"))
            }
        })
    }).flatten();

    let spot_strip = summary.top_track_idx.map(|i| {
        let s = &all_songs[i];
        let st = snap.and_then(|sn| sn.song_stats.get(&s.id));
        let plays = st.map_or(0, |x| x.plays);
        let lms = st.map_or(0, |x| x.play_time_ms);
        let play_spot = id("alb-spot-play");
        if ui.clicked(play_spot) {
            action = Action::Play(all_songs.to_vec(), i);
        }
        let art = match covers.get(&s.thumbnail, 38.0, 38.0) {
            Some(img) => image(img).size(38.0, 38.0).radius(8.0).no_shrink(),
            None => row().size(38.0, 38.0).radius(8.0).no_shrink().center().bg(Color::WHITE.with_alpha(0.06)).child(icon("music", 14.0, *TEXT_TERTIARY)),
        };
        row()
            .id(play_spot)
            .w_full()
            .radius(12.0)
            .bg(Color::WHITE.with_alpha(0.04))
            .stroke(1.0, *BORDER_SUBTLE)
            .pad(7.0, 10.0, 7.0, 8.0)
            .gap(9.0)
            .align_center()
            .child(art)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text("MOST PLAYED", bold(9.0, *ACCENT)))
                    .child(text(s.title.clone(), bold(12.0, *TEXT).lines(1)))
                    .child(text(format!("{plays} plays · {}", mochy_core::stats::format_short_duration(lms)), font(10.0, *TEXT_SECONDARY).lines(1))),
            )
            .child(
                row()
                    .size(28.0, 28.0)
                    .no_shrink()
                    .radius(14.0)
                    .center()
                    .bg(*ACCENT)
                    .child(icon("play", 11.0, *ACCENT_INK)),
            )
    });

    let kpi_cell = |ico: &'static str, lbl: &'static str, val: String, hi: bool| -> El<'a> {
        row()
            .grow(1.0)
            .min_w(0.0)
            .h(46.0)
            .radius(11.0)
            .bg(Color::WHITE.with_alpha(0.035))
            .stroke(1.0, *BORDER_SUBTLE)
            .pad(5.0, 9.0, 5.0, 9.0)
            .gap(7.0)
            .align_center()
            .child(
                row()
                    .size(24.0, 24.0)
                    .no_shrink()
                    .radius(8.0)
                    .center()
                    .bg(if hi { ACCENT.with_alpha(0.14) } else { Color::WHITE.with_alpha(0.05) })
                    .child(icon(ico, 11.5, if hi { *ACCENT } else { *TEXT_SECONDARY })),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(lbl, font(9.0, *TEXT_TERTIARY).lines(1)))
                    .child(text(val, bold(13.5, if hi { *ACCENT } else { *TEXT }).lines(1))),
            )
    };
    let pulse_tile = bento_tile()
        .id(pulse_id)
        .pad(13.0, 14.0, 13.0, 14.0)
        .gap(8.0)
        .justify_between()
        .bg(SURFACE.lerp(*SURFACE_HOVER, p_lit * 0.45).with_alpha(0.86))
        .stroke(1.0, if p_lit > 0.05 { ACCENT.with_alpha(0.32 * p_lit + 0.14) } else { *BORDER_SUBTLE })
        .scale(bounce(ui, pulse_id, 1.0, 0.99))
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(text("Album pulse", bold(13.0, *TEXT)))
                .child(
                    row()
                        .gap(4.0)
                        .align_center()
                        .child(text("Full stats", font(10.5, TEXT_SECONDARY.lerp(*ACCENT, p_lit))))
                        .child(icon("chevron", 10.0, TEXT_SECONDARY.lerp(*ACCENT, p_lit))),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(7.0)
                .child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .child(kpi_cell("chart", "RANK", album_stat.filter(|r| r.rank > 0).map_or("—".into(), |r| format!("#{} · {}", r.rank, r.tier)), album_stat.is_some_and(|r| r.rank > 0)))
                        .child(kpi_cell("play", "PLAYS", fmt_num(summary.total_plays), false)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .child(kpi_cell("clock", "TIME", mochy_core::stats::format_short_duration(summary.total_listen_ms), false))
                        .child(kpi_cell("music", "HEARD", format!("{} / {}", summary.heard_tracks, summary.total_tracks), false)),
                ),
        )
        .child_opt(spot_strip)
        .child(
            row()
                .w_full()
                .justify_between()
                .pad(1.0, 2.0, 0.0, 2.0)
                .child(text(format!("Last played {last_str}"), font(10.0, *TEXT_TERTIARY)))
                .child(text(quality.unwrap_or_else(|| if summary.total_tracks > 0 { format!("{}% covered", (summary.heard_tracks * 100) / summary.total_tracks) } else { "—".into() }), font(10.0, *TEXT_TERTIARY))),
        );

    // ── TILE 3: TRACKLIST (Tracks | Artists, Search, Sort, heat bars) ──
    let tab_seg = |ui: &mut Ui, bid: Id, lbl: &'static str, tab: AlbumTab| -> El<'a> {
        let active = state.content_tab == tab;
        let l = hover(ui, bid);
        row()
            .id(bid)
            .h(24.0)
            .px(11.0)
            .no_shrink()
            .radius(12.0)
            .center()
            .bg(if active { *ACCENT } else { SURFACE_HOVER.with_alpha(0.45 * l) })
            .child(text(lbl, if active { bold(11.0, *ACCENT_INK) } else { font(11.0, TEXT_SECONDARY.lerp(*TEXT, l)) }))
    };
    let show_search = state.search_open || !state.search.is_empty();
    let search_el = if show_search {
        let (field, _, _) = text_field(ui, id("alb-search"), &mut state.search, TextFieldOpts { placeholder: "Search tracks", max_len: 64, height: 28.0, radius: 14.0, ..TextFieldOpts::default() });
        row()
            .gap(5.0)
            .align_center()
            .child(div().w(if medium { 150.0 } else { 112.0 }).no_shrink().child(field))
            .child(row().id(search_clear_id).size(24.0, 24.0).radius(12.0).center().bg(SURFACE_HOVER.with_alpha(0.8)).child(icon("close", 10.5, *TEXT_SECONDARY)))
    } else {
        let sl = hover(ui, search_open_id);
        row().id(search_open_id).size(28.0, 28.0).radius(14.0).center().bg(SURFACE_HOVER.with_alpha(0.55 + 0.45 * sl)).stroke(1.0, *BORDER_SUBTLE).child(icon("search", 12.0, TEXT_SECONDARY.lerp(*TEXT, sl)))
    };

    let mut sort_row = row().w_full().gap(6.0).scroll_x(id("alb-sort-scroll")).align_center();
    for (i, lbl) in SORTS.iter().enumerate() {
        let sid = id_at("alb-sort", i);
        let active = state.sort == i;
        let l = hover(ui, sid);
        let display = if active && i != 0 {
            if state.sort_desc { format!("{lbl} ↓") } else { format!("{lbl} ↑") }
        } else {
            (*lbl).to_string()
        };
        sort_row = sort_row.child(
            row()
                .id(sid)
                .h(24.0)
                .px(10.0)
                .no_shrink()
                .radius(12.0)
                .center()
                .bg(if active { *ACCENT } else { Color::WHITE.with_alpha(0.05 + 0.06 * l) })
                .stroke(1.0, if active { *ACCENT } else { *BORDER_SUBTLE })
                .child(text(display, if active { bold(10.5, *ACCENT_INK).lines(1) } else { font(10.5, TEXT_SECONDARY.lerp(*TEXT, l)).lines(1) })),
        );
    }

    let est_right_w = if wide {
        let lw = (usable * 0.32).clamp(296.0, 358.0);
        (usable - lw - GAP - 28.0).max(200.0)
    } else {
        (usable - 28.0).max(200.0)
    };
    let tracks_scroll_id = id("alb-tracks-scroll");
    let right_inner_w = ui.rect(tracks_scroll_id).map(|r| (r.w - 16.0).max(160.0)).filter(|&w| (w - est_right_w).abs() < 260.0).unwrap_or(est_right_w);
    let right_inner_h = ui.rect(tracks_scroll_id).map(|r| r.h).filter(|&h| h > 80.0).unwrap_or(320.0);

    let view_seg = |ui: &mut Ui, bid: Id, ico: &'static str, mode: AlbumViewMode| -> El<'a> {
        let active = state.view_mode == mode;
        let l = hover(ui, bid);
        row()
            .id(bid)
            .size(24.0, 22.0)
            .no_shrink()
            .radius(11.0)
            .center()
            .bg(if active { *ACCENT } else { SURFACE_HOVER.with_alpha(0.55 * l) })
            .child(icon(ico, 11.0, if active { *ACCENT_INK } else { TEXT_SECONDARY.lerp(*TEXT, l) }))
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
        .child(view_seg(ui, view_comfort_id, "list", AlbumViewMode::Comfort))
        .child(view_seg(ui, view_compact_id, "swap", AlbumViewMode::Compact))
        .child(view_seg(ui, view_masonry_id, "grid", AlbumViewMode::Masonry))
        .child(view_seg(ui, view_pin_id, "sparkles", AlbumViewMode::Pinterest));
    let dl_lit = hover(ui, dir_toggle_id);
    let right_controls = row()
        .gap(6.0)
        .no_shrink()
        .align_center()
        .child_if(state.view_mode.is_grid(), || {
            row()
                .id(dir_toggle_id)
                .h(28.0)
                .px(8.0)
                .gap(4.0)
                .no_shrink()
                .radius(14.0)
                .align_center()
                .bg(if state.horizontal_grid { *PILL_ACTIVE } else { Color::WHITE.with_alpha(0.05 + 0.06 * dl_lit) })
                .stroke(1.0, if state.horizontal_grid { ACCENT.with_alpha(0.45) } else { *BORDER_SUBTLE })
                .child(icon(if state.horizontal_grid { "arrowRight" } else { "chevron" }, 10.5, if state.horizontal_grid { *ACCENT } else { *TEXT_SECONDARY }))
                .child(text(if state.horizontal_grid { "Horiz" } else { "Vert" }, bold(10.0, if state.horizontal_grid { *ACCENT } else { *TEXT_SECONDARY })))
        })
        .child(view_switcher);

    let tracks_body = if state.content_tab == AlbumTab::Artists {
        build_artists_view(ui, covers, all_songs, &visible, snap, &state.artist_avatars, &mut state.avatars_requested, state.view_mode, state.horizontal_grid, right_inner_w, right_inner_h, &mut action)
    } else if state.view_mode.is_grid() {
        build_tracks_grid(ui, covers, loaded, all_songs, &visible, snap, state.view_mode == AlbumViewMode::Pinterest, state.horizontal_grid, playing, right_inner_w, right_inner_h, &mut action)
    } else {
        build_tracks_list(ui, covers, loaded, all_songs, &visible, snap, summary.max_track_plays, playing, sounding, liked_ids, state.view_mode == AlbumViewMode::Compact, &mut action)
    };
    let tracks_scroll = if state.view_mode.is_grid() && state.horizontal_grid {
        col().id(tracks_scroll_id).scroll_x(id("alb-tracks-hscroll")).w_full().grow(1.0).min_h(0.0).child(tracks_body)
    } else if wide {
        col().id(tracks_scroll_id).scroll_y(id("alb-tracks-scroll-y")).w_full().grow(1.0).min_h(0.0).child(tracks_body)
    } else {
        tracks_body
    };

    let tracklist_tile = bento_tile()
        .pad(12.0, 14.0, 12.0, 14.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .no_shrink()
                .align_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .h(30.0)
                        .pad(3.0, 3.0, 3.0, 3.0)
                        .gap(2.0)
                        .radius(15.0)
                        .bg(Color::WHITE.with_alpha(0.05))
                        .stroke(1.0, *BORDER_SUBTLE)
                        .child(tab_seg(ui, tab_tracks_id, "Tracks", AlbumTab::Tracks))
                        .child(tab_seg(ui, tab_artists_id, "Artists", AlbumTab::Artists)),
                )
                .child(row().gap(8.0).align_center().child(search_el).child(right_controls)),
        )
        .child_if(state.content_tab == AlbumTab::Tracks, || sort_row.no_shrink())
        .child(div().w_full().h(1.0).no_shrink().bg(*BORDER_SUBTLE))
        .child(tracks_scroll);

    // ── TILE 3: MORE LIKE THIS (Always-visible CD shelf under tracklist) ──
    let more_tile = build_more_like_this_tile(ui, covers, title, &album_artists, local_tracks, snap, is_local, &mut action);

    // Wide mode: Left vertical column (Album Hero + Pulse/Spotlight, NO scroll)
    //            Right column (Tracklist + More like this CD shelf pinned flush) — 100% viewport fit!
    let left_w = (usable * 0.32).clamp(296.0, 358.0);
    if wide {
        let left_col = col()
            .w(left_w)
            .no_shrink()
            .h_full()
            .gap(GAP)
            .child(hero_tile.grow(1.0).min_h(0.0))
            .child(pulse_tile.no_shrink());
        let right_col = col()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .gap(GAP)
            .child(more_tile.no_shrink())
            .child(tracklist_tile.grow(1.0).min_h(0.0));
        let page = row()
            .w_full()
            .h_full()
            .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
            .gap(GAP)
            .child(left_col)
            .child(right_col);
        return (page, action);
    }

    let mut page = col()
        .scroll_y(id("alb-bento-scroll"))
        .w_full()
        .h_full()
        .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
        .gap(GAP);

    if medium {
        page = page
            .child(
                row()
                    .w_full()
                    .no_shrink()
                    .gap(GAP)
                    .child(hero_tile.grow(1.1).h_full())
                    .child(pulse_tile.grow(1.0).h_full()),
            )
            .child(more_tile.no_shrink())
            .child(tracklist_tile.w_full().no_shrink());
    } else {
        page = page
            .child(hero_tile.w_full().no_shrink())
            .child(pulse_tile.w_full().no_shrink())
            .child(more_tile.no_shrink())
            .child(tracklist_tile.w_full().no_shrink());
    }

    (page, action)
}

fn build_tracks_list<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    loaded: Option<&'a Result<Collection, String>>,
    all_songs: &'a [SongItem],
    visible: &[usize],
    snap: Option<&LibrarySnapshot>,
    max_plays: usize,
    playing: Option<&str>,
    sounding: bool,
    liked_ids: &HashSet<String>,
    compact: bool,
    action: &mut Action,
) -> El<'a> {
    if loaded.is_none() {
        return row().w_full().h(120.0).center().child(text("Loading album…", font(13.0, *TEXT_SECONDARY)));
    }
    if let Some(Err(msg)) = loaded {
        return col()
            .w_full()
            .pad(32.0, 16.0, 32.0, 16.0)
            .align_center()
            .gap(12.0)
            .child(text_raw(crate::i18n::tr(msg.as_str().into()), font(13.5, *TEXT_SECONDARY)))
            .child(row().id(id("alb-retry")).h(34.0).px(16.0).radius(17.0).center().bg(*ACCENT).child(text("Try again", bold(12.5, *ACCENT_INK))));
    }
    if visible.is_empty() {
        return col().w_full().pad(40.0, 16.0, 40.0, 16.0).align_center().gap(6.0).child(icon("music", 26.0, *TEXT_TERTIARY)).child(text("No matching tracks", bold(14.0, *TEXT)));
    }

    let ordered: Vec<SongItem> = visible.iter().map(|&i| all_songs[i].clone()).collect();
    let mut list = col().w_full().gap(3.0);
    for (vis_i, &src_i) in visible.iter().enumerate() {
        let s = &all_songs[src_i];
        let rid = id_at("alb-row", vis_i);
        let hid = id_at("alb-heart", vis_i);
        let mid = id_at("alb-rmore", vis_i);
        let lit = hover(ui, rid);
        let is_playing = playing == Some(s.id.as_str());
        let is_liked = liked_ids.contains(&s.id);
        let plays = snap.and_then(|sn| sn.song_stats.get(&s.id)).map_or(0, |st| st.plays);
        let heat = if max_plays > 0 { (plays as f32 / max_plays as f32).clamp(0.0, 1.0) } else { 0.0 };

        if ui.context_clicked(rid) {
            *action = Action::RowMenu(s.clone(), rid, true);
        } else if ui.clicked(mid) {
            *action = Action::RowMenu(s.clone(), mid, false);
        } else if ui.clicked(hid) {
            *action = Action::ToggleLike(s.clone());
        } else if ui.clicked(rid) {
            *action = Action::Play(ordered.clone(), vis_i);
        }

        let art_sz = if compact { 30.0 } else { 38.0 };
        let row_h = if compact { 40.0 } else { 52.0 };
        let art = match covers.get(&s.thumbnail, art_sz, art_sz) {
            Some(img) => image(img).size(art_sz, art_sz).radius(6.0).no_shrink(),
            None => row().size(art_sz, art_sz).radius(6.0).no_shrink().center().bg(Color::WHITE.with_alpha(0.06)).child(icon("music", 13.0, *TEXT_TERTIARY)),
        };

        list = list.child(
            col()
                .w_full()
                .child(
                    row()
                        .id(rid)
                        .w_full()
                        .h(row_h)
                        .px(8.0)
                        .gap(10.0)
                        .radius(10.0)
                        .align_center()
                        .bg(if is_playing { ACCENT.with_alpha(0.11) } else { Color::WHITE.with_alpha(0.055 * lit) })
                        .child(
                            row().w(22.0).no_shrink().center().child(if is_playing {
                                icon(if sounding { "graphicEq" } else { "pause" }, 13.0, *ACCENT)
                            } else {
                                text(format!("{:02}", src_i + 1), font(11.5, *TEXT_TERTIARY))
                            }),
                        )
                        .child(art)
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(text(s.title.clone(), bold(13.0, if is_playing { *ACCENT } else { *TEXT }).lines(1)))
                                .child(text(clean_artist_names(s), font(11.0, *TEXT_SECONDARY).lines(1))),
                        )
                        .child_if(plays > 0, || text(format!("{plays}"), font(11.0, *TEXT_TERTIARY)).no_shrink())
                        .child(row().id(hid).size(26.0, 26.0).no_shrink().radius(13.0).center().child(icon(if is_liked { "heartFilled" } else { "heart" }, 12.5, if is_liked { *ACCENT } else { TEXT_TERTIARY.with_alpha(0.35 + 0.65 * lit) })))
                        .child(text(s.duration.filter(|&d| d > 0).map(fmt_dur).unwrap_or_default(), font(11.0, *TEXT_TERTIARY)).w(34.0).no_shrink())
                        .child(row().id(mid).size(24.0, 24.0).no_shrink().radius(12.0).center().child(icon("more", 12.5, TEXT_TERTIARY.lerp(*TEXT, lit)))),
                )
                .child_if(heat > 0.02, || {
                    row()
                        .w_full()
                        .h(2.0)
                        .pad(0.0, 10.0, 0.0, 42.0)
                        .child(div().grow(heat).h(2.0).radius(1.0).bg(ACCENT.with_alpha(0.28 + 0.35 * heat)))
                        .child(div().grow((1.0 - heat).max(0.001)).h(2.0))
                }),
        );
    }
    list
}

#[allow(clippy::too_many_arguments)]
fn build_tracks_grid<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    loaded: Option<&'a Result<Collection, String>>,
    all_songs: &'a [SongItem],
    visible: &[usize],
    snap: Option<&LibrarySnapshot>,
    pinterest: bool,
    horizontal: bool,
    playing: Option<&str>,
    inner_w: f32,
    viewport_h: f32,
    action: &mut Action,
) -> El<'a> {
    if loaded.is_none() || visible.is_empty() {
        return row().w_full().h(120.0).center().child(text(if loaded.is_none() { "Loading album…" } else { "No matching tracks" }, font(13.0, *TEXT_SECONDARY)));
    }
    let ordered: Vec<SongItem> = visible.iter().map(|&i| all_songs[i].clone()).collect();
    let max_listen = visible.iter().filter_map(|&i| snap.and_then(|s| s.song_stats.get(&all_songs[i].id)).map(|st| st.play_time_ms)).max().unwrap_or(0);
    let gap = 12.0;
    let cols = if inner_w >= 960.0 { 5 } else if inner_w >= 720.0 { 4 } else if inner_w >= 480.0 { 3 } else { 2 };
    let col_w = ((inner_w - gap * (cols - 1) as f32) / cols as f32).floor().max(72.0);
    let rows_count = 3;
    let row_h = ((viewport_h - gap * (rows_count - 1) as f32) / rows_count as f32).floor().max(72.0);
    let n_tracks = if horizontal { rows_count } else { cols };
    let mut lens = vec![0.0f32; n_tracks];
    let mut buckets: Vec<Vec<(usize, usize, f32, f32)>> = vec![Vec::new(); n_tracks];
    for (vis_i, &src_i) in visible.iter().enumerate() {
        let lms = snap.and_then(|s| s.song_stats.get(&all_songs[src_i].id)).map_or(0, |st| st.play_time_ms);
        let norm = if max_listen > 0 { (lms as f32 / max_listen as f32).sqrt().clamp(0.0, 1.0) } else { 0.0 };
        let (w, h, metric) = if horizontal {
            let max_d = if pinterest { row_h } else { (row_h - 34.0).max(58.0) };
            let d = (max_d * (0.72 + 0.28 * norm)).round().max(56.0);
            (d, d, d + gap)
        } else {
            let h = (col_w * (0.78 + 0.26 * norm)).round().max(72.0);
            (col_w, h, h + if pinterest { 0.0 } else { 36.0 } + gap)
        };
        let best = lens.iter().enumerate().min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)).map(|(i, _)| i).unwrap_or(0);
        buckets[best].push((vis_i, src_i, w, h));
        lens[best] += metric;
    }
    let mut tr_els = Vec::with_capacity(n_tracks);
    for items in buckets {
        let mut tr = if horizontal { row().h(row_h).no_shrink().gap(gap).align_start() } else { col().w(col_w).no_shrink().gap(gap) };
        for (vis_i, src_i, w, h) in items {
            let s = &all_songs[src_i];
            let cid = id_at("alb-tgrid", vis_i);
            let lit = hover(ui, cid);
            let is_playing = playing == Some(s.id.as_str());
            if ui.context_clicked(cid) {
                *action = Action::RowMenu(s.clone(), cid, true);
            } else if ui.clicked(cid) {
                *action = Action::Play(ordered.clone(), vis_i);
            }
            let art = match covers.get(&s.thumbnail, w, h) {
                Some(img) => image(img).size(w, h).radius(11.0).no_shrink(),
                None => row().size(w, h).radius(11.0).no_shrink().center().bg(Color::WHITE.with_alpha(0.06)).child(icon("music", 20.0, *TEXT_TERTIARY)),
            };
            let box_el = div()
                .size(w, h)
                .no_shrink()
                .radius(11.0)
                .clip()
                .child(art)
                .child_if(pinterest && lit > 0.05, || {
                    col()
                        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .gap(4.0)
                        .pad(8.0, 10.0, 8.0, 10.0)
                        .bg(Color::BLACK.with_alpha(0.68 * lit))
                        .child(row().size(32.0, 32.0).radius(16.0).center().bg(*ACCENT).child(icon("play", 11.0, *ACCENT_INK)))
                        .child(text(s.title.clone(), bold(11.5, Color::WHITE).lines(2)).align_center())
                });
            let card = if pinterest {
                box_el.id(cid).scale(bounce(ui, cid, 1.0, 0.97))
            } else {
                col().id(cid).w(w).no_shrink().gap(4.0).scale(bounce(ui, cid, 1.0, 0.97)).child(box_el).child(text(s.title.clone(), bold(11.5, if is_playing { *ACCENT } else { *TEXT }).lines(1))).child(text(clean_artist_names(s), font(10.0, *TEXT_SECONDARY).lines(1)))
            };
            tr = tr.child(card);
        }
        tr_els.push(tr);
    }
    if horizontal {
        let mut shelf = col().gap(gap).pad(2.0, 6.0, 2.0, 2.0);
        for tr in tr_els { shelf = shelf.child(tr); }
        shelf
    } else {
        let mut grid = row().w_full().gap(gap).align_start().pad(2.0, 6.0, 6.0, 2.0);
        for tr in tr_els { grid = grid.child(tr); }
        grid
    }
}

#[allow(clippy::too_many_arguments)]
fn build_artists_view<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    all_songs: &'a [SongItem],
    visible: &[usize],
    snap: Option<&LibrarySnapshot>,
    avatars: &HashMap<String, String>,
    avatars_requested: &mut bool,
    view_mode: AlbumViewMode,
    horizontal: bool,
    inner_w: f32,
    viewport_h: f32,
    action: &mut Action,
) -> El<'a> {
    struct AGroup {
        id: String,
        name: String,
        plays: usize,
        listen_ms: i64,
        count: usize,
        songs: Vec<SongItem>,
    }
    let mut order = Vec::new();
    let mut map: HashMap<String, AGroup> = HashMap::new();
    for &idx in visible {
        let s = &all_songs[idx];
        let (plays, lms) = snap.and_then(|sn| sn.song_stats.get(&s.id)).map_or((0, 0), |st| (st.plays, st.play_time_ms));
        let mut seen = HashSet::new();
        for a in &s.artists {
            let n = a.name.trim();
            if n.is_empty() || !seen.insert(n.to_lowercase()) {
                continue;
            }
            let k = n.to_lowercase();
            let e = map.entry(k.clone()).or_insert_with(|| {
                order.push(k);
                AGroup { id: a.id.clone().unwrap_or_default(), name: n.to_string(), plays: 0, listen_ms: 0, count: 0, songs: Vec::new() }
            });
            if e.id.trim().is_empty() {
                if let Some(aid) = a.id.as_ref().filter(|x| !x.trim().is_empty()) {
                    e.id = aid.clone();
                }
            }
            e.plays += plays;
            e.listen_ms += lms;
            e.count += 1;
            e.songs.push(s.clone());
        }
    }
    let mut groups: Vec<AGroup> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
    groups.sort_by(|a, b| b.listen_ms.cmp(&a.listen_ms).then_with(|| b.count.cmp(&a.count)).then_with(|| b.plays.cmp(&a.plays)));

    // fetch real YouTube Music artist portraits once per album when opening the Artists tab
    if !*avatars_requested && !groups.is_empty() {
        let missing: Vec<(Option<String>, String)> = groups
            .iter()
            .filter(|g| {
                let k = g.name.trim().to_lowercase();
                !avatars.contains_key(&k) && mochy_core::song_about::cached_artist_avatar((!g.id.trim().is_empty()).then_some(g.id.as_str()), &g.name).is_none()
            })
            .map(|g| ((!g.id.trim().is_empty()).then(|| g.id.clone()), g.name.clone()))
            .collect();
        *avatars_requested = true;
        if !missing.is_empty() {
            *action = Action::FetchArtistAvatars(missing);
        }
    }

    if !view_mode.is_grid() {
        let compact = view_mode == AlbumViewMode::Compact;
        let sz = if compact { 32.0 } else { 42.0 };
        let row_h = if compact { 42.0 } else { 54.0 };
        let mut out = col().w_full().min_w(0.0).gap(if compact { 3.0 } else { 6.0 }).pad(0.0, 6.0, 0.0, 0.0);
        for (i, g) in groups.iter().enumerate() {
            let cid = id_at("alb-art-row", i);
            let pid = id_at("alb-art-play", i);
            let lit = hover(ui, cid);
            if ui.clicked(pid) {
                *action = Action::Play(g.songs.clone(), 0);
            } else if ui.clicked(cid) {
                *action = Action::OpenArtist(g.id.clone(), g.name.clone());
            }
            let k = g.name.trim().to_lowercase();
            let avatar_url = avatars.get(&k).cloned().or_else(|| mochy_core::song_about::cached_artist_avatar((!g.id.trim().is_empty()).then_some(g.id.as_str()), &g.name));
            let initial = g.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
            let art = match avatar_url.as_deref().and_then(|u| covers.get(u, sz, sz)) {
                Some(img) => image(img).size(sz, sz).radius(sz * 0.5).no_shrink(),
                None => row().size(sz, sz).radius(sz * 0.5).no_shrink().center().bg(Color::WHITE.with_alpha(0.08)).stroke(1.0, *BORDER_SUBTLE).child(text(initial, bold(if compact { 12.0 } else { 15.0 }, *TEXT_SECONDARY))),
            };
            let play_sub = match g.plays { 0 => "Artist".to_string(), 1 => "1 play".to_string(), n => format!("{n} plays") };
            out = out.child(
                row()
                    .id(cid)
                    .w_full()
                    .min_w(0.0)
                    .h(row_h)
                    .px(8.0)
                    .gap(11.0)
                    .radius(11.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.025 + 0.055 * lit))
                    .child(art)
                    .child(col().grow(1.0).min_w(0.0).gap(1.0).child(text(g.name.clone(), bold(if compact { 12.0 } else { 13.0 }, *TEXT).lines(1))).child(text(play_sub, font(10.5, *TEXT_SECONDARY))))
                    .child(text(if g.count == 1 { "1 track".into() } else { format!("{} tracks", g.count) }, font(11.0, *TEXT_TERTIARY)).no_shrink())
                    .child_if(lit > 0.08, || row().id(pid).size(28.0, 28.0).no_shrink().radius(14.0).center().bg(*ACCENT).child(icon("play", 11.0, *ACCENT_INK))),
            );
        }
        return out;
    }

    // Masonry / Pinterest circular artists sized by listening time
    let pinterest = view_mode == AlbumViewMode::Pinterest;
    let gap = 12.0;
    let max_listen = groups.iter().map(|g| g.listen_ms).max().unwrap_or(0);
    let cols = if inner_w >= 960.0 { 5 } else if inner_w >= 720.0 { 4 } else if inner_w >= 480.0 { 3 } else { 2 };
    let col_w = ((inner_w - gap * (cols - 1) as f32) / cols as f32).floor().max(72.0);
    let rows_count = 3;
    let row_h = ((viewport_h - gap * (rows_count - 1) as f32) / rows_count as f32).floor().max(72.0);
    let n_tracks = if horizontal { rows_count } else { cols };
    let mut lens = vec![0.0f32; n_tracks];
    let mut buckets: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n_tracks];
    for (i, g) in groups.iter().enumerate() {
        let norm = if max_listen > 0 { (g.listen_ms as f32 / max_listen as f32).sqrt().clamp(0.0, 1.0) } else { 0.0 };
        let d = if horizontal {
            let max_d = if pinterest { row_h } else { (row_h - 36.0).max(58.0) };
            (max_d * (0.68 + 0.32 * norm)).round().max(56.0)
        } else {
            (col_w * (0.68 + 0.32 * norm)).round().max(68.0)
        };
        let best = lens.iter().enumerate().min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)).map(|(i, _)| i).unwrap_or(0);
        buckets[best].push((i, d));
        lens[best] += d + if horizontal || pinterest { 0.0 } else { 40.0 } + gap;
    }
    let mut tr_els = Vec::with_capacity(n_tracks);
    for items in buckets {
        let mut tr = if horizontal { row().h(row_h).no_shrink().gap(gap).align_start() } else { col().w(col_w).no_shrink().gap(gap) };
        for (i, d) in items {
            let g = &groups[i];
            let cid = id_at("alb-art-row", i);
            let pid = id_at("alb-art-play", i);
            let lit = hover(ui, cid);
            if ui.clicked(pid) {
                *action = Action::Play(g.songs.clone(), 0);
            } else if ui.clicked(cid) {
                *action = Action::OpenArtist(g.id.clone(), g.name.clone());
            }
            let k = g.name.trim().to_lowercase();
            let avatar_url = avatars.get(&k).cloned().or_else(|| mochy_core::song_about::cached_artist_avatar((!g.id.trim().is_empty()).then_some(g.id.as_str()), &g.name));
            let initial = g.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
            let art = match avatar_url.as_deref().and_then(|u| covers.get(u, d, d)) {
                Some(img) => image(img).size(d, d).radius(d * 0.5).no_shrink(),
                None => row().size(d, d).radius(d * 0.5).no_shrink().center().bg(Color::WHITE.with_alpha(0.08)).stroke(1.0, *BORDER_SUBTLE).child(text(initial, bold((d * 0.30).clamp(16.0, 32.0), *TEXT_SECONDARY))),
            };
            let play_sub = match g.plays { 0 => if g.count == 1 { "1 track".to_string() } else { format!("{} tracks", g.count) }, 1 => "1 play".to_string(), n => format!("{n} plays") };
            let box_el = div()
                .size(d, d)
                .no_shrink()
                .radius(d * 0.5)
                .clip()
                .child(art)
                .child_if(!pinterest && lit > 0.08, || row().id(pid).absolute(Some((d - 34.0) * 0.5), None, None, Some((d - 34.0) * 0.5)).size(34.0, 34.0).radius(17.0).center().bg(*ACCENT).child(icon("play", 13.0, *ACCENT_INK)))
                .child_if(pinterest && lit > 0.05, || {
                    let hpad = (d * 0.12).clamp(10.0, 22.0);
                    col()
                        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .gap(4.0)
                        .pad(8.0, hpad, 8.0, hpad)
                        .bg(Color::BLACK.with_alpha(0.68 * lit))
                        .child(row().id(pid).size(34.0, 34.0).radius(17.0).center().bg(*ACCENT).child(icon("play", 12.0, *ACCENT_INK)))
                        .child(text(g.name.clone(), bold(12.0, Color::WHITE).lines(2)).align_center())
                        .child(text(play_sub.clone(), font(10.0, Color::WHITE.with_alpha(0.85))).align_center())
                });
            let card = if pinterest {
                box_el.id(cid).scale(bounce(ui, cid, 1.0, 0.97))
            } else {
                col().id(cid).w(d).no_shrink().gap(4.0).align_center().scale(bounce(ui, cid, 1.0, 0.97)).child(box_el).child(text(g.name.clone(), bold(11.5, *TEXT).lines(1)).align_center()).child(text(play_sub, font(10.0, *TEXT_SECONDARY)).align_center())
            };
            tr = tr.child(card);
        }
        tr_els.push(tr);
    }
    if horizontal {
        let mut shelf = col().gap(gap).pad(2.0, 6.0, 2.0, 2.0);
        for tr in tr_els { shelf = shelf.child(tr); }
        shelf
    } else {
        let mut grid = row().w_full().gap(gap).align_start().pad(2.0, 6.0, 6.0, 2.0);
        for tr in tr_els { grid = grid.child(tr); }
        grid
    }
}

#[allow(clippy::too_many_arguments)]
fn build_more_like_this_tile<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    current_title: &str,
    album_artists: &[(String, String)],
    local_tracks: &[LocalTrack],
    snap: Option<&LibrarySnapshot>,
    is_local: bool,
    action: &mut Action,
) -> El<'a> {
    struct Rec {
        id: String,
        title: String,
        meta: String,
        cover: Option<String>,
        score: i32,
        same_artist: bool,
        rank: Option<usize>,
    }

    let lead = album_artists.first().map(|(_, n)| n.as_str()).unwrap_or("");
    let artist_set: HashSet<String> = album_artists.iter().map(|(_, n)| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
    let cur_low = current_title.trim().to_lowercase();
    let cur_is_ost = cur_low.contains("soundtrack") || cur_low.contains("ost") || cur_low.contains("motion picture");
    let mut seen_ids = HashSet::new();
    let mut seen_titles = HashSet::new();
    let mut recs: Vec<Rec> = Vec::new();

    if is_local {
        for t in local_tracks {
            let alb = t.album.trim();
            let alb_low = alb.to_lowercase();
            if alb.is_empty() || alb_low == cur_low || !seen_titles.insert(alb_low.clone()) {
                continue;
            }
            let same = artist_set.iter().any(|ar| t.artist.to_lowercase().contains(ar));
            let is_ost = alb_low.contains("soundtrack") || alb_low.contains("ost") || alb_low.contains("motion picture");
            let score = (if same { 200 } else { 0 }) + (if cur_is_ost && is_ost { 80 } else { 0 });
            recs.push(Rec {
                id: format!("lookup:{alb}|{lead}|{}", t.title),
                title: alb.to_string(),
                meta: t.artist.clone(),
                cover: t.has_art.then(|| format!("local-art:{}", t.id)),
                score,
                same_artist: same,
                rank: snap.and_then(|sn| sn.album_stats.get(&alb_low)).filter(|r| r.rank > 0).map(|r| r.rank),
            });
        }
    } else if let Some(sn) = snap {
        for s in sn.liked_songs.iter().chain(sn.recent_songs.iter()).chain(sn.forgotten_favorites.iter()).chain(sn.gacha_pool.iter()) {
            let Some(alb) = s.album.as_ref() else { continue };
            let name = alb.name.trim();
            let name_low = name.to_lowercase();
            if name.is_empty() || name_low == cur_low {
                continue;
            }
            let aid = if alb.id.trim().is_empty() { format!("lookup:{name}|{lead}|{}", s.title) } else { alb.id.clone() };
            if !seen_ids.insert(aid.clone()) || !seen_titles.insert(name_low.clone()) {
                continue;
            }
            let same = s.artists.iter().any(|a| artist_set.contains(&a.name.trim().to_lowercase()));
            let is_ost = name_low.contains("soundtrack") || name_low.contains("ost") || name_low.contains("motion picture");
            let stat = sn.album_stats.get(alb.id.trim()).or_else(|| sn.album_stats.get(&name_low));
            let plays = stat.map_or(0, |st| st.plays).max(sn.song_stats.get(&s.id).map_or(0, |st| st.plays));
            let score = (if same { 220 } else { 0 }) + (if cur_is_ost && is_ost { 90 } else { 0 }) + plays.min(40) as i32;
            recs.push(Rec {
                id: aid,
                title: name.to_string(),
                meta: clean_artist_names(s),
                cover: (!s.thumbnail.is_empty()).then(|| s.thumbnail.clone()),
                score,
                same_artist: same,
                rank: stat.filter(|r| r.rank > 0).map(|r| r.rank),
            });
        }
    }

    recs.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    recs.truncate(16);
    let same_count = recs.iter().filter(|r| r.same_artist).count();
    let tag_lbl = if is_local {
        "Local albums".to_string()
    } else if same_count > 0 && !lead.is_empty() {
        format!("{same_count} by {lead}")
    } else {
        "From your library".to_string()
    };

    let body = if recs.is_empty() {
        row()
            .w_full()
            .h(96.0)
            .radius(12.0)
            .center()
            .bg(Color::WHITE.with_alpha(0.03))
            .stroke(1.0, *BORDER_SUBTLE)
            .child(text("Listen to more albums to populate recommendations.", font(12.0, *TEXT_SECONDARY)))
    } else {
        let mut shelf = row().scroll_x(id("alb-mlt-scroll")).w_full().min_w(0.0).gap(12.0).pad(2.0, 4.0, 4.0, 4.0).align_start();
        for (i, r) in recs.iter().enumerate() {
            let cid = id_at("alb-mlt-card", i);
            let lit = hover(ui, cid);
            if ui.clicked(cid) {
                *action = Action::OpenAlbum(Opened { id: CollectionId::Album(r.id.clone()), title: r.title.clone(), cover: r.cover.clone() });
            }
            let disc_sz = 76.0;
            let inner = match r.cover.as_deref().and_then(|u| covers.get(u, disc_sz, disc_sz)) {
                Some(img) => image(img).size(disc_sz, disc_sz),
                None => row().size(disc_sz, disc_sz).center().bg(Color::WHITE.with_alpha(0.05)).child(icon("album", 20.0, *TEXT_TERTIARY)),
            };
            shelf = shelf.child(
                col()
                    .id(cid)
                    .w(118.0)
                    .no_shrink()
                    .pad(8.0, 8.0, 9.0, 8.0)
                    .gap(6.0)
                    .radius(13.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.032 + 0.058 * lit))
                    .stroke(
                        1.0,
                        if lit > 0.05 {
                            ACCENT.with_alpha(0.38 * lit)
                        } else if r.same_artist {
                            ACCENT.with_alpha(0.24)
                        } else {
                            *BORDER_SUBTLE
                        },
                    )
                    .scale(bounce(ui, cid, 1.0, 0.97))
                    .child(
                        div()
                            .size(disc_sz, disc_sz)
                            .no_shrink()
                            .child(build_cd_thumb(disc_sz, inner))
                            .child_opt(r.rank.map(|rk| {
                                row()
                                    .absolute(Some(0.0), Some(-6.0), None, None)
                                    .h(16.0)
                                    .px(5.0)
                                    .radius(8.0)
                                    .center()
                                    .bg(Color::BLACK.with_alpha(0.76))
                                    .stroke(1.0, Color::WHITE.with_alpha(0.14))
                                    .child(text(format!("#{rk}"), bold(8.5, Color::WHITE)))
                            }))
                            .child_if(lit > 0.08, || {
                                row()
                                    .absolute(Some((disc_sz - 28.0) * 0.5), None, None, Some((disc_sz - 28.0) * 0.5))
                                    .size(28.0, 28.0)
                                    .radius(14.0)
                                    .center()
                                    .bg(ACCENT.with_alpha(lit.clamp(0.0, 1.0)))
                                    .child(icon("play", 10.5, *ACCENT_INK))
                            }),
                    )
                    .child(text(r.title.clone(), bold(11.5, *TEXT).lines(1)).align_center())
                    .child(text(r.meta.clone(), font(10.0, if r.same_artist { ACCENT.with_alpha(0.9) } else { *TEXT_SECONDARY }).lines(1)).align_center()),
            );
        }
        shelf
    };

    bento_tile()
        .w_full()
        .no_shrink()
        .pad(11.0, 14.0, 10.0, 14.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .gap(8.0)
                        .align_center()
                        .child(text("More like this", bold(14.0, *TEXT)))
                        .child(
                            row()
                                .h(20.0)
                                .px(8.0)
                                .radius(10.0)
                                .align_center()
                                .bg(Color::WHITE.with_alpha(0.06))
                                .child(text(tag_lbl, font(10.0, *TEXT_SECONDARY))),
                        ),
                )
                .child(text(if recs.is_empty() { String::new() } else { format!("{} albums", recs.len()) }, font(11.0, *TEXT_TERTIARY))),
        )
        .child(body)
}

fn fmt_date_short(epoch_ms: i64) -> String {
    let days = (epoch_ms / 86_400_000).max(0) + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let doe = (days - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if m <= 2 { y + 1 } else { y };
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    format!("{mon} {d}, {yr}")
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn build_full_stats<'a>(
    state: &mut AlbumUiState,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    frame: &Frame,
    title: &'a str,
    songs: &[SongItem],
    summary: &AlbumSummary,
    album_stat: Option<&EntityStat>,
    activity: Option<&mochy_core::library::PlaylistActivity>,
    snap: Option<&LibrarySnapshot>,
    liked_ids: &HashSet<String>,
    morph: f32,
    action: &mut Action,
) -> El<'a> {
    let bid = id("alb-stats-back");
    let bl = hover(ui, bid);
    let now = mochy_core::stats::now_epoch_ms();
    let last_played_str = summary
        .last_played_at
        .map(|t| mochy_core::stats::format_relative_time(t, now))
        .unwrap_or_else(|| "—".into());
    let last_opened_str = activity
        .and_then(|a| a.last_visited_at)
        .map(|t| mochy_core::stats::format_relative_time(t, now))
        .unwrap_or_else(|| "Just now".into());
    let visits_sub = activity.map_or("1 open".into(), |a| {
        if a.visits <= 1 { "1 open".into() } else { format!("{} opens", a.visits) }
    });
    let first_played_str = summary
        .first_played_at
        .map(fmt_date_short)
        .unwrap_or_else(|| "—".into());
    let liked_count = songs.iter().filter(|s| liked_ids.contains(&s.id)).count();
    let unplayed = summary.total_tracks.saturating_sub(summary.heard_tracks);
    let avg_plays = if summary.total_tracks > 0 { summary.total_plays as f32 / summary.total_tracks as f32 } else { 0.0 };
    let avg_len_secs = if summary.total_tracks > 0 { summary.total_runtime_secs / summary.total_tracks as i64 } else { 0 };
    let top_share_pct = if summary.total_plays > 0 { (summary.max_track_plays * 100) / summary.total_plays } else { 0 };

    // Handle line graph range & metric toggles before building
    for &d in &[7usize, 14, 30] {
        if ui.clicked(id_at("alb-crange", d)) && state.chart_days != d {
            state.chart_days = d;
            state.selected_day_idx = None;
        }
    }
    if ui.clicked(id("alb-cmetric-plays")) {
        state.chart_metric_time = false;
    }
    if ui.clicked(id("alb-cmetric-time")) {
        state.chart_metric_time = true;
    }

    // Sleek capped-width Track-by-Track Play bars with interactive hover readout
    let max_p = summary.max_track_plays.max(1);
    let mut hovered_bar: Option<String> = None;
    let mut bars = row().w_full().h(140.0).gap(10.0).align_end().justify_center();
    for (i, s) in songs.iter().enumerate() {
        let st = snap.and_then(|sn| sn.song_stats.get(&s.id));
        let plays = st.map_or(0, |x| x.plays);
        let lms = st.map_or(0, |x| x.play_time_ms);
        let frac = ((plays as f32 / max_p as f32) * morph).clamp(0.04, 1.0);
        let idb = id_at("alb-sbar", i);
        let lit = hover(ui, idb);
        if lit > 0.1 {
            let p_word = if plays == 1 { "play" } else { "plays" };
            let t_str = if lms > 0 {
                format!(" · {}", mochy_core::stats::format_short_duration(lms))
            } else {
                String::new()
            };
            hovered_bar = Some(format!("#{} {} · {plays} {p_word}{t_str}", i + 1, s.title));
        }
        if ui.clicked(idb) {
            *action = Action::Play(songs.to_vec(), i);
        }
        bars = bars.child(
            col()
                .id(idb)
                .grow(1.0)
                .min_w(14.0)
                .h_full()
                .justify_end()
                .align_center()
                .gap(4.0)
                .child_if(plays > 0, || text(format!("{plays}"), bold(10.0, if lit > 0.1 || plays == max_p { *ACCENT } else { *TEXT_SECONDARY })))
                .child(
                    div()
                        .w(if songs.len() <= 8 { 44.0 } else { 26.0 })
                        .h((frac * 96.0).max(5.0))
                        .radius(7.0)
                        .bg(if lit > 0.1 { *ACCENT } else if plays == max_p && plays > 0 { ACCENT.with_alpha(0.82) } else { Color::WHITE.with_alpha(0.18 + 0.18 * lit) }),
                )
                .child(text(format!("{}", i + 1), if lit > 0.1 { bold(10.0, *ACCENT) } else { font(10.0, *TEXT_TERTIARY) })),
        );
    }

    // Interactive Day-by-Day Line Graph (7d / 14d / 30d, Plays / Time, crosshair, tooltip, click-to-pin)
    let chart_days = state.chart_days.max(7);
    let show_time = state.chart_metric_time;
    let analytics = state.analytics.as_deref();
    let daily_card = {
        struct DayPt {
            label: String,
            short_tick: String,
            plays: usize,
            listen_ms: i64,
        }
        let days: Vec<DayPt> = if let Some(an) = analytics {
            let take_n = chart_days.min(an.heatmap.len());
            an.heatmap[an.heatmap.len().saturating_sub(take_n)..]
                .iter()
                .map(|d| {
                    let unix_days = (d.day_index - 719_163).max(0);
                    let lbl = fmt_date_short(unix_days * 86_400_000);
                    let short = lbl.split(',').next().unwrap_or(&lbl).to_string();
                    DayPt {
                        label: short.clone(),
                        short_tick: short,
                        plays: d.plays,
                        listen_ms: d.listen_ms,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let chart_h = 162.0f32;
        let max_val: f32 = days
            .iter()
            .map(|d| if show_time { (d.listen_ms.max(0) as f32) / 60_000.0 } else { d.plays as f32 })
            .fold(0.0f32, f32::max)
            .max(1.0);
        let active_days = days.iter().filter(|d| d.plays > 0 || d.listen_ms > 0).count();
        let total_plays_win: usize = days.iter().map(|d| d.plays).sum();
        let total_ms_win: i64 = days.iter().map(|d| d.listen_ms.max(0)).sum();
        let summary_str = if show_time {
            format!("{} · {active_days} active", mochy_core::stats::format_short_duration(total_ms_win))
        } else {
            format!("{total_plays_win} plays · {active_days} active")
        };

        let range_pill = |ui: &mut Ui, d: usize, lbl: &'static str| -> El<'a> {
            let pid = id_at("alb-crange", d);
            let active = chart_days == d;
            let lit = hover(ui, pid);
            row()
                .id(pid)
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .center()
                .bg(if active { *ACCENT } else { Color::WHITE.with_alpha(0.04 + 0.06 * lit) })
                .child(text(lbl, if active { bold(10.0, *ACCENT_INK) } else { font(10.0, TEXT_SECONDARY.lerp(*TEXT, lit)) }))
        };
        let metric_pill = |ui: &mut Ui, pid: Id, active: bool, lbl: &'static str| -> El<'a> {
            let lit = hover(ui, pid);
            row()
                .id(pid)
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .center()
                .bg(if active { *PILL_ACTIVE } else { Color::WHITE.with_alpha(0.03 + 0.05 * lit) })
                .stroke(1.0, if active { ACCENT.with_alpha(0.40) } else { Color::TRANSPARENT })
                .child(text(lbl, if active { bold(10.0, *ACCENT) } else { font(10.0, TEXT_SECONDARY.lerp(*TEXT, lit)) }))
        };

        let body = if days.is_empty() {
            row()
                .w_full()
                .h(chart_h)
                .center()
                .child(text("Loading daily listening history…", font(12.0, *TEXT_SECONDARY)))
        } else {
            let graph_id = id("alb-line-graph");
            let gw = ui.rect(graph_id).map(|r| r.w).filter(|&w| w > 140.0).unwrap_or(560.0);
            let pad_l = 36.0f32;
            let pad_r = 16.0f32;
            let plot_w = (gw - pad_l - pad_r).max(60.0);
            let n = days.len().max(2);
            let step_x = plot_w / (n - 1) as f32;
            let top_y = 26.0f32;
            let base_y = chart_h - 24.0;
            let plot_h = (base_y - top_y).max(40.0);

            // Detect hover & click across full-height day columns
            let mut hovered_idx: Option<usize> = None;
            for i in 0..days.len() {
                let col_id = id_at("alb-lday", i);
                if hover(ui, col_id) > 0.05 {
                    hovered_idx = Some(i);
                }
                if ui.clicked(col_id) {
                    state.selected_day_idx = if state.selected_day_idx == Some(i) { None } else { Some(i) };
                }
            }
            if state.selected_day_idx.is_some_and(|idx| idx >= days.len()) {
                state.selected_day_idx = None;
            }
            let active_idx = hovered_idx.or(state.selected_day_idx);

            let mut canvas = div().id(graph_id).w_full().h(chart_h);

            // Faint horizontal reference grid lines + Y-axis labels
            for frac in [0.0f32, 0.5, 1.0] {
                let y = base_y - plot_h * frac;
                let y_lbl = if show_time {
                    let mins = (max_val * frac).round() as i64;
                    if mins == 0 { "0m".into() } else { format!("{mins}m") }
                } else {
                    format!("{}", (max_val * frac).round() as usize)
                };
                canvas = canvas
                    .child(
                        div()
                            .absolute(Some(y), Some(pad_r), None, Some(pad_l))
                            .h(1.0)
                            .bg(Color::WHITE.with_alpha(if frac == 0.0 { 0.12 } else { 0.06 })),
                    )
                    .child(
                        row()
                            .absolute(Some(y - 6.0), None, None, Some(0.0))
                            .w(pad_l - 6.0)
                            .justify_end()
                            .child(text(y_lbl, font(9.0, *TEXT_TERTIARY))),
                    );
            }

            // Compute coordinates for all days
            let pts: Vec<(f32, f32, f32)> = days
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let v = if show_time { (d.listen_ms.max(0) as f32) / 60_000.0 } else { d.plays as f32 };
                    let x = pad_l + i as f32 * step_x;
                    let y = base_y - ((v / max_val) * morph * plot_h);
                    (x, y, v)
                })
                .collect();

            // Subtle translucent area columns under each point (visual fullness)
            let col_bar_w = (step_x * 0.56).clamp(3.0, 22.0);
            for (i, &(x, y, v)) in pts.iter().enumerate() {
                if v <= 0.001 {
                    continue;
                }
                let is_active = active_idx == Some(i);
                let bh = (base_y - y).max(2.0);
                canvas = canvas.child(
                    div()
                        .absolute(Some(y), None, None, Some(x - col_bar_w * 0.5))
                        .w(col_bar_w)
                        .h(bh)
                        .radius(3.0)
                        .bg(ACCENT.with_alpha(if is_active { 0.24 } else { 0.08 })),
                );
            }

            // Active vertical crosshair guide line
            if let Some(ai) = active_idx {
                let (ax, _, _) = pts[ai];
                canvas = canvas.child(
                    div()
                        .absolute(Some(top_y - 6.0), None, None, Some(ax - 0.5))
                        .w(1.0)
                        .h(plot_h + 6.0)
                        .bg(ACCENT.with_alpha(0.45)),
                );
            }

            // Crisp connected dotted line segments between consecutive days
            for pair in pts.windows(2) {
                let (x1, y1, _) = pair[0];
                let (x2, y2, _) = pair[1];
                let dist = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
                let segs = ((dist / 3.0).ceil() as usize).clamp(4, 28);
                for s in 0..segs {
                    let t = s as f32 / segs as f32;
                    let px = x1 + (x2 - x1) * t - 1.25;
                    let py = y1 + (y2 - y1) * t - 1.25;
                    canvas = canvas.child(
                        div()
                            .absolute(Some(py), None, None, Some(px))
                            .size(2.5, 2.5)
                            .radius(1.25)
                            .bg(ACCENT.with_alpha(0.82)),
                    );
                }
            }

            // Full-height invisible hover/click columns + data nodes + X-axis ticks
            let hit_w = step_x.max(10.0);
            for (i, &(x, y, v)) in pts.iter().enumerate() {
                let col_id = id_at("alb-lday", i);
                let is_hovered = hovered_idx == Some(i);
                let is_selected = state.selected_day_idx == Some(i);
                let is_active = is_hovered || is_selected;

                // Selected ring halo
                if is_selected {
                    canvas = canvas.child(
                        div()
                            .absolute(Some(y - 9.0), None, None, Some(x - 9.0))
                            .size(18.0, 18.0)
                            .radius(9.0)
                            .bg(ACCENT.with_alpha(0.18))
                            .stroke(1.0, ACCENT.with_alpha(0.55)),
                    );
                }

                // Data node
                let nd = if is_active { 10.0 } else if v > 0.001 { 6.5 } else { 4.0 };
                canvas = canvas.child(
                    div()
                        .absolute(Some(y - nd * 0.5), None, None, Some(x - nd * 0.5))
                        .size(nd, nd)
                        .radius(nd * 0.5)
                        .bg(if v > 0.001 || is_active { *ACCENT } else { Color::WHITE.with_alpha(0.24) })
                        .stroke(1.5, Color::hex(0x16161c)),
                );

                // Value label above non-zero points when not too crowded and not covered by active tooltip
                if v > 0.001 && !is_active && days.len() <= 14 {
                    let lbl = if show_time {
                        format!("{}m", v.round() as i64)
                    } else {
                        format!("{}", days[i].plays)
                    };
                    canvas = canvas.child(
                        div()
                            .absolute(Some((y - 16.0).max(2.0)), None, None, Some(x - 14.0))
                            .w(28.0)
                            .center()
                            .child(text(lbl, bold(9.0, ACCENT.with_alpha(0.88)))),
                    );
                }

                // Clean X-axis date ticks scaled by window size
                let last = days.len().saturating_sub(1);
                let show_tick = if days.len() <= 7 {
                    true
                } else if days.len() <= 14 {
                    i == 0 || i == last / 3 || i == (last * 2) / 3 || i == last
                } else {
                    i == 0 || i == last / 4 || i == last / 2 || i == (last * 3) / 4 || i == last
                };
                if show_tick {
                    let tick = if i == last { "Today".to_string() } else { days[i].short_tick.clone() };
                    let tx = (x - 22.0).clamp(pad_l - 8.0, (gw - 44.0).max(pad_l - 8.0));
                    canvas = canvas.child(
                        div()
                            .absolute(Some(chart_h - 15.0), None, None, Some(tx))
                            .w(44.0)
                            .center()
                            .child(text(tick, if is_active { bold(9.0, *ACCENT) } else { font(9.0, *TEXT_TERTIARY) })),
                    );
                }

                // Invisible full-height interactive column on top for effortless hover & click
                canvas = canvas.child(
                    div()
                        .id(col_id)
                        .absolute(Some(0.0), None, None, Some((x - hit_w * 0.5).max(0.0)))
                        .w(hit_w)
                        .h(chart_h),
                );
            }

            // Floating clamped tooltip card for active (hovered or pinned) day
            if let Some(ai) = active_idx {
                let d = &days[ai];
                let (ax, ay, _) = pts[ai];
                let tip_w = 148.0f32;
                let tx = (ax - tip_w * 0.5).clamp(pad_l, (gw - tip_w - 4.0).max(pad_l));
                let ty = if ay > 68.0 { (ay - 52.0).max(2.0) } else { 2.0 };
                let p_word = if d.plays == 1 { "play" } else { "plays" };
                let pin_tag = if hovered_idx.is_none() && state.selected_day_idx == Some(ai) { " · pinned" } else { "" };
                canvas = canvas.child(
                    col()
                        .absolute(Some(ty), None, None, Some(tx))
                        .w(tip_w)
                        .pad(6.0, 9.0, 6.0, 9.0)
                        .gap(1.0)
                        .radius(10.0)
                        .bg(Color::hex(0x1e1e26).with_alpha(0.96))
                        .stroke(1.0, ACCENT.with_alpha(0.45))
                        .shadow(4.0, 14.0, Color::BLACK.with_alpha(0.45))
                        .child(text(format!("{}{pin_tag}", d.label), bold(10.0, *ACCENT).lines(1)))
                        .child(text(
                            format!("{} {p_word} · {}", d.plays, mochy_core::stats::format_short_duration(d.listen_ms)),
                            font(10.0, *TEXT).lines(1),
                        )),
                );
            }

            let hint = if active_idx.is_none() {
                "Hover to inspect · Click a day to pin"
            } else if state.selected_day_idx.is_some() {
                "Click pinned day again to clear"
            } else {
                "Click day to pin details"
            };
            col()
                .w_full()
                .gap(4.0)
                .child(canvas)
                .child(row().w_full().justify_between().child(text(summary_str, font(10.5, *TEXT_TERTIARY))).child(text(hint, font(10.0, *TEXT_TERTIARY))))
        };

        bento_tile()
            .w_full()
            .pad(PAD, PAD, PAD, PAD)
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .wrap()
                    .gap(8.0)
                    .align_center()
                    .justify_between()
                    .child(text(if show_time { format!("Daily listening time · Last {chart_days}d") } else { format!("Daily plays · Last {chart_days}d") }, bold(14.0, *TEXT)))
                    .child(
                        row()
                            .gap(6.0)
                            .align_center()
                            .child(
                                row()
                                    .pad(2.0, 2.0, 2.0, 2.0)
                                    .gap(2.0)
                                    .radius(13.0)
                                    .bg(Color::WHITE.with_alpha(0.04))
                                    .stroke(1.0, *BORDER_SUBTLE)
                                    .child(metric_pill(ui, id("alb-cmetric-plays"), !show_time, "Plays"))
                                    .child(metric_pill(ui, id("alb-cmetric-time"), show_time, "Time")),
                            )
                            .child(
                                row()
                                    .pad(2.0, 2.0, 2.0, 2.0)
                                    .gap(2.0)
                                    .radius(13.0)
                                    .bg(Color::WHITE.with_alpha(0.04))
                                    .stroke(1.0, *BORDER_SUBTLE)
                                    .child(range_pill(ui, 7, "7d"))
                                    .child(range_pill(ui, 14, "14d"))
                                    .child(range_pill(ui, 30, "30d")),
                            ),
                    ),
            )
            .child(body)
    };

    let kpi = |lbl: &'static str, val: String, sub: String| -> El<'a> {
        bento_tile()
            .grow(1.0)
            .pad(13.0, 15.0, 13.0, 15.0)
            .gap(3.0)
            .child(text(lbl, bold(9.5, *TEXT_TERTIARY)))
            .child(text(val, bold(20.0, *TEXT).lines(1)))
            .child(text(sub, font(10.5, *TEXT_SECONDARY).lines(1)))
    };

    let insights_card = bento_tile()
        .grow(1.0)
        .pad(14.0, 16.0, 14.0, 16.0)
        .gap(8.0)
        .child(text("Album insights", bold(13.5, *TEXT)))
        .child(row().w_full().justify_between().child(text("Top track share", font(11.5, *TEXT_SECONDARY))).child(text(format!("{top_share_pct}%"), bold(12.0, *ACCENT))))
        .child(row().w_full().justify_between().child(text("Avg plays / track", font(11.5, *TEXT_SECONDARY))).child(text(format!("{avg_plays:.1}"), bold(12.0, *TEXT))))
        .child(row().w_full().justify_between().child(text("Avg track length", font(11.5, *TEXT_SECONDARY))).child(text(fmt_dur(avg_len_secs), bold(12.0, *TEXT))))
        .child(row().w_full().justify_between().child(text("Liked tracks", font(11.5, *TEXT_SECONDARY))).child(text(format!("{liked_count} / {}", summary.total_tracks), bold(12.0, *TEXT))))
        .child(row().w_full().justify_between().child(text("Unplayed tracks", font(11.5, *TEXT_SECONDARY))).child(text(format!("{unplayed}"), bold(12.0, *TEXT))));

    let top_card = summary.top_track_idx.map(|i| {
        let s = &songs[i];
        let st = snap.and_then(|sn| sn.song_stats.get(&s.id));
        let art = match covers.get(&s.thumbnail, 56.0, 56.0) {
            Some(img) => image(img).size(56.0, 56.0).radius(10.0).no_shrink(),
            None => row().size(56.0, 56.0).radius(10.0).center().bg(Color::WHITE.with_alpha(0.06)).child(icon("music", 18.0, *TEXT_TERTIARY)),
        };
        bento_tile().grow(1.3).pad(14.0, 16.0, 14.0, 16.0).justify_center().child(
            row()
                .w_full()
                .gap(14.0)
                .align_center()
                .child(art)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text("MOST PLAYED TRACK", bold(10.0, *ACCENT)))
                        .child(text(s.title.clone(), bold(16.0, *TEXT).lines(1)))
                        .child(text(format!("Track {} · {}", i + 1, clean_artist_names(s)), font(12.0, *TEXT_SECONDARY).lines(1))),
                )
                .child(
                    col()
                        .align_end()
                        .child(text(format!("{} plays", st.map_or(0, |x| x.plays)), bold(16.0, *TEXT)))
                        .child(text(mochy_core::stats::format_short_duration(st.map_or(0, |x| x.play_time_ms)), font(11.5, *TEXT_SECONDARY))),
                ),
        )
    });

    col()
        .scroll_y(id("alb-stats-scroll"))
        .w_full()
        .h_full()
        .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
        .gap(GAP)
        .opacity(morph.clamp(0.0, 1.0))
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(
                    row()
                        .gap(12.0)
                        .align_center()
                        .child(row().id(bid).h(32.0).px(12.0).gap(6.0).radius(16.0).align_center().bg(SURFACE.lerp(*SURFACE_HOVER, bl)).stroke(1.0, *BORDER_SUBTLE).child(icon("arrowLeft", 13.0, *TEXT)).child(text("Back to album", bold(12.0, *TEXT))))
                        .child(col().gap(1.0).child(text("ALBUM ANALYTICS", bold(10.0, *TEXT_TERTIARY))).child(text_raw(title, bold(20.0, *TEXT).lines(1)))),
                )
                .child_opt(album_stat.filter(|r| r.rank > 0).map(|rs| row().h(28.0).px(12.0).radius(14.0).align_center().bg(ACCENT.with_alpha(0.14)).stroke(1.0, ACCENT.with_alpha(0.35)).child(text(format!("#{} · {}", rs.rank, rs.tier), bold(12.0, *ACCENT))))),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(kpi("ALBUM RANK", album_stat.filter(|r| r.rank > 0).map_or("—".into(), |r| format!("#{}", r.rank)), album_stat.map_or("Unranked".into(), |r| format!("{} tier", r.tier))))
                .child(kpi("TOTAL PLAYS", fmt_num(summary.total_plays), format!("{} heard · {unplayed} unplayed", summary.heard_tracks)))
                .child(kpi("LISTENING TIME", mochy_core::stats::format_short_duration(summary.total_listen_ms), format!("{} runtime", fmt_runtime(summary.total_runtime_secs))))
                .child(kpi("COVERAGE", if summary.total_tracks > 0 { format!("{}%", (summary.heard_tracks * 100) / summary.total_tracks) } else { "0%".into() }, format!("{} / {} tracks", summary.heard_tracks, summary.total_tracks))),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(kpi("LAST PLAYED", last_played_str, "Most recent listen".into()))
                .child(kpi("LAST OPENED", last_opened_str, visits_sub))
                .child(kpi("FIRST PLAYED", first_played_str, "Discovery date".into()))
                .child(kpi("AVG PLAYS / TRACK", format!("{avg_plays:.1}"), format!("{liked_count} liked"))),
        )
        .child(daily_card)
        .child(
            bento_tile()
                .w_full()
                .pad(PAD, PAD, PAD, PAD)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .align_center()
                        .justify_between()
                        .gap(10.0)
                        .child(text("Track-by-track plays", bold(14.0, *TEXT)))
                        .child(match hovered_bar {
                            Some(info) => text(info, bold(11.0, *ACCENT).lines(1)),
                            None => text("Hover to inspect · Click any bar to play", font(11.0, *TEXT_TERTIARY)),
                        }),
                )
                .child(bars),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child_opt(top_card)
                .child(insights_card),
        )
}
