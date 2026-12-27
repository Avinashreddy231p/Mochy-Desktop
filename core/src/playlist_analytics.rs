// dedicated playlist analytics engine: keeps all statistical computation, attribution, heatmaps,
// completion rates, skip tracking, and concentration math out of UI code

use crate::library::{playlist_rank_score, PlayEvent, PlaylistActivity, Skip};
use crate::youtube::models::SongItem;
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone};
use std::collections::{HashMap, HashSet};

pub const HEATMAP_WEEKS: usize = 16;
pub const HEATMAP_DAYS: usize = HEATMAP_WEEKS * 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttributionMode {
    #[default]
    Fractional,
    Primary,
    Full,
}

#[derive(Clone, Debug, Default)]
pub struct HeatmapDay {
    pub day_index: i64, // NaiveDate::num_days_from_ce
    pub plays: usize,
    pub listen_ms: i64,
}

#[derive(Clone, Debug)]
pub struct TrackPlayEntry {
    pub song: SongItem,
    pub plays: usize,
    pub listen_ms: i64,
    pub avg_completion_pct: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct SkipEntry {
    pub song: SongItem,
    pub skips: usize,
}

#[derive(Clone, Debug)]
pub struct ArtistRanking {
    pub name: String,
    pub plays_weighted: f32,
    pub unique_tracks: usize,
    pub listen_ms: i64,
}

#[derive(Clone, Debug)]
pub struct AlbumRanking {
    pub name: String,
    pub artist: String,
    pub plays: usize,
    pub unique_tracks: usize,
    pub listen_ms: i64,
}

#[derive(Clone, Debug, Default)]
pub struct PlaylistAnalytics {
    pub playlist_id: String,
    // overview
    pub total_tracks: usize,
    pub unplayed_tracks: usize,
    pub liked_count: usize,
    pub liked_pct: usize,
    pub unique_artists: usize,
    pub artist_diversity_pct: f32,
    pub unique_albums: usize,
    pub avg_track_secs: i64,
    pub shortest: Option<(String, i64)>,
    pub longest: Option<(String, i64)>,
    // listening
    pub total_plays: usize,
    pub total_listen_ms: i64,
    pub actual_listen_ms: i64,
    pub estimated_listen_ms: i64,
    pub total_runtime_secs: i64,
    pub played_count: usize,
    pub coverage_pct: usize,
    pub avg_plays_per_track: f32,
    pub avg_completion_pct: Option<f32>,
    // concentration distribution
    pub top1_share_pct: f32,
    pub top5_share_pct: f32,
    pub rest_share_pct: f32,
    // timeline & consistency
    pub first_played_at: Option<i64>,
    pub last_played_at: Option<i64>,
    pub created_at: Option<i64>,
    pub active_days: usize,
    pub most_active_day_plays: usize,
    pub most_active_day_label: Option<String>,
    pub avg_plays_per_active_day: f32,
    pub heatmap: Vec<HeatmapDay>,
    // rankings
    pub most_played: Option<TrackPlayEntry>,
    pub top_replayed: Vec<TrackPlayEntry>,
    pub most_skipped: Vec<SkipEntry>,
    pub top_artists_fractional: Vec<ArtistRanking>,
    pub top_artists_primary: Vec<ArtistRanking>,
    pub top_artists_full: Vec<ArtistRanking>,
    pub top_albums: Vec<AlbumRanking>,
    // engagement
    pub rank: usize,
    pub total_ranked_playlists: usize,
    pub percentile: Option<f32>,
    pub tier: String,
    pub tier_hint: String,
    pub score: f32,
}

impl PlaylistAnalytics {
    pub fn artists_for(&self, mode: AttributionMode) -> &[ArtistRanking] {
        match mode {
            AttributionMode::Fractional => &self.top_artists_fractional,
            AttributionMode::Primary => &self.top_artists_primary,
            AttributionMode::Full => &self.top_artists_full,
        }
    }
}

pub fn tier_explanation(tier: &str) -> &'static str {
    match tier {
        "S+" => "Top 2% of playlists",
        "S" => "Top 10% of playlists",
        "A" => "Top 25% of playlists",
        "B" => "Top 50% of playlists",
        "C" => "Top 75% of playlists",
        "D" => "Bottom 25% of playlists",
        _ => "Unranked",
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute(
    playlist_id: &str,
    songs: &[SongItem],
    events: &[PlayEvent],
    skips: &[Skip],
    liked_ids: &HashSet<String>,
    activity: Option<&PlaylistActivity>,
    created_at: Option<i64>,
    rank: usize,
    total_ranked_playlists: usize,
    tier: String,
) -> PlaylistAnalytics {
    let total_tracks = songs.len();
    let song_map: HashMap<&str, &SongItem> = songs.iter().map(|s| (s.id.as_str(), s)).collect();

    let mut total_runtime_secs = 0i64;
    let mut timed_tracks = 0usize;
    let mut shortest: Option<(String, i64)> = None;
    let mut longest: Option<(String, i64)> = None;
    let mut liked_count = 0usize;

    let mut unique_artist_set: HashSet<String> = HashSet::new();
    let mut unique_album_set: HashSet<String> = HashSet::new();

    // per-artist track membership
    let mut artist_tracks: HashMap<String, (String, HashSet<&str>)> = HashMap::new();
    let mut album_tracks: HashMap<String, (String, String, HashSet<&str>)> = HashMap::new();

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
        let primary_artist = song
            .artists
            .first()
            .map(|a| a.name.trim().to_lowercase())
            .unwrap_or_default();
        for a in &song.artists {
            let name = a.name.trim();
            if !name.is_empty() {
                let key = name.to_lowercase();
                unique_artist_set.insert(key.clone());
                let entry = artist_tracks.entry(key).or_insert_with(|| (name.to_string(), HashSet::new()));
                entry.1.insert(song.id.as_str());
            }
        }
        if let Some(alb) = &song.album {
            let alb_name = alb.name.trim();
            if !alb_name.is_empty() {
                // key by album.id first, falling back to (name, primary_artist) so distinct albums sharing a title don't collide
                let alb_key = if !alb.id.trim().is_empty() {
                    format!("id:{}", alb.id.trim())
                } else {
                    format!("na:{}|{}", alb_name.to_lowercase(), primary_artist)
                };
                unique_album_set.insert(alb_key.clone());
                let artist_label = song.artists.first().map(|a| a.name.trim().to_string()).unwrap_or_default();
                let entry = album_tracks.entry(alb_key).or_insert_with(|| (alb_name.to_string(), artist_label, HashSet::new()));
                entry.2.insert(song.id.as_str());
            }
        }
    }

    // event aggregation scoped strictly to songs in this playlist
    let mut per_song_plays: HashMap<&str, usize> = HashMap::new();
    let mut per_song_ms: HashMap<&str, i64> = HashMap::new();
    let mut per_song_comp_sum: HashMap<&str, f32> = HashMap::new();
    let mut per_song_comp_cnt: HashMap<&str, usize> = HashMap::new();

    let mut art_frac: HashMap<String, (f32, i64)> = HashMap::new();
    let mut art_prim: HashMap<String, (f32, i64)> = HashMap::new();
    let mut art_full: HashMap<String, (f32, i64)> = HashMap::new();
    let mut alb_stats: HashMap<String, (usize, i64)> = HashMap::new();

    let mut day_counts: HashMap<NaiveDate, (usize, i64)> = HashMap::new();

    let mut total_plays = 0usize;
    let mut actual_listen_ms = 0i64;
    let mut estimated_listen_ms = 0i64;
    let mut first_played_at: Option<i64> = None;
    let mut last_played_at: Option<i64> = None;
    let mut comp_sum = 0.0f32;
    let mut comp_cnt = 0usize;

    for ev in events {
        let Some(&song) = song_map.get(ev.song_id.as_str()) else {
            continue;
        };
        total_plays += 1;
        let is_actual = ev.play_time > 0;
        let ms = if is_actual {
            actual_listen_ms += ev.play_time;
            ev.play_time
        } else {
            let est = song.duration.unwrap_or(200).max(0) * 1000;
            estimated_listen_ms += est;
            est
        };
        *per_song_plays.entry(song.id.as_str()).or_insert(0) += 1;
        *per_song_ms.entry(song.id.as_str()).or_insert(0) += ms;

        if is_actual {
            if let Some(dur) = song.duration.filter(|&d| d > 0) {
                let pct = ((ev.play_time as f32) / (dur as f32 * 1000.0)).clamp(0.0, 1.0) * 100.0;
                *per_song_comp_sum.entry(song.id.as_str()).or_insert(0.0) += pct;
                *per_song_comp_cnt.entry(song.id.as_str()).or_insert(0) += 1;
                comp_sum += pct;
                comp_cnt += 1;
            }
        }

        first_played_at = Some(first_played_at.map_or(ev.played_at, |p| p.min(ev.played_at)));
        last_played_at = Some(last_played_at.map_or(ev.played_at, |p| p.max(ev.played_at)));

        if let Some(dt) = DateTime::from_timestamp_millis(ev.played_at) {
            let day = dt.with_timezone(&Local).date_naive();
            let slot = day_counts.entry(day).or_insert((0, 0));
            slot.0 += 1;
            slot.1 += ms;
        }

        // multi-artist attribution (fractional, primary, full)
        let valid_artists: Vec<String> = song
            .artists
            .iter()
            .map(|a| a.name.trim().to_lowercase())
            .filter(|n| !n.is_empty())
            .collect();
        if !valid_artists.is_empty() {
            let frac_w = 1.0 / valid_artists.len() as f32;
            let frac_ms = ms / valid_artists.len() as i64;
            for (idx, ak) in valid_artists.iter().enumerate() {
                let ef = art_frac.entry(ak.clone()).or_insert((0.0, 0));
                ef.0 += frac_w;
                ef.1 += frac_ms;

                let el = art_full.entry(ak.clone()).or_insert((0.0, 0));
                el.0 += 1.0;
                el.1 += ms;

                if idx == 0 {
                    let ep = art_prim.entry(ak.clone()).or_insert((0.0, 0));
                    ep.0 += 1.0;
                    ep.1 += ms;
                }
            }
        }

        // album identity attribution
        if let Some(alb) = &song.album {
            let alb_name = alb.name.trim();
            if !alb_name.is_empty() {
                let primary_artist = valid_artists.first().map(String::as_str).unwrap_or("");
                let alb_key = if !alb.id.trim().is_empty() {
                    format!("id:{}", alb.id.trim())
                } else {
                    format!("na:{}|{primary_artist}", alb_name.to_lowercase())
                };
                let slot = alb_stats.entry(alb_key).or_insert((0, 0));
                slot.0 += 1;
                slot.1 += ms;
            }
        }
    }

    // skip aggregation scoped strictly to songs in this playlist
    let mut skip_counts: HashMap<&str, usize> = HashMap::new();
    for sk in skips {
        if song_map.contains_key(sk.song_id.as_str()) {
            *skip_counts.entry(sk.song_id.as_str()).or_insert(0) += 1;
        }
    }
    let mut most_skipped: Vec<SkipEntry> = skip_counts
        .into_iter()
        .filter_map(|(sid, cnt)| song_map.get(sid).map(|&s| SkipEntry { song: s.clone(), skips: cnt }))
        .collect();
    most_skipped.sort_by(|a, b| b.skips.cmp(&a.skips).then_with(|| a.song.title.cmp(&b.song.title)));
    most_skipped.truncate(5);

    // track play rankings + concentration distribution
    let mut track_entries: Vec<TrackPlayEntry> = per_song_plays
        .iter()
        .filter_map(|(&sid, &plays)| {
            let &song = song_map.get(sid)?;
            let listen_ms = per_song_ms.get(sid).copied().unwrap_or(0);
            let avg_completion_pct = match (per_song_comp_sum.get(sid), per_song_comp_cnt.get(sid)) {
                (Some(&s), Some(&c)) if c > 0 => Some(s / c as f32),
                _ => None,
            };
            Some(TrackPlayEntry { song: song.clone(), plays, listen_ms, avg_completion_pct })
        })
        .collect();
    track_entries.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.listen_ms.cmp(&a.listen_ms)).then_with(|| a.song.title.cmp(&b.song.title)));

    let top1_plays = track_entries.first().map_or(0, |t| t.plays);
    let top5_plays: usize = track_entries.iter().take(5).map(|t| t.plays).sum();
    let (top1_share_pct, top5_share_pct, rest_share_pct) = if total_plays > 0 {
        let t1 = (top1_plays as f32 / total_plays as f32) * 100.0;
        let t5 = (top5_plays as f32 / total_plays as f32) * 100.0;
        (t1, t5, (100.0 - t5).max(0.0))
    } else {
        (0.0, 0.0, 0.0)
    };
    let most_played = track_entries.first().cloned();
    let top_replayed = track_entries.into_iter().take(5).collect();

    // build artist rankings for all 3 attribution modes
    let build_artists = |src: &HashMap<String, (f32, i64)>| -> Vec<ArtistRanking> {
        let mut out: Vec<ArtistRanking> = artist_tracks
            .iter()
            .map(|(key, (display, tracks))| {
                let (w_plays, ms) = src.get(key).copied().unwrap_or((0.0, 0));
                ArtistRanking { name: display.clone(), plays_weighted: w_plays, unique_tracks: tracks.len(), listen_ms: ms }
            })
            .collect();
        out.sort_by(|a, b| {
            b.plays_weighted
                .partial_cmp(&a.plays_weighted)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.unique_tracks.cmp(&a.unique_tracks))
                .then_with(|| b.listen_ms.cmp(&a.listen_ms))
                .then_with(|| a.name.cmp(&b.name))
        });
        out.truncate(6);
        out
    };
    let top_artists_fractional = build_artists(&art_frac);
    let top_artists_primary = build_artists(&art_prim);
    let top_artists_full = build_artists(&art_full);

    let mut top_albums: Vec<AlbumRanking> = album_tracks
        .into_iter()
        .map(|(key, (name, artist, tracks))| {
            let (plays, ms) = alb_stats.get(&key).copied().unwrap_or((0, 0));
            AlbumRanking { name, artist, plays, unique_tracks: tracks.len(), listen_ms: ms }
        })
        .collect();
    top_albums.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.unique_tracks.cmp(&a.unique_tracks)).then_with(|| b.listen_ms.cmp(&a.listen_ms)).then_with(|| a.name.cmp(&b.name)));
    top_albums.truncate(6);

    // timeline consistency & 16-week contribution heatmap
    let active_days = day_counts.len();
    let most_active = day_counts.iter().max_by_key(|(_, (p, ms))| (*p, *ms));
    let most_active_day_plays = most_active.map_or(0, |(_, (p, _))| *p);
    let most_active_day_label = most_active.map(|(d, _)| d.format("%b %d").to_string());
    let avg_plays_per_active_day = if active_days > 0 { total_plays as f32 / active_days as f32 } else { 0.0 };

    let today = Local::now().date_naive();
    let mut heatmap = Vec::with_capacity(HEATMAP_DAYS);
    for offset in (0..HEATMAP_DAYS).rev() {
        let day = today - chrono::Duration::days(offset as i64);
        let (plays, listen_ms) = day_counts.get(&day).copied().unwrap_or((0, 0));
        heatmap.push(HeatmapDay { day_index: day.num_days_from_ce() as i64, plays, listen_ms });
    }
    let _ = Local.with_ymd_and_hms(2026, 1, 1, 0, 0, 0);

    let total_listen_ms = actual_listen_ms + estimated_listen_ms;
    let played_count = per_song_plays.len();
    let unplayed_tracks = total_tracks.saturating_sub(played_count);
    let coverage_pct = if total_tracks > 0 { (played_count as f32 / total_tracks as f32 * 100.0).round() as usize } else { 0 };
    let liked_pct = if total_tracks > 0 { (liked_count as f32 / total_tracks as f32 * 100.0).round() as usize } else { 0 };
    let unique_artists = unique_artist_set.len();
    let artist_diversity_pct = if total_tracks > 0 { (unique_artists as f32 / total_tracks as f32) * 100.0 } else { 0.0 };
    let unique_albums = unique_album_set.len();
    let avg_plays_per_track = if total_tracks > 0 { total_plays as f32 / total_tracks as f32 } else { 0.0 };
    let avg_track_secs = if timed_tracks > 0 { total_runtime_secs / timed_tracks as i64 } else { 0 };
    let avg_completion_pct = if comp_cnt > 0 { Some(comp_sum / comp_cnt as f32) } else { None };
    let score = playlist_rank_score(total_plays, total_listen_ms, activity, chrono::Utc::now().timestamp_millis());
    let percentile = if rank > 0 && total_ranked_playlists > 0 {
        Some((rank as f32 / total_ranked_playlists as f32) * 100.0)
    } else {
        None
    };
    let tier_hint = tier_explanation(&tier).to_string();

    PlaylistAnalytics {
        playlist_id: playlist_id.to_string(),
        total_tracks,
        unplayed_tracks,
        liked_count,
        liked_pct,
        unique_artists,
        artist_diversity_pct,
        unique_albums,
        avg_track_secs,
        shortest,
        longest,
        total_plays,
        total_listen_ms,
        actual_listen_ms,
        estimated_listen_ms,
        total_runtime_secs,
        played_count,
        coverage_pct,
        avg_plays_per_track,
        avg_completion_pct,
        top1_share_pct,
        top5_share_pct,
        rest_share_pct,
        first_played_at,
        last_played_at,
        created_at,
        active_days,
        most_active_day_plays,
        most_active_day_label,
        avg_plays_per_active_day,
        heatmap,
        most_played,
        top_replayed,
        most_skipped,
        top_artists_fractional,
        top_artists_primary,
        top_artists_full,
        top_albums,
        rank,
        total_ranked_playlists,
        percentile,
        tier,
        tier_hint,
        score,
    }
}
