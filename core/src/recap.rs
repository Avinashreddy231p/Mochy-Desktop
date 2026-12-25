// yearly recap engine inspired by lastfmstats.com's recap (felhag/lastfm-stats-web)
// computes consecutive runs, all-time rank movers, longest break, 7x24 punchcard,
// listening sessions, discoveries, and top track-title words — 100% locally

use crate::library::{LibrarySong, PlayEvent};
use crate::stats::{artist_key, month_full_name, month_short_name, today_local};
use crate::youtube::models::SongItem;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const TOP_COUNT: usize = 5;
const RANK_CHANGES: usize = 5;
const FALLER_POOL: usize = 100;
const SESSION_GAP_MS: i64 = 10 * 60_000;
const MAX_WORDS: usize = 24;

// filler words excluded from the year-in-words section
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "you", "your", "from", "have",
    "are", "was", "were", "not", "but", "all", "can", "had", "her", "him", "his",
    "she", "our", "out", "into", "over", "just", "like", "what", "when", "who",
    "why", "how", "will", "would", "could", "should", "about", "more", "some",
    "than", "then", "them", "they", "been", "feat", "feat.", "ft.", "ft", "remix",
    "mix", "edit", "version", "ver", "live", "demo", "radio", "extended", "original",
    "remaster", "remastered", "deluxe", "bonus", "track", "song", "audio", "video",
    "official", "lyric", "lyrics", "music", "prod", "slowed", "reverb", "sped",
    "instrumental", "acoustic", "session", "part", "intro", "outro", "interlude",
    "main", "title", "from", "movie", "theme", "ost", "bgm", "full", "single",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapItem {
    pub name: String,
    pub sub: Option<String>,
    pub id: Option<String>,
    pub thumbnail_url: Option<String>,
    pub count: usize,
    pub play_time_ms: i64,
    pub song: Option<SongItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapRun {
    pub name: String,
    pub sub: Option<String>,
    pub count: usize,
    pub date: NaiveDate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapRankChange {
    pub name: String,
    pub rank: usize,
    pub previous_rank: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapSession {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub count: usize,
    pub duration_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapWord {
    pub word: String,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecapStreak {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub length: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YearRecap {
    pub year: i32,
    pub available_years: Vec<i32>,
    pub ongoing: bool,
    pub total_plays: usize,
    pub total_ms: i64,
    pub previous_total_plays: usize,
    pub previous_to_date: usize,
    pub days_in_year: usize,
    pub days_elapsed: usize,
    pub days_listened: usize,
    pub unique_artists: usize,
    pub unique_albums: usize,
    pub unique_tracks: usize,
    pub top_artists: Vec<RecapItem>,
    pub top_albums: Vec<RecapItem>,
    pub top_tracks: Vec<RecapItem>,
    pub top_artist_track: Option<RecapItem>,
    pub climbers: Vec<RecapRankChange>,
    pub fallers: Vec<RecapRankChange>,
    pub new_artists_count: usize,
    pub top_new_artists: Vec<RecapItem>,
    pub months: [usize; 12],
    pub busiest_month: usize,
    pub busiest_day: Option<(NaiveDate, usize)>,
    pub top_hour: usize,
    pub top_weekday: usize,
    pub longest_streak: Option<RecapStreak>,
    pub longest_break: Option<RecapStreak>,
    pub first_play: Option<RecapItem>,
    pub first_play_date: Option<NaiveDate>,
    // Monday-first weekday (0..7) * 24 + hour (0..24)
    pub week_hours: Vec<usize>,
    pub sessions_count: usize,
    pub average_session: f32,
    pub longest_session: Option<RecapSession>,
    pub artist_run: Option<RecapRun>,
    pub album_run: Option<RecapRun>,
    pub track_run: Option<RecapRun>,
    pub words: Vec<RecapWord>,
}

impl YearRecap {
    pub fn is_empty(&self) -> bool {
        self.total_plays == 0
    }

    pub fn listener_type(&self) -> &'static str {
        match self.top_hour {
            5..=10 => "Early bird",
            11..=16 => "Daytime listener",
            17..=21 => "Evening listener",
            _ => "Night owl",
        }
    }

    pub fn busiest_month_name(&self) -> &'static str {
        month_full_name((self.busiest_month + 1) as u32)
    }

    pub fn top_weekday_name(&self) -> &'static str {
        match self.top_weekday {
            0 => "Monday",
            1 => "Tuesday",
            2 => "Wednesday",
            3 => "Thursday",
            4 => "Friday",
            5 => "Saturday",
            _ => "Sunday",
        }
    }

    pub fn diff_percent(&self) -> Option<f32> {
        let base = if self.ongoing {
            self.previous_to_date
        } else {
            self.previous_total_plays
        };
        if base == 0 {
            return None;
        }
        Some(((self.total_plays as f32 - base as f32) / base as f32) * 100.0)
    }
}

fn to_local_dt(played_at_ms: i64) -> Option<NaiveDateTime> {
    Local.timestamp_millis_opt(played_at_ms).single().map(|dt| dt.naive_local())
}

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

pub fn recap_years(events: &[PlayEvent]) -> Vec<i32> {
    recap_years_with_tz(events, to_local_dt)
}

fn recap_years_with_tz<F>(events: &[PlayEvent], to_dt: F) -> Vec<i32>
where
    F: Fn(i64) -> Option<NaiveDateTime>,
{
    let mut years = HashSet::new();
    for ev in events {
        if let Some(dt) = to_dt(ev.played_at) {
            years.insert(dt.year());
        }
    }
    let mut out: Vec<i32> = years.into_iter().collect();
    out.sort_by(|a, b| b.cmp(a));
    out
}

pub fn build_recap(
    year: i32,
    events: &[PlayEvent],
    songs: &HashMap<String, LibrarySong>,
) -> YearRecap {
    build_recap_with_tz(year, events, songs, today_local(), to_local_dt)
}

fn build_recap_with_tz<F>(
    year: i32,
    events: &[PlayEvent],
    songs: &HashMap<String, LibrarySong>,
    today: NaiveDate,
    to_dt: F,
) -> YearRecap
where
    F: Fn(i64) -> Option<NaiveDateTime>,
{
    let available_years = recap_years_with_tz(events, &to_dt);
    let jan1 = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
    let next_jan1 = NaiveDate::from_ymd_opt(year + 1, 1, 1).unwrap();
    let days_in_year = (next_jan1 - jan1).num_days().max(365) as usize;

    let mut per_day = vec![0usize; days_in_year];
    let mut prev_per_day = vec![0usize; days_in_year];
    let mut months = [0usize; 12];
    let mut hours = [0usize; 24];
    let mut weekdays = [0usize; 7];
    let mut week_hours = vec![0usize; 7 * 24];

    // sorted chronologically for accurate run & session tracking
    let mut dated: Vec<(&PlayEvent, NaiveDateTime, i64)> = events
        .iter()
        .filter_map(|e| {
            let dt = to_dt(e.played_at)?;
            let ms = effective_play_ms(e, songs).max(0);
            Some((e, dt, ms))
        })
        .collect();
    dated.sort_by_key(|(e, _, _)| e.played_at);

    // artist counts before this year (key -> (display_name, count))
    let mut before_artists: HashMap<String, (String, usize)> = HashMap::new();
    let mut year_artists: HashMap<String, (String, Option<String>, Option<String>, usize, i64)> =
        HashMap::new();
    let mut year_albums: HashMap<String, (String, String, Option<String>, usize, i64)> =
        HashMap::new();
    let mut year_tracks: HashMap<String, RecapItem> = HashMap::new();

    let mut total_plays = 0usize;
    let mut total_ms = 0i64;
    let mut previous_total_plays = 0usize;
    let mut first_play: Option<RecapItem> = None;
    let mut first_play_date: Option<NaiveDate> = None;

    // run trackers
    let mut cur_art: Option<(String, usize, NaiveDate)> = None;
    let mut best_art: Option<RecapRun> = None;
    let mut cur_alb: Option<(String, String, String, usize, NaiveDate)> = None;
    let mut best_alb: Option<RecapRun> = None;
    let mut cur_trk: Option<(String, String, String, usize, NaiveDate)> = None;
    let mut best_trk: Option<RecapRun> = None;

    // session tracker
    let mut sessions_count = 0usize;
    let mut cur_session: Option<(NaiveDateTime, NaiveDateTime, usize, i64, i64, i64)> = None;
    let mut longest_session: Option<RecapSession> = None;

    for (ev, dt, ms) in &dated {
        let y = dt.year();
        let song_opt = songs.get(&ev.song_id).map(|s| &s.item);
        let artist_name = song_opt
            .and_then(|s| s.artists.first())
            .map(|a| a.name.trim().to_string())
            .filter(|n| !n.is_empty());
        let artist_id = song_opt.and_then(|s| s.artists.first()).and_then(|a| a.id.clone());

        if y < year {
            if let Some(name) = &artist_name {
                let key = artist_key(name);
                let entry = before_artists.entry(key).or_insert_with(|| (name.clone(), 0));
                entry.1 += 1;
            }
            if y == year - 1 {
                previous_total_plays += 1;
                let md = NaiveDate::from_ymd_opt(year, dt.month(), dt.day())
                    .unwrap_or_else(|| NaiveDate::from_ymd_opt(year, 3, 1).unwrap());
                let idx = (md - jan1).num_days().clamp(0, days_in_year as i64 - 1) as usize;
                prev_per_day[idx] += 1;
            }
            continue;
        }
        if y > year {
            continue;
        }

        let d = dt.date();
        let idx = (d - jan1).num_days().clamp(0, days_in_year as i64 - 1) as usize;
        per_day[idx] += 1;
        months[(dt.month() - 1) as usize] += 1;
        let hr = dt.hour() as usize;
        let wd = dt.weekday().num_days_from_monday() as usize;
        hours[hr] += 1;
        weekdays[wd] += 1;
        week_hours[wd * 24 + hr] += 1;
        total_plays += 1;
        total_ms += *ms;

        if first_play.is_none() {
            if let Some(song) = song_opt {
                first_play = Some(RecapItem {
                    name: song.title.clone(),
                    sub: Some(song.artist_names()),
                    id: Some(song.id.clone()),
                    thumbnail_url: (!song.thumbnail.is_empty()).then(|| song.thumbnail.clone()),
                    count: 1,
                    play_time_ms: *ms,
                    song: Some(song.clone()),
                });
                first_play_date = Some(d);
            }
        }

        if let Some(name) = &artist_name {
            let key = artist_key(name);
            let thumb = song_opt.map(|s| s.thumbnail.clone()).filter(|t| !t.is_empty());
            let e = year_artists
                .entry(key.clone())
                .or_insert_with(|| (name.clone(), artist_id.clone(), thumb.clone(), 0, 0));
            if e.1.is_none() && artist_id.is_some() {
                e.1 = artist_id.clone();
            }
            if e.2.is_none() && thumb.is_some() {
                e.2 = thumb;
            }
            e.3 += 1;
            e.4 += *ms;

            // artist consecutive run
            match &mut cur_art {
                Some((k, cnt, start)) if k == &key => {
                    *cnt += 1;
                    if *cnt > 1 && *cnt > best_art.as_ref().map(|r| r.count).unwrap_or(0) {
                        best_art = Some(RecapRun {
                            name: name.clone(),
                            sub: None,
                            count: *cnt,
                            date: *start,
                        });
                    }
                }
                _ => {
                    cur_art = Some((key, 1, d));
                }
            }
        } else {
            cur_art = None;
        }

        if let Some(song) = song_opt {
            // album tracking & run
            if let Some(alb) = &song.album {
                let akey = if !alb.id.trim().is_empty() {
                    alb.id.clone()
                } else {
                    alb.name.trim().to_lowercase()
                };
                if !akey.is_empty() {
                    let aname = song.artist_names();
                    let thumb = (!song.thumbnail.is_empty()).then(|| song.thumbnail.clone());
                    let e = year_albums
                        .entry(akey.clone())
                        .or_insert_with(|| (alb.name.trim().to_string(), aname.clone(), thumb.clone(), 0, 0));
                    if e.2.is_none() && thumb.is_some() {
                        e.2 = thumb;
                    }
                    e.3 += 1;
                    e.4 += *ms;

                    match &mut cur_alb {
                        Some((k, _, _, cnt, start)) if k == &akey => {
                            *cnt += 1;
                            if *cnt > 1 && *cnt > best_alb.as_ref().map(|r| r.count).unwrap_or(0) {
                                best_alb = Some(RecapRun {
                                    name: alb.name.trim().to_string(),
                                    sub: Some(aname.clone()),
                                    count: *cnt,
                                    date: *start,
                                });
                            }
                        }
                        _ => {
                            cur_alb = Some((akey, alb.name.trim().to_string(), aname, 1, d));
                        }
                    }
                }
            } else {
                cur_alb = None;
            }

            // track tracking & run
            let entry = year_tracks.entry(song.id.clone()).or_insert_with(|| RecapItem {
                name: song.title.clone(),
                sub: Some(song.artist_names()),
                id: Some(song.id.clone()),
                thumbnail_url: (!song.thumbnail.is_empty()).then(|| song.thumbnail.clone()),
                count: 0,
                play_time_ms: 0,
                song: Some(song.clone()),
            });
            entry.count += 1;
            entry.play_time_ms += *ms;

            match &mut cur_trk {
                Some((k, _, _, cnt, start)) if k == &song.id => {
                    *cnt += 1;
                    if *cnt > 1 && *cnt > best_trk.as_ref().map(|r| r.count).unwrap_or(0) {
                        best_trk = Some(RecapRun {
                            name: song.title.clone(),
                            sub: Some(song.artist_names()),
                            count: *cnt,
                            date: *start,
                        });
                    }
                }
                _ => {
                    cur_trk = Some((song.id.clone(), song.title.clone(), song.artist_names(), 1, d));
                }
            }
        }

        // session tracking
        match &mut cur_session {
            Some((start, end, cnt, dur, last_ts, last_ms))
                if ev.played_at - *last_ts <= (*last_ms).max(*ms) + SESSION_GAP_MS =>
            {
                *end = *dt;
                *cnt += 1;
                *dur += *ms;
                *last_ts = ev.played_at;
                *last_ms = *ms;
            }
            _ => {
                if let Some((start, end, cnt, dur, _, _)) = cur_session.take() {
                    if longest_session.as_ref().map(|l| cnt > l.count).unwrap_or(true) {
                        longest_session = Some(RecapSession { start, end, count: cnt, duration_ms: dur });
                    }
                }
                sessions_count += 1;
                cur_session = Some((*dt, *dt, 1, *ms, ev.played_at, *ms));
            }
        }
    }

    if let Some((start, end, cnt, dur, _, _)) = cur_session.take() {
        if longest_session.as_ref().map(|l| cnt > l.count).unwrap_or(true) {
            longest_session = Some(RecapSession { start, end, count: cnt, duration_ms: dur });
        }
    }

    // top artists, albums, tracks
    let mut artist_items: Vec<(String, RecapItem)> = year_artists
        .iter()
        .map(|(key, (name, id, thumb, count, ms))| {
            (
                key.clone(),
                RecapItem {
                    name: name.clone(),
                    sub: None,
                    id: id.clone(),
                    thumbnail_url: thumb.clone(),
                    count: *count,
                    play_time_ms: *ms,
                    song: None,
                },
            )
        })
        .collect();
    artist_items.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| b.1.play_time_ms.cmp(&a.1.play_time_ms)));

    let top_artists: Vec<RecapItem> = artist_items.iter().take(TOP_COUNT).map(|(_, i)| i.clone()).collect();
    let new_artist_items: Vec<RecapItem> = artist_items
        .iter()
        .filter(|(k, _)| !before_artists.contains_key(k))
        .map(|(_, i)| i.clone())
        .collect();
    let new_artists_count = new_artist_items.len();
    let top_new_artists: Vec<RecapItem> = new_artist_items.into_iter().take(TOP_COUNT).collect();

    let mut album_items: Vec<RecapItem> = year_albums
        .into_values()
        .map(|(title, artist, thumb, count, ms)| RecapItem {
            name: title,
            sub: Some(artist),
            id: None,
            thumbnail_url: thumb,
            count,
            play_time_ms: ms,
            song: None,
        })
        .collect();
    album_items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));
    let unique_albums = album_items.len();
    let top_albums: Vec<RecapItem> = album_items.into_iter().take(TOP_COUNT).collect();

    let mut track_items: Vec<RecapItem> = year_tracks.into_values().collect();
    track_items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));
    let unique_tracks = track_items.len();
    let top_artist_track = top_artists.first().and_then(|top_a| {
        let tk = artist_key(&top_a.name);
        track_items
            .iter()
            .find(|t| t.sub.as_deref().map(artist_key).is_some_and(|s| s.contains(&tk)))
            .cloned()
    });
    let top_tracks: Vec<RecapItem> = track_items.iter().take(TOP_COUNT).cloned().collect();

    // all-time rank changes (climbers & fallers)
    let (climbers, fallers) = compute_rank_changes(&before_artists, &year_artists);

    // streaks, breaks, busiest day
    let mut days_listened = 0usize;
    let mut busiest_day: Option<(NaiveDate, usize)> = None;
    let mut longest_streak: Option<RecapStreak> = None;
    let mut longest_break: Option<RecapStreak> = None;
    let mut run = 0usize;
    let mut last_listened: Option<usize> = None;
    for (i, &c) in per_day.iter().enumerate() {
        if c == 0 {
            run = 0;
            continue;
        }
        days_listened += 1;
        run += 1;
        let d = jan1 + Duration::days(i as i64);
        if busiest_day.map(|(_, bc)| c > bc).unwrap_or(true) {
            busiest_day = Some((d, c));
        }
        if longest_streak.as_ref().map(|s| run > s.length).unwrap_or(true) {
            longest_streak = Some(RecapStreak {
                start: jan1 + Duration::days((i + 1 - run) as i64),
                end: d,
                length: run,
            });
        }
        if let Some(prev) = last_listened {
            let gap = i - prev - 1;
            if gap > 0 && longest_break.as_ref().map(|b| gap > b.length).unwrap_or(true) {
                longest_break = Some(RecapStreak {
                    start: jan1 + Duration::days((prev + 1) as i64),
                    end: jan1 + Duration::days((i - 1) as i64),
                    length: gap,
                });
            }
        }
        last_listened = Some(i);
    }

    let ongoing = today.year() == year;
    let days_elapsed = if ongoing {
        ((today - jan1).num_days() + 1).clamp(1, days_in_year as i64) as usize
    } else {
        days_in_year
    };
    let previous_to_date = if ongoing {
        prev_per_day.iter().take(days_elapsed).sum()
    } else {
        previous_total_plays
    };

    let busiest_month = months
        .iter()
        .enumerate()
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let top_hour = hours
        .iter()
        .enumerate()
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let top_weekday = weekdays
        .iter()
        .enumerate()
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i)
        .unwrap_or(0);

    let average_session = if sessions_count > 0 {
        total_plays as f32 / sessions_count as f32
    } else {
        0.0
    };

    let words = extract_words(&track_items);

    YearRecap {
        year,
        available_years,
        ongoing,
        total_plays,
        total_ms,
        previous_total_plays,
        previous_to_date,
        days_in_year,
        days_elapsed,
        days_listened,
        unique_artists: artist_items.len(),
        unique_albums,
        unique_tracks,
        top_artists,
        top_albums,
        top_tracks,
        top_artist_track,
        climbers,
        fallers,
        new_artists_count,
        top_new_artists,
        months,
        busiest_month,
        busiest_day,
        top_hour,
        top_weekday,
        longest_streak,
        longest_break,
        first_play,
        first_play_date,
        week_hours,
        sessions_count,
        average_session,
        longest_session,
        artist_run: best_art,
        album_run: best_alb,
        track_run: best_trk,
        words,
    }
}

fn compute_rank_changes(
    before: &HashMap<String, (String, usize)>,
    during: &HashMap<String, (String, Option<String>, Option<String>, usize, i64)>,
) -> (Vec<RecapRankChange>, Vec<RecapRankChange>) {
    if before.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut prev_list: Vec<(&String, usize)> = before.iter().map(|(k, (_, c))| (k, *c)).collect();
    prev_list.sort_by(|a, b| b.1.cmp(&a.1));
    let prev_rank: HashMap<&String, usize> = prev_list
        .iter()
        .enumerate()
        .map(|(i, (k, _))| (*k, i + 1))
        .collect();

    let mut after: HashMap<String, (String, usize)> = before.clone();
    for (k, (name, _, _, c, _)) in during {
        let e = after.entry(k.clone()).or_insert_with(|| (name.clone(), 0));
        e.1 += *c;
    }
    let mut after_list: Vec<(&String, &String, usize)> =
        after.iter().map(|(k, (n, c))| (k, n, *c)).collect();
    after_list.sort_by(|a, b| b.2.cmp(&a.2));

    let mut climbers = Vec::new();
    let mut fallers = Vec::new();
    for (i, (k, name, _)) in after_list.iter().enumerate() {
        let Some(&pr) = prev_rank.get(*k) else {
            continue;
        };
        let rank = i + 1;
        if rank < pr && during.get(*k).map(|x| x.3).unwrap_or(0) >= 3 {
            climbers.push(RecapRankChange {
                name: (*name).clone(),
                rank,
                previous_rank: pr,
            });
        } else if rank > pr && pr <= FALLER_POOL {
            fallers.push(RecapRankChange {
                name: (*name).clone(),
                rank,
                previous_rank: pr,
            });
        }
    }

    climbers.sort_by(|a, b| {
        (b.previous_rank as isize - b.rank as isize)
            .cmp(&(a.previous_rank as isize - a.rank as isize))
    });
    climbers.truncate(RANK_CHANGES);

    fallers.sort_by(|a, b| {
        (b.rank as isize - b.previous_rank as isize)
            .cmp(&(a.rank as isize - a.previous_rank as isize))
    });
    fallers.truncate(RANK_CHANGES);

    (climbers, fallers)
}

fn extract_words(tracks: &[RecapItem]) -> Vec<RecapWord> {
    let stop: HashSet<&str> = STOP_WORDS.iter().copied().collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for t in tracks {
        let mut seen = HashSet::new();
        for raw in t.name.split(|c: char| !c.is_alphanumeric() && c != '\'') {
            let w = raw.trim_matches('\'').to_lowercase();
            if w.chars().count() < 3 || stop.contains(w.as_str()) {
                continue;
            }
            if w.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if seen.insert(w.clone()) {
                *counts.entry(w).or_insert(0) += 1;
            }
        }
    }
    let mut out: Vec<RecapWord> = counts
        .into_iter()
        .filter(|(_, c)| *c >= 2)
        .map(|(word, count)| RecapWord { word, count })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));
    out.truncate(MAX_WORDS);
    out
}

pub fn format_short_date(d: NaiveDate) -> String {
    format!("{} {}", month_short_name(d.month()), d.day())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube::models::{AlbumRef, ArtistRef};
    use chrono::{DateTime, Utc};

    fn make_song(id: &str, title: &str, artist: &str, album: &str) -> LibrarySong {
        LibrarySong {
            id: id.to_string(),
            item: SongItem {
                id: id.to_string(),
                title: title.to_string(),
                artists: vec![ArtistRef { name: artist.to_string(), id: Some(format!("a-{artist}")) }],
                album: Some(AlbumRef { name: album.to_string(), id: format!("alb-{album}") }),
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
    fn computes_runs_break_words_and_sessions() {
        let mut songs = HashMap::new();
        songs.insert("s1".into(), make_song("s1", "Midnight Love", "Alice", "Night"));
        songs.insert("s2".into(), make_song("s2", "Summer Love", "Bob", "Day"));

        let events = vec![
            // 2025 baseline for rank changes
            PlayEvent { song_id: "s2".into(), played_at: dt(2025, 6, 1, 10, 0), play_time: 180_000 },
            PlayEvent { song_id: "s2".into(), played_at: dt(2025, 6, 2, 10, 0), play_time: 180_000 },
            // 2026: s1 played 3 times in a row on Jan 1
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 1, 1, 22, 0), play_time: 180_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 1, 1, 22, 4), play_time: 180_000 },
            PlayEvent { song_id: "s1".into(), played_at: dt(2026, 1, 1, 22, 8), play_time: 180_000 },
            // 5-day gap: Jan 2..Jan 6 silent, Jan 7 play
            PlayEvent { song_id: "s2".into(), played_at: dt(2026, 1, 7, 22, 0), play_time: 180_000 },
        ];

        let today = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let recap = build_recap_with_tz(2026, &events, &songs, today, utc_dt);

        assert_eq!(recap.total_plays, 4);
        assert_eq!(recap.new_artists_count, 1);
        assert_eq!(recap.sessions_count, 2);
        assert_eq!(recap.longest_session.as_ref().unwrap().count, 3);
        assert_eq!(recap.track_run.as_ref().unwrap().count, 3);
        assert_eq!(recap.artist_run.as_ref().unwrap().count, 3);
        assert_eq!(recap.album_run.as_ref().unwrap().count, 3);
        assert_eq!(recap.longest_break.as_ref().unwrap().length, 5);
        assert_eq!(recap.words[0].word, "love");
        assert_eq!(recap.words[0].count, 2);
        assert_eq!(recap.listener_type(), "Night owl");
        assert_eq!(recap.week_hours.len(), 168);
    }
}
