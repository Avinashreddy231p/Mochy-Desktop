// listening stats engine powering the desktop Last.fm / stats.fm-style dashboard
// worked out 100% locally from play history; nothing here leaves the device

use crate::library::{LibrarySong, PlayEvent};
use crate::youtube::models::SongItem;
pub use chrono::NaiveDate;
use chrono::{Datelike, Duration, Local, NaiveDateTime, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_SONGS: usize = 50;
pub const MAX_ARTISTS: usize = 50;
pub const MAX_ALBUMS: usize = 50;
pub const MAX_NEW_SONGS: usize = 20;
pub const MAX_GENRES: usize = 20;
pub const MAX_RECENT: usize = 100;
// plays closer than this (on top of the song itself) count as one sitting
pub const SESSION_GAP_MS: i64 = 10 * 60_000;
// a song must be played at least this many times in one day to count as "on repeat"
pub const REPEAT_MIN_PLAYS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StatsKind {
    Days7,
    Days30,
    Days90,
    Days180,
    Days365,
    AllTime,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsRange {
    pub kind: StatsKind,
    pub year: i32,
    pub month: u32,
    #[serde(default)]
    pub offset: u32,
}

impl StatsRange {
    pub fn days7() -> Self {
        Self { kind: StatsKind::Days7, year: 0, month: 1, offset: 0 }
    }

    pub fn days30() -> Self {
        Self { kind: StatsKind::Days30, year: 0, month: 1, offset: 0 }
    }

    pub fn days90() -> Self {
        Self { kind: StatsKind::Days90, year: 0, month: 1, offset: 0 }
    }

    pub fn days180() -> Self {
        Self { kind: StatsKind::Days180, year: 0, month: 1, offset: 0 }
    }

    pub fn days365() -> Self {
        Self { kind: StatsKind::Days365, year: 0, month: 1, offset: 0 }
    }

    pub fn all_time() -> Self {
        Self { kind: StatsKind::AllTime, year: 0, month: 1, offset: 0 }
    }

    pub fn week(iso_year: i32, iso_week: u32) -> Self {
        Self {
            kind: StatsKind::Week,
            year: iso_year,
            month: iso_week.clamp(1, 53),
            offset: 0,
        }
    }

    pub fn month(year: i32, month: u32) -> Self {
        Self {
            kind: StatsKind::Month,
            year,
            month: month.clamp(1, 12),
            offset: 0,
        }
    }

    pub fn year(year: i32) -> Self {
        Self {
            kind: StatsKind::Year,
            year,
            month: 1,
            offset: 0,
        }
    }

    pub fn span_days(&self) -> Option<i64> {
        match self.kind {
            StatsKind::Days7 => Some(7),
            StatsKind::Days30 => Some(30),
            StatsKind::Days90 => Some(90),
            StatsKind::Days180 => Some(180),
            StatsKind::Days365 => Some(365),
            _ => None,
        }
    }

    pub fn latest(&self) -> Self {
        Self { offset: 0, ..*self }
    }

    pub fn week_of(date: NaiveDate) -> Self {
        let iso = date.iso_week();
        Self::week(iso.year(), iso.week())
    }

    pub fn month_of(date: NaiveDate) -> Self {
        Self::month(date.year(), date.month())
    }

    pub fn year_of(date: NaiveDate) -> Self {
        Self::year(date.year())
    }

    pub fn short_label(&self) -> &'static str {
        match self.kind {
            StatsKind::Days7 => "7D",
            StatsKind::Days30 => "30D",
            StatsKind::Days90 => "3M",
            StatsKind::Days180 => "6M",
            StatsKind::Days365 => "1Y",
            StatsKind::AllTime => "All",
            StatsKind::Week => "Week",
            StatsKind::Month => "Month",
            StatsKind::Year => "Year",
        }
    }

    pub fn start_for(&self, today: NaiveDate, first_day: Option<NaiveDate>) -> NaiveDate {
        if let Some(span) = self.span_days() {
            let shift = span * (self.offset as i64);
            return today - Duration::days(shift + span - 1);
        }
        match self.kind {
            StatsKind::AllTime => first_day.unwrap_or(today).min(today),
            StatsKind::Week => {
                let w = self.month.clamp(1, 53);
                NaiveDate::from_isoywd_opt(self.year, w, chrono::Weekday::Mon)
                    .or_else(|| NaiveDate::from_isoywd_opt(self.year, 52, chrono::Weekday::Mon))
                    .unwrap_or(today)
            }
            StatsKind::Month => NaiveDate::from_ymd_opt(self.year, self.month.clamp(1, 12), 1)
                .unwrap_or_else(|| NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap()),
            StatsKind::Year => NaiveDate::from_ymd_opt(self.year, 1, 1)
                .unwrap_or_else(|| NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap()),
            _ => today,
        }
    }

    pub fn end_exclusive_for(&self, today: NaiveDate) -> NaiveDate {
        if let Some(span) = self.span_days() {
            let shift = span * (self.offset as i64);
            return today + Duration::days(1 - shift);
        }
        match self.kind {
            StatsKind::AllTime => today + Duration::days(1),
            StatsKind::Week => self.start_for(today, None) + Duration::days(7),
            StatsKind::Month => {
                if self.month >= 12 {
                    NaiveDate::from_ymd_opt(self.year + 1, 1, 1).unwrap()
                } else {
                    NaiveDate::from_ymd_opt(self.year, self.month + 1, 1).unwrap()
                }
            }
            StatsKind::Year => NaiveDate::from_ymd_opt(self.year + 1, 1, 1).unwrap(),
            _ => today + Duration::days(1),
        }
    }

    pub fn start(&self) -> NaiveDate {
        self.start_for(today_local(), None)
    }

    pub fn end_exclusive(&self) -> NaiveDate {
        self.end_exclusive_for(today_local())
    }

    pub fn is_calendar(&self) -> bool {
        matches!(self.kind, StatsKind::Week | StatsKind::Month | StatsKind::Year)
    }

    pub fn previous(&self) -> Self {
        if self.span_days().is_some() {
            return Self { offset: self.offset.saturating_add(1), ..*self };
        }
        match self.kind {
            StatsKind::Week => {
                let start = self.start_for(today_local(), None);
                Self::week_of(start - Duration::days(7))
            }
            StatsKind::Month => {
                if self.month <= 1 {
                    Self::month(self.year - 1, 12)
                } else {
                    Self::month(self.year, self.month - 1)
                }
            }
            StatsKind::Year => Self::year(self.year - 1),
            other => Self { kind: other, year: self.year, month: self.month, offset: self.offset },
        }
    }

    pub fn next(&self) -> Self {
        if self.span_days().is_some() {
            return Self { offset: self.offset.saturating_sub(1), ..*self };
        }
        match self.kind {
            StatsKind::Week => {
                let start = self.start_for(today_local(), None);
                Self::week_of(start + Duration::days(7))
            }
            StatsKind::Month => {
                if self.month >= 12 {
                    Self::month(self.year + 1, 1)
                } else {
                    Self::month(self.year, self.month + 1)
                }
            }
            StatsKind::Year => Self::year(self.year + 1),
            other => Self { kind: other, year: self.year, month: self.month, offset: self.offset },
        }
    }

    pub fn label(&self) -> String {
        match self.kind {
            StatsKind::Days7 => if self.offset == 0 { "Last 7 days" } else { "7 days" }.to_string(),
            StatsKind::Days30 => if self.offset == 0 { "Last 30 days" } else { "30 days" }.to_string(),
            StatsKind::Days90 => if self.offset == 0 { "Last 3 months" } else { "3 months" }.to_string(),
            StatsKind::Days180 => if self.offset == 0 { "Last 6 months" } else { "6 months" }.to_string(),
            StatsKind::Days365 => if self.offset == 0 { "Last 12 months" } else { "12 months" }.to_string(),
            StatsKind::AllTime => "All time".to_string(),
            StatsKind::Week => format!("Week {} · {}", self.month, self.year),
            StatsKind::Month => format!("{} {}", month_full_name(self.month), self.year),
            StatsKind::Year => format!("{}", self.year),
        }
    }

    pub fn comparison_name(&self) -> Option<String> {
        match self.kind {
            StatsKind::Days7 => Some("previous 7 days".to_string()),
            StatsKind::Days30 => Some("previous 30 days".to_string()),
            StatsKind::Days90 => Some("previous 3 months".to_string()),
            StatsKind::Days180 => Some("previous 6 months".to_string()),
            StatsKind::Days365 => Some("previous year".to_string()),
            StatsKind::AllTime => None,
            StatsKind::Week => Some("previous week".to_string()),
            StatsKind::Month => Some(month_full_name(self.previous().month).to_string()),
            StatsKind::Year => Some(format!("{}", self.previous().year)),
        }
    }
}

pub fn month_short_name(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

pub fn month_full_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatSong {
    pub id: String,
    pub title: String,
    pub artist_name: String,
    pub thumbnail_url: String,
    pub play_time_ms: i64,
    pub plays: usize,
    pub song: SongItem,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatArtist {
    pub id: Option<String>,
    pub name: String,
    pub thumbnail_url: Option<String>,
    pub play_time_ms: i64,
    pub plays: usize,
    pub top_song: Option<StatSong>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatAlbum {
    pub id: String,
    pub title: String,
    pub artist_name: String,
    pub thumbnail_url: Option<String>,
    pub play_time_ms: i64,
    pub plays: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentPlay {
    pub song: SongItem,
    pub title: String,
    pub artist_name: String,
    pub album_name: Option<String>,
    pub thumbnail_url: String,
    pub played_at_ms: i64,
    pub play_time_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapDay {
    pub date: NaiveDate,
    pub play_time_ms: i64,
    pub plays: usize,
    #[serde(default)]
    pub songs: Vec<StatSong>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatDay {
    pub song: StatSong,
    pub date: NaiveDate,
    pub plays: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningHabits {
    pub active_days: usize,
    pub elapsed_days: usize,
    pub longest_streak: usize,
    pub biggest_day: Option<NaiveDate>,
    pub biggest_day_ms: i64,
    pub longest_session_ms: i64,
    pub longest_session_start: Option<NaiveDateTime>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenreShare {
    pub name: String,
    pub fraction: f32,
    pub play_time_ms: i64,
    pub top_artists: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstScrobble {
    pub song: SongItem,
    pub title: String,
    pub artist_name: String,
    pub thumbnail_url: String,
    pub date: NaiveDate,
    pub days_since: i64,
    pub next_anniversary_in_days: i64,
    pub total_lifetime_plays: usize,
    pub total_lifetime_ms: i64,
    pub next_milestone: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyTotal {
    pub date: NaiveDate,
    pub play_time_ms: i64,
    pub plays: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningStats {
    pub range: StatsRange,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub total_ms: i64,
    pub plays: usize,
    pub song_count: usize,
    pub artist_count: usize,
    pub album_count: usize,
    // top songs up to MAX_SONGS (ordered by play_time_ms desc by default)
    pub top_songs: Vec<StatSong>,
    // top artists up to MAX_ARTISTS (merged by trimmed lowercase name)
    pub top_artists: Vec<StatArtist>,
    // top albums up to MAX_ALBUMS
    pub top_albums: Vec<StatAlbum>,
    // most recent plays in this period (newest first, up to MAX_RECENT)
    pub recent_plays: Vec<RecentPlay>,
    // daily activity heatmap across the period (or last 182 days on AllTime / Year)
    pub heatmap: Vec<HeatmapDay>,
    // full-period daily totals (never capped at 182 days) for velocity chart
    #[serde(default)]
    pub daily_totals: Vec<DailyTotal>,
    // busiest day by play count across the entire period (not just the 182-day heatmap)
    #[serde(default)]
    pub busiest_day_plays: usize,
    #[serde(default)]
    pub busiest_day_plays_date: Option<NaiveDate>,
    // listening time per weekday, Monday first
    pub weekday_ms: [i64; 7],
    // listening time per hour of the day, 0..23
    pub hour_ms: [i64; 24],
    // stream count per hour of the day, 0..23 (for the polar listening clock)
    pub hour_plays: [usize; 24],
    // cumulative running listening time per day (current period vs aligned previous period)
    #[serde(default)]
    pub cumulative_ms: Vec<i64>,
    #[serde(default)]
    pub prev_cumulative_ms: Vec<i64>,
    pub habits: Option<ListeningHabits>,
    // songs never played before this period, best first
    pub new_songs: Vec<StatSong>,
    pub new_song_count: usize,
    pub new_ms: i64,
    pub repeat: Option<RepeatDay>,
    // previous period's metrics for Quick Facts & Music Ratio deltas
    pub previous_total_ms: Option<i64>,
    pub previous_plays: usize,
    pub previous_song_count: usize,
    pub previous_artist_count: usize,
    pub previous_album_count: usize,
    pub previous_avg_plays_per_day: f32,
    pub previous_busiest_day_plays: usize,
    pub previous_is_partial: bool,
    pub first_scrobble: Option<FirstScrobble>,
}

impl ListeningStats {
    pub fn is_empty(&self) -> bool {
        self.plays == 0
    }
}

pub fn artist_key(name: &str) -> String {
    name.trim().to_lowercase()
}

pub fn now_epoch_ms() -> i64 {
    Utc::now().timestamp_millis()
}

// genre shares of artists' listening time, biggest first, carrying top artists per genre
pub fn genre_shares(artists: &[StatArtist], known: &HashMap<String, String>) -> Vec<GenreShare> {
    let mut totals: HashMap<String, (i64, Vec<String>)> = HashMap::new();
    for artist in artists {
        let Some(genre) = known.get(&artist_key(&artist.name)) else {
            continue;
        };
        if genre.trim().is_empty() {
            continue;
        }
        let entry = totals.entry(genre.clone()).or_insert_with(|| (0, Vec::new()));
        entry.0 += artist.play_time_ms.max(0);
        if entry.1.len() < 4 {
            entry.1.push(artist.name.clone());
        }
    }
    let sum: i64 = totals.values().map(|(ms, _)| *ms).sum();
    if sum <= 0 {
        return Vec::new();
    }
    let mut out: Vec<(String, i64, Vec<String>)> = totals
        .into_iter()
        .map(|(k, (ms, names))| (k, ms, names))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.truncate(MAX_GENRES);
    out.into_iter()
        .map(|(name, play_time_ms, top_artists)| GenreShare {
            name,
            fraction: play_time_ms as f32 / sum as f32,
            play_time_ms,
            top_artists,
        })
        .collect()
}

// local wall-clock date/time for a real UTC epoch-millis timestamp
fn to_local_dt(played_at_ms: i64) -> Option<NaiveDateTime> {
    Local.timestamp_millis_opt(played_at_ms).single().map(|dt| dt.naive_local())
}

// effective duration of a play event: use recorded play_time when present, otherwise fall back to song duration or 200s
fn effective_play_ms(ev: &PlayEvent, songs: &HashMap<String, LibrarySong>) -> i64 {
    if ev.play_time > 0 {
        ev.play_time
    } else {
        songs
            .get(&ev.song_id)
            .and_then(|s| s.item.duration)
            .unwrap_or(200)
            .max(0)
            * 1000
    }
}

pub fn first_play_date(events: &[PlayEvent]) -> Option<NaiveDate> {
    events
        .iter()
        .filter_map(|e| to_local_dt(e.played_at).map(|dt| dt.date()))
        .min()
}

pub fn today_local() -> NaiveDate {
    Local::now().date_naive()
}

pub fn available_periods(kind: StatsKind, events: &[PlayEvent], today: NaiveDate) -> HashSet<StatsRange> {
    let mut out = HashSet::new();
    if !matches!(kind, StatsKind::Week | StatsKind::Month | StatsKind::Year) {
        out.insert(StatsRange { kind, year: 0, month: 1, offset: 0 });
        return out;
    }
    for ev in events {
        if let Some(dt) = to_local_dt(ev.played_at) {
            let d = dt.date();
            let range = match kind {
                StatsKind::Week => StatsRange::week_of(d),
                StatsKind::Month => StatsRange::month_of(d),
                StatsKind::Year => StatsRange::year_of(d),
                _ => continue,
            };
            out.insert(range);
        }
    }
    let current = match kind {
        StatsKind::Week => StatsRange::week_of(today),
        StatsKind::Month => StatsRange::month_of(today),
        StatsKind::Year => StatsRange::year_of(today),
        _ => StatsRange::days30(),
    };
    out.insert(current);
    out
}

pub fn compute_stats(
    range: StatsRange,
    events: &[PlayEvent],
    songs: &HashMap<String, LibrarySong>,
    today: NaiveDate,
) -> ListeningStats {
    compute_stats_with_tz(range, events, songs, today, to_local_dt)
}

fn compute_stats_with_tz<F>(
    range: StatsRange,
    events: &[PlayEvent],
    songs: &HashMap<String, LibrarySong>,
    today: NaiveDate,
    to_dt: F,
) -> ListeningStats
where
    F: Fn(i64) -> Option<NaiveDateTime>,
{
    let first_day = events
        .iter()
        .filter_map(|e| to_dt(e.played_at).map(|dt| dt.date()))
        .min();

    let start = range.start_for(today, first_day);
    let end = range.end_exclusive_for(today);
    let span_days = (end - start).num_days().max(1);

    // comparison window (none on AllTime)
    let (prev_start, prev_end, running) = match range.kind {
        StatsKind::AllTime => (start, start, false),
        StatsKind::Week | StatsKind::Month | StatsKind::Year => {
            let prev = range.previous();
            let ps = prev.start_for(today, first_day);
            let is_running = today >= start && today < end;
            let pe = if is_running {
                let elapsed = (today - start).num_days() + 1;
                (ps + Duration::days(elapsed)).min(start)
            } else {
                start
            };
            (ps, pe, is_running)
        }
        _ => (start - Duration::days(span_days), start, false),
    };

    let mut period_events: Vec<(&PlayEvent, NaiveDateTime, i64)> = Vec::new();
    let mut played_before: HashSet<&str> = HashSet::new();
    let mut prev_total_ms: i64 = 0;
    let mut prev_plays: usize = 0;
    let mut prev_songs: HashSet<&str> = HashSet::new();
    let mut prev_artists: HashSet<String> = HashSet::new();
    let mut prev_albums: HashSet<String> = HashSet::new();
    let mut prev_day_ms: HashMap<NaiveDate, i64> = HashMap::new();
    let mut prev_day_plays: HashMap<NaiveDate, usize> = HashMap::new();
    let mut lifetime_plays: usize = 0;
    let mut lifetime_ms: i64 = 0;
    let mut earliest: Option<(&PlayEvent, NaiveDate, i64)> = None;

    for ev in events {
        let Some(dt) = to_dt(ev.played_at) else {
            continue;
        };
        let d = dt.date();
        let ms = effective_play_ms(ev, songs).max(0);
        lifetime_plays += 1;
        lifetime_ms += ms;
        if earliest.as_ref().map(|(e, _, _)| ev.played_at < e.played_at).unwrap_or(true) {
            earliest = Some((ev, d, ms));
        }
        if d < start {
            played_before.insert(ev.song_id.as_str());
        }
        if range.kind != StatsKind::AllTime && d >= prev_start && d < prev_end {
            prev_total_ms += ms;
            prev_plays += 1;
            prev_songs.insert(ev.song_id.as_str());
            *prev_day_ms.entry(d).or_insert(0) += ms;
            *prev_day_plays.entry(d).or_insert(0) += 1;
            if let Some(entry) = songs.get(&ev.song_id) {
                for artist in &entry.item.artists {
                    let k = artist
                        .id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("id:{s}"))
                        .unwrap_or_else(|| artist_key(&artist.name));
                    if !k.is_empty() {
                        prev_artists.insert(k);
                    }
                }
                if let Some(alb) = &entry.item.album {
                    let ak = if !alb.id.trim().is_empty() {
                        alb.id.clone()
                    } else {
                        alb.name.trim().to_lowercase()
                    };
                    if !ak.is_empty() {
                        prev_albums.insert(ak);
                    }
                }
            }
        }
        if d >= start && d < end {
            period_events.push((ev, dt, ms));
        }
    }

    let previous_total_ms = (range.kind != StatsKind::AllTime && prev_total_ms > 0).then_some(prev_total_ms);
    let prev_span_days = ((prev_end - prev_start).num_days()).max(1) as f32;
    let previous_avg_plays_per_day = if prev_plays > 0 { prev_plays as f32 / prev_span_days } else { 0.0 };
    let previous_busiest_day_plays = prev_day_plays.values().copied().max().unwrap_or(0);

    let mut per_song: HashMap<&str, (i64, usize)> = HashMap::new();
    let mut weekday_ms = [0i64; 7];
    let mut hour_ms = [0i64; 24];
    let mut hour_plays = [0usize; 24];
    let mut day_ms: HashMap<NaiveDate, i64> = HashMap::new();
    let mut day_plays: HashMap<NaiveDate, usize> = HashMap::new();
    let mut day_song_stats: HashMap<NaiveDate, HashMap<&str, (i64, usize)>> = HashMap::new();
    let mut total_ms: i64 = 0;

    for (ev, dt, ms) in &period_events {
        total_ms += *ms;
        let acc = per_song.entry(ev.song_id.as_str()).or_insert((0, 0));
        acc.0 += *ms;
        acc.1 += 1;

        let wd = dt.weekday().num_days_from_monday() as usize;
        weekday_ms[wd] += *ms;
        let hr = dt.hour() as usize;
        if hr < 24 {
            hour_ms[hr] += *ms;
            hour_plays[hr] += 1;
        }
        let d = dt.date();
        *day_ms.entry(d).or_insert(0) += *ms;
        *day_plays.entry(d).or_insert(0) += 1;
        let d_acc = day_song_stats
            .entry(d)
            .or_default()
            .entry(ev.song_id.as_str())
            .or_insert((0, 0));
        d_acc.0 += *ms;
        d_acc.1 += 1;
    }

    let mut all_songs: Vec<StatSong> = per_song
        .iter()
        .filter_map(|(id, &(ms, plays))| {
            let entry = songs.get(*id)?;
            let item = &entry.item;
            let artist_name = item.artist_names();
            let artist_name = if artist_name.trim().is_empty() {
                item.album
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "Unknown artist".to_string())
            } else {
                artist_name
            };
            Some(StatSong {
                id: (*id).to_string(),
                title: item.title.clone(),
                artist_name,
                thumbnail_url: item.thumbnail.clone(),
                play_time_ms: ms,
                plays,
                song: item.clone(),
            })
        })
        .collect();

    // default sort: plays desc, then play_time_ms desc
    all_songs.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));

    let song_count = per_song.len();

    // merge artists by trimmed lowercase name
    struct ArtistAcc {
        id: Option<String>,
        name: String,
        thumb: Option<String>,
        ms: i64,
        plays: usize,
        songs: Vec<StatSong>,
    }

    struct AlbumAcc {
        id: String,
        title: String,
        artist_name: String,
        thumb: Option<String>,
        ms: i64,
        plays: usize,
    }

    let mut per_artist: HashMap<String, ArtistAcc> = HashMap::new();
    let mut per_album: HashMap<String, AlbumAcc> = HashMap::new();

    for s in &all_songs {
        let Some(entry) = songs.get(&s.id) else {
            continue;
        };
        if let Some(album) = &entry.item.album {
            let key = if !album.id.trim().is_empty() {
                album.id.clone()
            } else if !album.name.trim().is_empty() {
                album.name.trim().to_lowercase()
            } else {
                String::new()
            };
            if !key.is_empty() {
                let acc = per_album.entry(key.clone()).or_insert_with(|| AlbumAcc {
                    id: key,
                    title: album.name.trim().to_string(),
                    artist_name: s.artist_name.clone(),
                    thumb: None,
                    ms: 0,
                    plays: 0,
                });
                if acc.thumb.is_none() && !s.thumbnail_url.is_empty() {
                    acc.thumb = Some(s.thumbnail_url.clone());
                }
                acc.ms += s.play_time_ms;
                acc.plays += s.plays;
            }
        }
        let mut seen_keys: HashSet<String> = HashSet::new();
        for artist in &entry.item.artists {
            let name = artist.name.trim();
            if name.is_empty() {
                continue;
            }
            // prefer YouTube channel ID so renamed artists (e.g. "Purnachary" / "Poorna Chary") merge cleanly
            let key = artist
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("id:{s}"))
                .unwrap_or_else(|| artist_key(name));
            if !seen_keys.insert(key.clone()) {
                continue;
            }
            let acc = per_artist.entry(key).or_insert_with(|| ArtistAcc {
                id: artist.id.clone(),
                name: name.to_string(),
                thumb: None,
                ms: 0,
                plays: 0,
                songs: Vec::new(),
            });
            if acc.id.is_none() && artist.id.is_some() {
                acc.id = artist.id.clone();
            }
            acc.ms += s.play_time_ms;
            acc.plays += s.plays;
            acc.songs.push(s.clone());
        }
    }

    let artist_count = per_artist.len();
    let album_count = per_album.len();

    let mut top_artists: Vec<StatArtist> = per_artist
        .into_values()
        .map(|mut a| {
            a.songs.sort_by(|x, y| y.plays.cmp(&x.plays).then_with(|| y.play_time_ms.cmp(&x.play_time_ms)));
            let top_song = a.songs.first().cloned();
            let thumb = a.thumb.or_else(|| {
                top_song
                    .as_ref()
                    .map(|s| s.thumbnail_url.clone())
                    .filter(|u| !u.is_empty())
            });
            StatArtist {
                id: a.id,
                name: a.name,
                thumbnail_url: thumb,
                play_time_ms: a.ms,
                plays: a.plays,
                top_song,
            }
        })
        .collect();
    top_artists.sort_by(|a, b| b.play_time_ms.cmp(&a.play_time_ms));

    let mut top_albums: Vec<StatAlbum> = per_album
        .into_values()
        .map(|a| StatAlbum {
            id: a.id,
            title: a.title,
            artist_name: a.artist_name,
            thumbnail_url: a.thumb,
            play_time_ms: a.ms,
            plays: a.plays,
        })
        .collect();
    top_albums.sort_by(|a, b| b.play_time_ms.cmp(&a.play_time_ms).then_with(|| b.plays.cmp(&a.plays)));

    // heatmap: last min(span_days, 182) days ending at min(end-1, today)
    let hm_end = (end - Duration::days(1)).min(today.max(start));
    let hm_span = (hm_end - start).num_days().max(0).min(181);
    let hm_start = hm_end - Duration::days(hm_span);
    let mut heatmap = Vec::with_capacity((hm_span + 1) as usize);
    let mut cur = hm_start;
    while cur <= hm_end {
        let mut d_songs: Vec<StatSong> = day_song_stats
            .get(&cur)
            .map(|m| {
                m.iter()
                    .filter_map(|(id, &(ms, plays))| {
                        let entry = songs.get(*id)?;
                        let item = &entry.item;
                        Some(StatSong {
                            id: (*id).to_string(),
                            title: item.title.clone(),
                            artist_name: item.artist_names(),
                            thumbnail_url: item.thumbnail.clone(),
                            play_time_ms: ms,
                            plays,
                            song: item.clone(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        d_songs.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));
        d_songs.truncate(15);
        heatmap.push(HeatmapDay {
            date: cur,
            play_time_ms: day_ms.get(&cur).copied().unwrap_or(0),
            plays: day_plays.get(&cur).copied().unwrap_or(0),
            songs: d_songs,
        });
        cur += Duration::days(1);
    }

    // recent plays feed (newest first, full history for user-selectable cap)
    period_events.sort_by_key(|(e, _, _)| e.played_at);
    let recent_plays: Vec<RecentPlay> = period_events
        .iter()
        .rev()
        .filter_map(|(ev, _, ms)| {
            let entry = songs.get(&ev.song_id)?;
            let item = &entry.item;
            Some(RecentPlay {
                song: item.clone(),
                title: item.title.clone(),
                artist_name: item.artist_names(),
                album_name: item.album.as_ref().map(|a| a.name.clone()),
                thumbnail_url: item.thumbnail.clone(),
                played_at_ms: ev.played_at,
                play_time_ms: *ms,
            })
        })
        .collect();

    let songs_by_id: HashMap<&str, &StatSong> = all_songs.iter().map(|s| (s.id.as_str(), s)).collect();

    let (habits, repeat) = if period_events.is_empty() {
        (None, None)
    } else {
        let mut day_song_plays: HashMap<NaiveDate, HashMap<&str, usize>> = HashMap::new();
        for (ev, dt, _) in &period_events {
            *day_song_plays
                .entry(dt.date())
                .or_default()
                .entry(ev.song_id.as_str())
                .or_insert(0) += 1;
        }

        let elapsed_days = ((hm_end - start).num_days() + 1).max(1) as usize;
        let mut days_sorted: Vec<NaiveDate> = day_ms.keys().copied().collect();
        days_sorted.sort();
        let mut streak = 0usize;
        let mut best_streak = 0usize;
        let mut prev_day: Option<NaiveDate> = None;
        for d in days_sorted {
            if prev_day.is_some_and(|p| d == p + Duration::days(1)) {
                streak += 1;
            } else {
                streak = 1;
            }
            best_streak = best_streak.max(streak);
            prev_day = Some(d);
        }

        let mut session_ms = 0i64;
        let mut session_start = period_events[0].1;
        let mut longest_ms = 0i64;
        let mut longest_start = session_start;
        for (i, (ev, dt, ms)) in period_events.iter().enumerate() {
            if i > 0 {
                let (prev_ev, _, prev_ms) = period_events[i - 1];
                let gap = ev.played_at - prev_ev.played_at;
                if gap > prev_ms.max(*ms) + SESSION_GAP_MS {
                    session_ms = 0;
                    session_start = *dt;
                }
            }
            session_ms += *ms;
            if session_ms > longest_ms {
                longest_ms = session_ms;
                longest_start = session_start;
            }
        }

        let biggest = day_ms.iter().max_by_key(|(_, &ms)| ms).map(|(&d, &ms)| (d, ms));
        let active_days = day_ms.values().filter(|&&ms| ms > 0).count();

        let habits = ListeningHabits {
            active_days,
            elapsed_days,
            longest_streak: best_streak,
            biggest_day: biggest.map(|(d, _)| d),
            biggest_day_ms: biggest.map(|(_, ms)| ms).unwrap_or(0),
            longest_session_ms: longest_ms,
            longest_session_start: Some(longest_start),
        };

        let mut repeat: Option<RepeatDay> = None;
        for (d, counts) in day_song_plays {
            for (id, count) in counts {
                if count < REPEAT_MIN_PLAYS || count <= repeat.as_ref().map(|r| r.plays).unwrap_or(0) {
                    continue;
                }
                if let Some(song) = songs_by_id.get(id) {
                    repeat = Some(RepeatDay {
                        song: (*song).clone(),
                        date: d,
                        plays: count,
                    });
                }
            }
        }

        (Some(habits), repeat)
    };

    let new_all: Vec<StatSong> = all_songs
        .iter()
        .filter(|s| !played_before.contains(s.id.as_str()))
        .cloned()
        .collect();
    let new_song_count = new_all.len();
    let new_ms: i64 = new_all.iter().map(|s| s.play_time_ms).sum();
    let new_songs: Vec<StatSong> = new_all.into_iter().take(MAX_NEW_SONGS).collect();

    let top_songs = all_songs;

    let first_scrobble = earliest.and_then(|(ev, d, _)| {
        let entry = songs.get(&ev.song_id)?;
        let item = &entry.item;
        let days_since = (today - d).num_days().max(0);
        // compute days until next yearly anniversary of `d`
        let next_ann = {
            let candidate = NaiveDate::from_ymd_opt(today.year(), d.month(), d.day())
                .or_else(|| NaiveDate::from_ymd_opt(today.year(), 2, 28))
                .unwrap_or(today);
            if candidate >= today {
                candidate
            } else {
                NaiveDate::from_ymd_opt(today.year() + 1, d.month(), d.day())
                    .or_else(|| NaiveDate::from_ymd_opt(today.year() + 1, 2, 28))
                    .unwrap_or(today)
            }
        };
        let next_anniversary_in_days = (next_ann - today).num_days().max(0);
        let milestones = [100usize, 250, 500, 1_000, 2_500, 5_000, 10_000, 25_000, 50_000, 100_000];
        let next_milestone = milestones
            .iter()
            .copied()
            .find(|&m| m > lifetime_plays)
            .unwrap_or(((lifetime_plays / 50_000) + 1) * 50_000);
        Some(FirstScrobble {
            song: item.clone(),
            title: item.title.clone(),
            artist_name: item.artist_names(),
            thumbnail_url: item.thumbnail.clone(),
            date: d,
            days_since,
            next_anniversary_in_days,
            total_lifetime_plays: lifetime_plays,
            total_lifetime_ms: lifetime_ms,
            next_milestone,
        })
    });

    // cumulative running listening time series across the period (capped cleanly at 90 points on long ranges)
    let cum_end = (end - Duration::days(1)).min(today.max(start));
    let cum_total_days = ((cum_end - start).num_days() + 1).max(1) as usize;
    let mut cumulative_ms = Vec::with_capacity(cum_total_days);
    let mut prev_cumulative_ms = Vec::with_capacity(cum_total_days);
    let mut run_cur: i64 = 0;
    let mut run_prev: i64 = 0;
    for i in 0..cum_total_days {
        let d = start + Duration::days(i as i64);
        run_cur += day_ms.get(&d).copied().unwrap_or(0);
        cumulative_ms.push(run_cur);
        if range.kind != StatsKind::AllTime {
            let pd = prev_start + Duration::days(i as i64);
            if pd < prev_end {
                run_prev += prev_day_ms.get(&pd).copied().unwrap_or(0);
            }
            prev_cumulative_ms.push(run_prev);
        }
    }

    // full-period daily totals (not capped at 182 days)
    let vel_end = (end - Duration::days(1)).min(today.max(start));
    let vel_days = ((vel_end - start).num_days() + 1).max(1) as usize;
    let mut daily_totals = Vec::with_capacity(vel_days);
    for i in 0..vel_days {
        let d = start + Duration::days(i as i64);
        daily_totals.push(DailyTotal {
            date: d,
            play_time_ms: day_ms.get(&d).copied().unwrap_or(0),
            plays: day_plays.get(&d).copied().unwrap_or(0),
        });
    }
    let (busiest_day_plays_date, busiest_day_plays) = day_plays
        .iter()
        .max_by_key(|(_, &c)| c)
        .map(|(&d, &c)| (Some(d), c))
        .unwrap_or((None, 0));

    ListeningStats {
        range,
        period_start: start,
        period_end: hm_end,
        total_ms,
        plays: period_events.len(),
        song_count,
        artist_count,
        album_count,
        top_songs,
        top_artists,
        top_albums,
        recent_plays,
        heatmap,
        daily_totals,
        busiest_day_plays,
        busiest_day_plays_date,
        weekday_ms,
        hour_ms,
        hour_plays,
        cumulative_ms,
        prev_cumulative_ms,
        habits,
        new_songs,
        new_song_count,
        new_ms,
        repeat,
        previous_total_ms,
        previous_plays: prev_plays,
        previous_song_count: prev_songs.len(),
        previous_artist_count: prev_artists.len(),
        previous_album_count: prev_albums.len(),
        previous_avg_plays_per_day,
        previous_busiest_day_plays,
        previous_is_partial: running,
        first_scrobble,
    }
}

pub fn format_short_duration(ms: i64) -> String {
    let m = (ms / 60_000).max(0);
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

pub fn format_hours_decimal(ms: i64) -> String {
    let tenths = (ms / 360_000).max(0);
    format!("{}.{}", tenths / 10, tenths % 10)
}

pub fn format_relative_time(played_at_ms: i64, now_ms: i64) -> String {
    let diff_s = ((now_ms - played_at_ms) / 1000).max(0);
    if diff_s < 60 {
        "just now".to_string()
    } else if diff_s < 3600 {
        format!("{}m ago", diff_s / 60)
    } else if diff_s < 86_400 {
        format!("{}h ago", diff_s / 3600)
    } else if diff_s < 7 * 86_400 {
        let d = diff_s / 86_400;
        if d == 1 { "yesterday".to_string() } else { format!("{d}d ago") }
    } else if let Some(dt) = to_local_dt(played_at_ms) {
        format!("{} {}", month_short_name(dt.month()), dt.day())
    } else {
        format!("{}d ago", diff_s / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use crate::youtube::models::{AlbumRef, ArtistRef};

    fn make_song(id: &str, title: &str, artist: &str, album: &str) -> LibrarySong {
        LibrarySong {
            id: id.to_string(),
            item: SongItem {
                id: id.to_string(),
                title: title.to_string(),
                artists: vec![ArtistRef {
                    name: artist.to_string(),
                    id: Some(format!("a-{artist}")),
                }],
                album: Some(AlbumRef {
                    name: album.to_string(),
                    id: format!("alb-{album}"),
                }),
                duration: Some(180),
                thumbnail: String::new(),
                explicit: false,
                music_video_type: None,
                source: None,
            },
            liked_at: None,
            last_played_at: None,
            play_count: 1,
            listened_ms: 0,
        }
    }

    fn dt(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        let nd = NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap();
        DateTime::<Utc>::from_naive_utc_and_offset(nd, Utc).timestamp_millis()
    }

    fn utc_dt(ms: i64) -> Option<NaiveDateTime> {
        Utc.timestamp_millis_opt(ms).single().map(|d| d.naive_utc())
    }

    #[test]
    fn aggregates_month_with_extras_and_partial_comparison() {
        let mut songs = HashMap::new();
        songs.insert("s1".into(), make_song("s1", "Track 1", "Alice", "Alb 1"));
        songs.insert("s2".into(), make_song("s2", "Track 2", "  alice ", "Alb 1"));
        songs.insert("s3".into(), make_song("s3", "Track 3", "Bob", "Alb 2"));

        let events = vec![
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 4, 2, 10, 0), play_time: 180_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 4, 20, 10, 0), play_time: 900_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 1, 20, 0), play_time: 180_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 1, 20, 4), play_time: 180_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 1, 20, 8), play_time: 180_000 },
            PlayEvent { song_id: "s2".into(), played_at: dt(2026, 5, 2, 9, 0), play_time: 240_000 },
            PlayEvent { song_id: "s3".into(), played_at: dt(2026, 5, 4, 14, 0), play_time: 300_000 },
        ];

        let today = NaiveDate::from_ymd_opt(2026, 5, 10).unwrap();
        let stats = compute_stats_with_tz(StatsRange::month(2026, 5), &events, &songs, today, utc_dt);

        assert_eq!(stats.plays, 5);
        assert_eq!(stats.song_count, 3);
        assert_eq!(stats.artist_count, 2);
        assert_eq!(stats.album_count, 2);
        assert_eq!(stats.top_albums.len(), 2);
        assert_eq!(stats.top_albums[0].title, "Alb 1");
        assert_eq!(stats.recent_plays.len(), 5);
        assert_eq!(stats.recent_plays[0].song.id, "s3");
        assert_eq!(stats.total_ms, 180_000 * 3 + 240_000 + 300_000);
        assert_eq!(stats.new_song_count, 2);
        assert_eq!(stats.previous_is_partial, true);
        assert_eq!(stats.previous_total_ms, Some(180_000));
        assert_eq!(stats.heatmap.len(), 10);
        assert_eq!(stats.hour_ms[20], 540_000);

        let repeat = stats.repeat.expect("expected repeat day");
        assert_eq!(repeat.song.id, "s1");
        assert_eq!(repeat.plays, 3);

        let habits = stats.habits.expect("expected habits");
        assert_eq!(habits.active_days, 3);
        assert_eq!(habits.longest_streak, 2);
        assert_eq!(habits.longest_session_ms, 540_000);
    }

    #[test]
    fn rolling_7d_and_all_time_work() {
        let mut songs = HashMap::new();
        songs.insert("s1".into(), make_song("s1", "Track 1", "Alice", "Alb 1"));
        let events = vec![
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 1, 10, 0), play_time: 120_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 8, 10, 0), play_time: 240_000 },
        ];
        let today = NaiveDate::from_ymd_opt(2026, 5, 10).unwrap();
        let d7 = compute_stats_with_tz(StatsRange::days7(), &events, &songs, today, utc_dt);
        assert_eq!(d7.plays, 1);
        assert_eq!(d7.previous_total_ms, Some(120_000));

        let all = compute_stats_with_tz(StatsRange::all_time(), &events, &songs, today, utc_dt);
        assert_eq!(all.plays, 2);
        assert_eq!(all.previous_total_ms, None);
    }

    #[test]
    fn rolling_window_steps_prev_and_next() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let cur = StatsRange::days7();
        assert_eq!(cur.start_for(today, None), NaiveDate::from_ymd_opt(2026, 12, 19).unwrap());
        assert_eq!(cur.end_exclusive_for(today), NaiveDate::from_ymd_opt(2026, 12, 26).unwrap());

        let prev = cur.previous();
        assert_eq!(prev.offset, 1);
        assert_eq!(prev.start_for(today, None), NaiveDate::from_ymd_opt(2026, 12, 12).unwrap());
        assert_eq!(prev.end_exclusive_for(today), NaiveDate::from_ymd_opt(2026, 12, 19).unwrap());

        let prev2 = prev.previous();
        assert_eq!(prev2.offset, 2);
        assert_eq!(prev2.start_for(today, None), NaiveDate::from_ymd_opt(2026, 12, 5).unwrap());
        assert_eq!(prev2.end_exclusive_for(today), NaiveDate::from_ymd_opt(2026, 12, 12).unwrap());

        assert_eq!(prev.next(), cur);
        assert_eq!(cur.next(), cur);
    }

    #[test]
    fn computes_genre_shares_weighted_by_play_time() {
        let artists = vec![
            StatArtist { id: None, name: "A".into(), thumbnail_url: None, play_time_ms: 300, plays: 1, top_song: None },
            StatArtist { id: None, name: "B".into(), thumbnail_url: None, play_time_ms: 100, plays: 1, top_song: None },
            StatArtist { id: None, name: "Unknown".into(), thumbnail_url: None, play_time_ms: 500, plays: 1, top_song: None },
        ];
        let mut known = HashMap::new();
        known.insert("a".into(), "Rock".into());
        known.insert("b".into(), "Pop".into());

        let shares = genre_shares(&artists, &known);
        assert_eq!(shares.len(), 2);
        assert_eq!(shares[0].name, "Rock");
        assert!((shares[0].fraction - 0.75).abs() < 1e-4);
        assert_eq!(shares[0].top_artists, vec!["A"]);
    }

    #[test]
    fn calendar_week_navigation_and_aggregation() {
        let mut songs = HashMap::new();
        songs.insert("s1".into(), make_song("s1", "Track 1", "Alice", "Alb 1"));
        // 2026-05-04 is Monday of ISO week 19; 2026-05-10 is Sunday of ISO week 19
        let events = vec![
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 4, 29, 12, 0), play_time: 120_000 }, // week 18
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 4, 10, 0), play_time: 180_000 },  // week 19 Mon
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 5, 10, 22, 0), play_time: 240_000 }, // week 19 Sun
        ];
        let today = NaiveDate::from_ymd_opt(2026, 5, 12).unwrap();
        let w19 = StatsRange::week_of(NaiveDate::from_ymd_opt(2026, 5, 6).unwrap());
        assert_eq!(w19.kind, StatsKind::Week);
        assert_eq!(w19.year, 2026);
        assert_eq!(w19.month, 19);
        assert_eq!(w19.previous(), StatsRange::week(2026, 18));
        assert_eq!(w19.next(), StatsRange::week(2026, 20));
        assert_eq!(w19.comparison_name().as_deref(), Some("previous week"));

        let stats = compute_stats_with_tz(w19, &events, &songs, today, utc_dt);
        assert_eq!(stats.plays, 2);
        assert_eq!(stats.total_ms, 420_000);
        assert_eq!(stats.previous_total_ms, Some(120_000));
        assert_eq!(stats.heatmap.len(), 7);
    }
}
