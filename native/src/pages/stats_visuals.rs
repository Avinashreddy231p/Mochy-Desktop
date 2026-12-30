// Last.fm Listening Report visuals: Quick Facts, Music by Decade (segmented bars),
// 24-wedge Polar Listening Clock, and 3-ring Concentric Music Ratio

use crate::gfx::{Color, Rect, Scene};
use crate::pages::stats::{StatsAction, StatsTab};
use crate::pages::Covers;
use crate::theme::{bold, font, SURFACE_HOVER};
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, Curve, El, Ui};
use crate::widgets::hover;
use mochy_core::stats::{format_short_duration, month_short_name, ListeningStats, NaiveDate, StatSong};
use std::collections::HashMap;

const CARD_BG: Color = Color::hex(0x0F0F0F);
const CARD_BORDER: Color = Color::hex(0x1E1E1E);
const TRACK_DARK: Color = Color::hex(0x1A1D20);
const INK: Color = Color::WHITE;
const INK_2: Color = Color::hex(0xB8B8B8);
const INK_3: Color = Color::hex(0x787878);
const UP_COLOR: Color = Color::hex(0x88FF76);
const DOWN_COLOR: Color = Color::hex(0xF87171);

// Music by Decade mint palette
const DECADE_PEAK: Color = Color::hex(0x6EE7C8);
const DECADE_REST: Color = Color::hex(0x2F6658);

// Polar Listening Clock blue palette
const CLOCK_BLUE_HI: Color = Color::hex(0x3B82F6);
const CLOCK_BLUE_LO: Color = Color::hex(0x93C5FD);

// Music Ratio concentric rings palette
const RING_TRACKS: Color = Color::hex(0x4B9BFF);
const RING_ALBUMS: Color = Color::hex(0x5EE0B6);
const RING_ARTISTS: Color = Color::hex(0xC58BFF);

fn section_header<'a>(title: &'static str) -> El<'a> {
    col()
        .w_full()
        .gap(6.0)
        .pad(4.0, 0.0, 10.0, 0.0)
        .child(text(title, bold(12.5, INK).lines(1)))
        .child(div().w_full().h(1.0).bg(Color::hex(0x282828)))
}

// --- 1. QUICK FACTS ---

pub fn quick_facts<'a>(s: &ListeningStats) -> El<'a> {
    let elapsed = s.habits.as_ref().map(|h| h.elapsed_days).unwrap_or(1).max(1) as f32;
    let avg_plays = s.plays as f32 / elapsed;
    let prev_name = s.range.comparison_name();

    // Avg plays/day delta
    let avg_delta = (s.previous_avg_plays_per_day > 0.0).then(|| {
        let pct = ((avg_plays - s.previous_avg_plays_per_day) / s.previous_avg_plays_per_day * 100.0)
            .round() as i64;
        (pct, format!("vs. {:.0}", s.previous_avg_plays_per_day))
    });

    // Most active day plays
    let (best_day_plays, best_day_lbl) = busiest_day_plays(s);
    let day_delta = (s.previous_busiest_day_plays > 0).then(|| {
        let diff = best_day_plays as i64 - s.previous_busiest_day_plays as i64;
        (diff, format!("vs. {}", s.previous_busiest_day_plays))
    });

    // New discoveries share (replaces duplicate Listening time card!)
    let new_share = if s.total_ms > 0 {
        (s.new_ms as f32 / s.total_ms as f32 * 100.0).round() as i32
    } else {
        0
    };

    let fact_card = |label: &'static str,
                     big: String,
                     unit: String,
                     delta_pct: Option<(String, bool)>,
                     vs: Option<String>|
     -> El<'a> {
        let mut num_row = row()
            .align_end()
            .gap(8.0)
            .child(text(big, bold(34.0, INK).lines(1)))
            .child(text(unit, bold(12.5, INK_2).lines(1)).pad(0.0, 0.0, 6.0, 0.0));
        if let Some((txt, up)) = delta_pct {
            num_row = num_row.child(
                text(txt, bold(12.5, if up { UP_COLOR } else { DOWN_COLOR }).lines(1))
                    .pad(0.0, 0.0, 6.0, 0.0),
            );
        }
        let mut c = col()
            .grow(1.0)
            .min_w(0.0)
            .radius(14.0)
            .bg(CARD_BG)
            .stroke(1.0, CARD_BORDER)
            .pad(16.0, 18.0, 16.0, 18.0)
            .gap(6.0)
            .child(text(label, font(12.0, INK_2).lines(1)))
            .child(num_row);
        if let Some(v) = vs {
            let full = match &prev_name {
                Some(pn) if label != "New discoveries" => format!("{v} ({pn})"),
                _ => v,
            };
            c = c.child(text(full, font(11.5, INK_3).lines(1)));
        }
        c
    };

    col()
        .w_full()
        .pad(0.0, 0.0, 14.0, 0.0)
        .child(section_header("QUICK FACTS"))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(fact_card(
                    "Average plays",
                    format!("{:.0}", avg_plays),
                    "/DAY".to_string(),
                    avg_delta.as_ref().map(|(p, _)| {
                        (
                            if *p >= 0 { format!("↑ {p}%") } else { format!("↓ {}%", -p) },
                            *p >= 0,
                        )
                    }),
                    avg_delta.map(|(_, v)| v),
                ))
                .child(fact_card(
                    "Plays in most active day",
                    format!("{best_day_plays}"),
                    best_day_lbl,
                    day_delta.as_ref().map(|(d, _)| {
                        (
                            if *d >= 0 { format!("↑ {d}") } else { format!("↓ {}", -d) },
                            *d >= 0,
                        )
                    }),
                    day_delta.map(|(_, v)| v),
                ))
                .child(fact_card(
                    "New discoveries",
                    format!("{}", s.new_song_count),
                    format!("SONGS · {new_share}%"),
                    None,
                    Some("First time played in this period".to_string()),
                )),
        )
}

fn busiest_day_plays(s: &ListeningStats) -> (usize, String) {
    if s.busiest_day_plays > 0 {
        let lbl = s.busiest_day_plays_date.map(short_date_upper).unwrap_or_default();
        return (s.busiest_day_plays, lbl);
    }
    let best = s.heatmap.iter().max_by_key(|d| d.plays);
    match best {
        Some(d) if d.plays > 0 => (d.plays, short_date_upper(d.date)),
        _ => (0, String::new()),
    }
}

fn short_date_upper(d: NaiveDate) -> String {
    let s = d.to_string();
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        let m: u32 = parts[1].parse().unwrap_or(1);
        let day: u32 = parts[2].parse().unwrap_or(1);
        format!("{day} {}", month_short_name(m).to_uppercase())
    } else {
        s
    }
}

// --- 2. MUSIC BY DECADE (segmented horizontal bars, interactive hover + click to expand tracks) ---

pub fn music_by_decade<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    s: &ListeningStats,
    known_years: &HashMap<String, i32>,
    loading_more: bool,
    selected_decade: &mut Option<usize>,
    anim_start: f32,
) -> (El<'a>, Option<StatsAction>) {
    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.55);
    const LABELS: [&str; 8] = [
        "Pre-1960", "1960s", "1970s", "1980s", "1990s", "2000s", "2010s", "2020s",
    ];
    let mut act = None;
    let mut counts = [0usize; 8];
    let mut bucket_songs: [Vec<(&StatSong, i32)>; 8] = Default::default();
    let mut matched = 0usize;
    let total_songs = s.top_songs.len().min(40);
    for song in s.top_songs.iter().take(40) {
        if let Some(&yr) = known_years.get(&song.id) {
            let idx = if yr < 1960 {
                0
            } else if yr >= 2020 {
                7
            } else {
                ((yr - 1960) / 10 + 1) as usize
            };
            let idx = idx.min(7);
            counts[idx] += song.plays;
            bucket_songs[idx].push((song, yr));
            matched += 1;
        }
    }
    let total_counted: usize = counts.iter().sum();
    let max_c = counts.iter().copied().max().unwrap_or(0);
    let peak = counts
        .iter()
        .enumerate()
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i)
        .unwrap_or(0);

    // detect which decade row is currently hovered / clicked
    let mut hovered_dec: Option<usize> = None;
    for i in 0..8usize {
        let rid = id_at("stats-dec-row", i);
        if ui.hovered(rid) {
            hovered_dec = Some(i);
        }
        if ui.clicked(rid) && counts[i] > 0 {
            if *selected_decade == Some(i) {
                *selected_decade = None;
            } else {
                *selected_decade = Some(i);
            }
        }
    }

    let mut body = col().w_full().gap(6.0);
    for (i, label) in LABELS.iter().enumerate() {
        let rid = id_at("stats-dec-row", i);
        let c = counts[i];
        let frac = if max_c > 0 { (c as f32 / max_c as f32) * grow } else { 0.0 };
        let is_peak = c > 0 && i == peak;
        let is_hov = hovered_dec == Some(i);
        let is_sel = *selected_decade == Some(i);
        let bar_color = if is_hov || is_sel {
            INK
        } else if is_peak {
            DECADE_PEAK
        } else {
            DECADE_REST
        };
        let count_lbl = if c > 0 {
            format!("{c}")
        } else {
            "—".to_string()
        };

        body = body.child(
            row()
                .id(rid)
                .w_full()
                .h(24.0)
                .align_center()
                .gap(10.0)
                .radius(6.0)
                .bg(Color::TRANSPARENT.lerp(*SURFACE_HOVER, if is_sel { 0.45 } else if is_hov { 0.3 } else { 0.0 }))
                .pad(0.0, 6.0, 0.0, 6.0)
                .child(
                    text(
                        *label,
                        font(11.5, if is_hov || is_sel || is_peak { INK } else { INK_3 }).lines(1),
                    )
                    .w(60.0)
                    .no_shrink(),
                )
                .child(
                    paint(move |p, rect| {
                        p.scene.fill(rect, 2.0, TRACK_DARK);
                        if frac <= 0.0 {
                            return;
                        }
                        let seg_w = 3.5_f32;
                        let seg_gap = 2.0_f32;
                        let step = seg_w + seg_gap;
                        let fill_w = rect.w * frac;
                        let mut x = rect.x + 2.0;
                        while x + seg_w <= rect.x + fill_w {
                            p.scene.fill(
                                Rect::new(x, rect.y + 2.0, seg_w, (rect.h - 4.0).max(2.0)),
                                1.0,
                                bar_color,
                            );
                            x += step;
                        }
                    })
                    .grow(1.0)
                    .min_w(0.0)
                    .h(18.0),
                )
                .child(
                    text(
                        count_lbl,
                        font(11.0, if is_hov || is_sel || is_peak { DECADE_PEAK } else { INK_3 }).lines(1),
                    )
                    .w(38.0)
                    .no_shrink(),
                ),
        );
    }

    // expanded clickable song list when a decade is selected
    let mut expanded_el: Option<El<'a>> = None;
    if let Some(sel) = *selected_decade {
        let songs = &bucket_songs[sel];
        if !songs.is_empty() {
            let mut list = col()
                .w_full()
                .gap(4.0)
                .pad(10.0, 0.0, 0.0, 0.0)
                .child(div().w_full().h(1.0).bg(Color::hex(0x242424)))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .align_center()
                        .pad(6.0, 4.0, 2.0, 4.0)
                        .child(text(format!("{} tracks ({})", LABELS[sel], songs.len()), bold(12.0, DECADE_PEAK)))
                        .child(text("Click a song to play", font(10.5, INK_3))),
                );
            for (k, (song, yr)) in songs.iter().take(12).enumerate() {
                let sid = id_at("stats-dec-song", sel * 100 + k);
                if ui.clicked(sid) {
                    act = Some(StatsAction::PlaySong(song.song.clone()));
                }
                let lit = hover(ui, sid);
                let thumb = (!song.thumbnail_url.is_empty())
                    .then(|| covers.get(&song.thumbnail_url, 32.0, 32.0))
                    .flatten();
                list = list.child(
                    row()
                        .id(sid)
                        .w_full()
                        .align_center()
                        .gap(10.0)
                        .radius(8.0)
                        .bg(Color::TRANSPARENT.lerp(*SURFACE_HOVER, lit * 0.4))
                        .pad(4.0, 8.0, 4.0, 6.0)
                        .child(match thumb {
                            Some(img) => image(img).size(32.0, 32.0).radius(6.0).no_shrink(),
                            None => div().size(32.0, 32.0).radius(6.0).bg(TRACK_DARK).no_shrink(),
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(song.title.clone(), bold(12.5, INK).lines(1)))
                                .child(text(format!("{} · {yr}", song.artist_name), font(10.5, INK_3).lines(1))),
                        )
                        .child(text(
                            format!("{} · {}×", format_short_duration(song.play_time_ms), song.plays),
                            font(10.5, INK_2).lines(1),
                        )),
                );
            }
            expanded_el = Some(list);
        }
    }

    let hint = if let Some(i) = hovered_dec {
        let c = counts[i];
        let pct = if total_counted > 0 {
            (c as f32 / total_counted as f32 * 100.0).round() as i32
        } else {
            0
        };
        if c > 0 {
            format!("{} · {c} play{} ({pct}%) — click to view tracks", LABELS[i], if c == 1 { "" } else { "s" })
        } else {
            format!("{} · 0 plays", LABELS[i])
        }
    } else if loading_more {
        format!("Loading release years… ({matched}/{total_songs} tracks)")
    } else if matched == 0 {
        "Looking up track release years…".to_string()
    } else {
        format!("Click a decade to open its tracks · {matched}/{total_songs} matched")
    };

    let mut inner = col()
        .w_full()
        .min_h(222.0)
        .radius(16.0)
        .bg(CARD_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(16.0, 18.0, 14.0, 18.0)
        .gap(10.0)
        .clip()
        .child(body)
        .child(
            div()
                .w_full()
                .h(16.0)
                .clip()
                .child(
                    text(
                        hint,
                        font(10.5, if hovered_dec.is_some() || selected_decade.is_some() { DECADE_PEAK } else { INK_3 }).lines(1),
                    )
                    .w_full(),
                ),
        );
    if let Some(el) = expanded_el {
        inner = inner.child(el);
    }

    let out = col()
        .w_full()
        .child(section_header("MUSIC BY DECADE"))
        .child(inner);
    (out, act)
}

// --- 3. POLAR 24-WEDGE LISTENING CLOCK ---

pub fn polar_listening_clock<'a>(ui: &mut Ui, s: &ListeningStats, anim_start: f32) -> El<'a> {
    let chart_id = id("stats-polar-clock");
    let plays = s.hour_plays;
    let max_p = plays.iter().copied().max().unwrap_or(0).max(1) as f32;
    let best_hr = plays
        .iter()
        .enumerate()
        .max_by_key(|(_, &v)| v)
        .map(|(i, _)| i)
        .unwrap_or(0);

    let hovered_hr = if ui.hovered(chart_id) {
        ui.rect(chart_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            let cx = r.x + r.w * 0.5;
            let cy = r.y + r.h * 0.5;
            let dx = px - cx;
            let dy = py - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let outer = r.w.min(r.h) * 0.47;
            let inner = outer * 0.36;
            if dist < inner || dist > outer {
                return None;
            }
            // angle from 12 o'clock clockwise
            let mut ang = dy.atan2(dx).to_degrees() + 90.0;
            if ang < 0.0 {
                ang += 360.0;
            }
            Some(((ang / 15.0).floor() as usize).min(23))
        })
    } else {
        None
    };

    let shown_hr = hovered_hr.unwrap_or(best_hr);
    let shown_plays = plays[shown_hr];
    let shown_ms = s.hour_ms[shown_hr];

    // smooth animated grow-in and per-hour hover lift
    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.58);
    let mut wedge_anim = [0.0_f32; 24];
    for hr in 0..24usize {
        let target = if hovered_hr == Some(hr) { 1.0 } else { 0.0 };
        wedge_anim[hr] = ui.anim(id_at("stats-polar-w", hr), target, 0.18, Curve::Ios);
    }

    let clock = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.5;
        let outer = rect.w.min(rect.h) * 0.47;
        let inner = outer * 0.36;

        // smooth dark ring background
        draw_ring_annulus(scene, cx, cy, inner, outer, TRACK_DARK);

        // 24 solid radial wedges (no dotted seams!) with smooth grow + hover lift
        for hr in 0..24usize {
            let start_deg = -90.0 + hr as f32 * 15.0 + 0.85;
            let sweep_deg = 13.3;
            let frac = (plays[hr] as f32 / max_p) * grow;
            let lift = wedge_anim[hr];
            if frac > 0.001 {
                let r_end = inner + (outer - inner) * frac.sqrt().clamp(0.12, 1.0) + lift * 3.0;
                let base_col = CLOCK_BLUE_LO.lerp(CLOCK_BLUE_HI, frac);
                let col = base_col.lerp(INK, lift * 0.72);
                draw_wedge(scene, cx, cy, inner + 1.0, r_end.min(outer + 3.0), start_deg, sweep_deg, col);
            }
            // solid hairline separator spoke between hours (0.75px step -> seamless line)
            let sep_rad = (-90.0 + hr as f32 * 15.0).to_radians();
            let steps = ((outer - inner) / 0.75).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let r = inner + (outer - inner) * (k as f32 / steps as f32);
                scene.fill(
                    Rect::new(cx + sep_rad.cos() * r - 0.7, cy + sep_rad.sin() * r - 0.7, 1.4, 1.4),
                    0.7,
                    Color::hex(0x0B0C0E),
                );
            }
        }

        // inner circle + cardinal labels 00 / 06 / 12 / 18
        scene.fill(
            Rect::new(cx - inner, cy - inner, inner * 2.0, inner * 2.0),
            inner,
            CARD_BG,
        );
        let lbl_style = font(10.5, INK_2);
        let cardinals = [
            ("00", 0.0, -inner * 0.62),
            ("06", inner * 0.62, 0.0),
            ("12", 0.0, inner * 0.62),
            ("18", -inner * 0.62, 0.0),
        ];
        for (lbl, ox, oy) in cardinals {
            let (tw, th) = p.text.measure(lbl, &lbl_style);
            scene.text(p.text, lbl, cx + ox - tw * 0.5, cy + oy - th * 0.5, &lbl_style);
        }
    })
    .id(chart_id)
    .size(188.0, 188.0)
    .no_shrink();

    // fixed-width right column so hovering NEVER shifts or resizes the card
    let side = col()
        .w(156.0)
        .no_shrink()
        .gap(14.0)
        .child(
            col()
                .gap(2.0)
                .child(text(
                    if hovered_hr.is_some() { "Selected hour" } else { "Busiest hour" },
                    font(12.0, INK_2).lines(1),
                ))
                .child(text(clock_hour_label(shown_hr), bold(24.0, INK).lines(1))),
        )
        .child(
            col()
                .gap(2.0)
                .child(text("Plays in hour", font(12.0, INK_2).lines(1)))
                .child(text(
                    format!("{shown_plays} · {}", format_short_duration(shown_ms)),
                    bold(17.0, CLOCK_BLUE_LO).lines(1),
                )),
        )
        .child(text(
            "Hover any wedge to inspect",
            font(10.5, INK_3).lines(1),
        ));

    col()
        .w_full()
        .child(section_header("LISTENING CLOCK"))
        .child(
            row()
                .w_full()
                .h(224.0)
                .radius(16.0)
                .bg(CARD_BG)
                .stroke(1.0, CARD_BORDER)
                .pad(16.0, 20.0, 16.0, 20.0)
                .gap(22.0)
                .align_center()
                .child(clock)
                .child(side),
        )
}

fn draw_ring_annulus(scene: &mut Scene, cx: f32, cy: f32, r_in: f32, r_out: f32, color: Color) {
    let mid = (r_in + r_out) * 0.5;
    let thick = r_out - r_in;
    let steps = 140usize;
    for i in 0..steps {
        let rad = (i as f32 / steps as f32 * 360.0).to_radians();
        scene.fill(
            Rect::new(cx + rad.cos() * mid - thick * 0.5, cy + rad.sin() * mid - thick * 0.5, thick, thick),
            thick * 0.5,
            color,
        );
    }
}

fn draw_wedge(
    scene: &mut Scene,
    cx: f32,
    cy: f32,
    r_in: f32,
    r_out: f32,
    start_deg: f32,
    sweep_deg: f32,
    color: Color,
) {
    // high-density fan fill: 1px radial step & 10 angular samples -> completely solid, zero dotted lines
    let r_steps = ((r_out - r_in) / 1.1).ceil().max(1.0) as usize;
    let a_steps = 10usize;
    for rk in 0..=r_steps {
        let r = r_in + (r_out - r_in) * (rk as f32 / r_steps as f32);
        let dot = (r * sweep_deg.to_radians() / a_steps as f32 * 1.95).max(2.6);
        for ak in 0..=a_steps {
            let deg = start_deg + sweep_deg * (ak as f32 / a_steps as f32);
            let rad = deg.to_radians();
            scene.fill(
                Rect::new(cx + rad.cos() * r - dot * 0.5, cy + rad.sin() * r - dot * 0.5, dot, dot),
                dot * 0.4,
                color,
            );
        }
    }
}

// --- 4. MUSIC RATIO (3 concentric interactive activity rings) ---

pub fn music_ratio<'a>(ui: &mut Ui, s: &ListeningStats, anim_start: f32) -> (El<'a>, Option<StatsAction>) {
    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.62);
    let mut act = None;
    let ring_id = id("stats-ratio-rings");
    let prev_name = s.range.comparison_name();
    // scale rings proportionally to the TRUE ratio between Tracks, Albums & Artists
    // so every ring shows an open track & distinct arc length (never 3 full closed circles)
    let sum_all = (s.song_count + s.album_count + s.artist_count).max(1) as f32;
    let max_one = s.song_count.max(s.album_count).max(s.artist_count).max(1) as f32;
    let f_tracks = ((s.song_count as f32 / max_one) * 0.78).clamp(0.08, 0.85);
    let f_albums = ((s.album_count as f32 / max_one) * 0.78).clamp(0.08, 0.85);
    let f_artists = ((s.artist_count as f32 / max_one) * 0.78).clamp(0.08, 0.85);
    let share_pcts = [
        (s.song_count as f32 / sum_all * 100.0).round() as i32,
        (s.album_count as f32 / sum_all * 100.0).round() as i32,
        (s.artist_count as f32 / sum_all * 100.0).round() as i32,
    ];

    let stroke = 17.0_f32;
    let gap = 5.0_f32;

    // hover detection on the 3 concentric rings
    let mut hovered_ring: Option<usize> = if ui.hovered(ring_id) {
        ui.rect(ring_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            let cx = r.x + r.w * 0.5;
            let cy = r.y + r.h * 0.5;
            let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let r0 = r.w.min(r.h) * 0.5 - stroke * 0.5;
            let r1 = r0 - stroke - gap;
            let r2 = r1 - stroke - gap;
            if (dist - r0).abs() <= stroke * 0.6 {
                Some(0)
            } else if (dist - r1).abs() <= stroke * 0.6 {
                Some(1)
            } else if (dist - r2).abs() <= stroke * 0.6 {
                Some(2)
            } else {
                None
            }
        })
    } else {
        None
    };

    // also detect hover/click on right-side stat rows
    let row_ids = [id("stats-ratio-0"), id("stats-ratio-1"), id("stats-ratio-2")];
    let tabs = [StatsTab::Tracks, StatsTab::Albums, StatsTab::Artists];
    for (i, &rid) in row_ids.iter().enumerate() {
        if ui.hovered(rid) {
            hovered_ring = Some(i);
        }
        if ui.clicked(rid) {
            act = Some(StatsAction::SwitchTab(tabs[i]));
        }
    }
    if ui.clicked(ring_id) {
        if let Some(i) = hovered_ring {
            act = Some(StatsAction::SwitchTab(tabs[i]));
        }
    }

    let rings_canvas = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.5;
        let r0 = rect.w.min(rect.h) * 0.5 - stroke * 0.5;
        let r1 = r0 - stroke - gap;
        let r2 = r1 - stroke - gap;

        let specs = [
            (r0, f_tracks, RING_TRACKS),
            (r1, f_albums, RING_ALBUMS),
            (r2, f_artists, RING_ARTISTS),
        ];

        for (i, (r, frac, color)) in specs.into_iter().enumerate() {
            let dimmed = hovered_ring.is_some() && hovered_ring != Some(i);
            let ring_color = if dimmed { color.with_alpha(0.32) } else { color };
            let bg_steps = 120usize;
            for k in 0..bg_steps {
                let rad = (k as f32 / bg_steps as f32 * 360.0).to_radians();
                scene.fill(
                    Rect::new(cx + rad.cos() * r - stroke * 0.5, cy + rad.sin() * r - stroke * 0.5, stroke, stroke),
                    stroke * 0.5,
                    TRACK_DARK,
                );
            }
            let sweep = frac * 359.0 * grow;
            let steps = (sweep / 2.2).ceil().max(2.0) as usize;
            for k in 0..=steps {
                let deg = -90.0 + sweep * (k as f32 / steps as f32);
                let rad = deg.to_radians();
                scene.fill(
                    Rect::new(cx + rad.cos() * r - stroke * 0.5, cy + rad.sin() * r - stroke * 0.5, stroke, stroke),
                    stroke * 0.5,
                    ring_color,
                );
            }
        }
    })
    .id(ring_id)
    .size(182.0, 182.0)
    .no_shrink();

    // place crisp built-in icons right inside the 12 o'clock start caps of each ring (matching the reference!)
    let icon_sz = 11.0_f32;
    let ring_cx = 91.0_f32;
    let ring_icon = |name: &'static str, top_offset: f32| -> El<'a> {
        icon(name, icon_sz, Color::hex(0x0B0C0E))
            .absolute(Some(top_offset - icon_sz * 0.5), None, None, Some(ring_cx - icon_sz * 0.5))
    };
    let rings = div()
        .size(182.0, 182.0)
        .no_shrink()
        .child(rings_canvas)
        .child(ring_icon("music", stroke * 0.5))
        .child(ring_icon("album", stroke * 1.5 + gap))
        .child(ring_icon("artist", stroke * 2.5 + gap * 2.0));

    let stat_row = |ui: &mut Ui, idx: usize, label: &'static str, cur: usize, prev: usize, color: Color| -> El<'a> {
        let rid = row_ids[idx];
        let is_hov = hovered_ring == Some(idx);
        let lit = hover(ui, rid);
        let mut c = col()
            .id(rid)
            .radius(10.0)
            .bg(Color::TRANSPARENT.lerp(*SURFACE_HOVER, if is_hov { 0.35 } else { lit * 0.25 }))
            .pad(6.0, 12.0, 6.0, 10.0)
            .gap(1.0)
            .child(
                row()
                    .align_center()
                    .gap(6.0)
                    .child(div().size(8.0, 8.0).radius(999.0).bg(color))
                    .child(text(format!("{label} · {}%", share_pcts[idx]), font(12.0, if is_hov { INK } else { INK_2 }))),
            )
            .child(text(format!("{cur}"), bold(22.0, if is_hov { color } else { INK }).lines(1)));
        if prev > 0 {
            let pct = ((cur as f32 - prev as f32) / prev as f32 * 100.0).round() as i32;
            let sign = if pct >= 0 { "+" } else { "" };
            let txt = match &prev_name {
                Some(pn) => format!("vs. {prev} ({sign}{pct}% · {pn})"),
                None => format!("vs. {prev} ({sign}{pct}%)"),
            };
            c = c.child(text(txt, font(11.0, if is_hov { INK_2 } else { INK_3 }).lines(1)));
        } else {
            c = c.child(text("Click to open leaderboard", font(10.5, INK_3).lines(1)));
        }
        c
    };

    let rows_col = col()
        .grow(1.0)
        .min_w(0.0)
        .clip()
        .gap(6.0)
        .child(stat_row(ui, 0, "Tracks", s.song_count, s.previous_song_count, RING_TRACKS))
        .child(stat_row(ui, 1, "Albums", s.album_count, s.previous_album_count, RING_ALBUMS))
        .child(stat_row(ui, 2, "Artists", s.artist_count, s.previous_artist_count, RING_ARTISTS));

    let el = col()
        .w_full()
        .child(section_header("MUSIC RATIO"))
        .child(
            row()
                .w_full()
                .radius(16.0)
                .bg(CARD_BG)
                .stroke(1.0, CARD_BORDER)
                .pad(18.0, 22.0, 18.0, 22.0)
                .gap(28.0)
                .align_center()
                .child(rings)
                .child(rows_col),
        );

    (el, act)
}

fn clock_hour_label(h: usize) -> String {
    let (h12, s) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{h12}:00{s}")
}

// --- 5. ANNIVERSARIES (Since first scrobble / play) ---

pub fn anniversaries_card<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    s: &ListeningStats,
) -> Option<(El<'a>, Option<StatsAction>)> {
    let first = s.first_scrobble.as_ref()?;
    let mut act = None;
    let first_id = id("stats-first-play");
    if ui.clicked(first_id) {
        act = Some(StatsAction::PlaySong(first.song.clone()));
    }
    let lit = hover(ui, first_id);
    let thumb = (!first.thumbnail_url.is_empty())
        .then(|| covers.get(&first.thumbnail_url, 56.0, 56.0))
        .flatten();

    let age_label = {
        let y = first.days_since / 365;
        let rem = first.days_since % 365;
        let m = rem / 30;
        let d = rem % 30;
        if y > 0 {
            format!("{y}y {m}m {d}d")
        } else if m > 0 {
            format!("{m}m {d}d")
        } else {
            format!("{d}d")
        }
    };

    let birthday_line = if first.next_anniversary_in_days == 0 && first.days_since > 0 {
        "Happy listening anniversary today!".to_string()
    } else if first.next_anniversary_in_days == 1 {
        "Next anniversary tomorrow".to_string()
    } else {
        format!("Next anniversary in {} days", first.next_anniversary_in_days)
    };

    let full_date = {
        let raw = first.date.to_string();
        let parts: Vec<&str> = raw.split('-').collect();
        if parts.len() == 3 {
            let m: u32 = parts[1].parse().unwrap_or(1);
            let d: u32 = parts[2].parse().unwrap_or(1);
            format!("{} {d}, {}", month_short_name(m), parts[0])
        } else {
            raw
        }
    };

    let milestone_frac =
        (first.total_lifetime_plays as f32 / first.next_milestone.max(1) as f32).clamp(0.02, 1.0);
    let to_go = first.next_milestone.saturating_sub(first.total_lifetime_plays);

    let first_tile = row()
        .id(first_id)
        .grow(1.0)
        .min_w(0.0)
        .align_center()
        .gap(12.0)
        .radius(12.0)
        .bg(Color::hex(0x161616).lerp(*SURFACE_HOVER, lit * 0.4))
        .pad(12.0, 14.0, 12.0, 14.0)
        .child(match thumb {
            Some(img) => image(img).size(56.0, 56.0).radius(10.0).no_shrink(),
            None => div().size(56.0, 56.0).radius(10.0).bg(TRACK_DARK).no_shrink(),
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("FIRST PLAY", bold(10.5, UP_COLOR).lines(1)))
                .child(text(first.title.clone(), bold(14.5, INK).lines(1)))
                .child(text(
                    format!("{} · {full_date}", first.artist_name),
                    font(11.5, INK_3).lines(1),
                )),
        );

    let age_tile = col()
        .w(210.0)
        .no_shrink()
        .radius(12.0)
        .bg(Color::hex(0x161616))
        .pad(12.0, 16.0, 12.0, 16.0)
        .gap(3.0)
        .child(text("TIME SINCE FIRST PLAY", font(10.5, INK_3).lines(1)))
        .child(text(age_label, bold(24.0, INK).lines(1)))
        .child(text(birthday_line, font(11.0, UP_COLOR).lines(1)));

    let milestone_tile = col()
        .grow(1.0)
        .min_w(0.0)
        .radius(12.0)
        .bg(Color::hex(0x161616))
        .pad(12.0, 16.0, 12.0, 16.0)
        .gap(5.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text("LIFETIME MILESTONE", font(10.5, INK_3).lines(1)))
                .child(text(
                    format!(
                        "{} / {}",
                        first.total_lifetime_plays, first.next_milestone
                    ),
                    bold(11.0, INK_2).lines(1),
                )),
        )
        .child(
            paint(move |p, rect| {
                p.scene.fill(rect, rect.h * 0.5, TRACK_DARK);
                p.scene.fill(
                    Rect::new(rect.x, rect.y, (rect.w * milestone_frac).max(4.0), rect.h),
                    rect.h * 0.5,
                    UP_COLOR,
                );
            })
            .w_full()
            .h(6.0),
        )
        .child(text(
            format!(
                "{} total · {to_go} plays to {}",
                format_short_duration(first.total_lifetime_ms),
                first.next_milestone
            ),
            font(11.0, INK_3).lines(1),
        ));

    let el = col()
        .w_full()
        .pad(14.0, 0.0, 0.0, 0.0)
        .child(section_header("ANNIVERSARIES · SINCE FIRST PLAY"))
        .child(
            row()
                .w_full()
                .radius(16.0)
                .bg(CARD_BG)
                .stroke(1.0, CARD_BORDER)
                .pad(12.0, 12.0, 12.0, 12.0)
                .gap(12.0)
                .align_center()
                .child(first_tile)
                .child(age_tile)
                .child(milestone_tile),
        );

    Some((el, act))
}

// --- 6. CUMULATIVE GROWTH CURVE (current vs. previous period) ---

pub fn cumulative_growth_curve<'a>(ui: &mut Ui, s: &ListeningStats, anim_start: f32) -> Option<El<'a>> {
    if s.cumulative_ms.len() < 2 {
        return None;
    }
    let chart_id = id("stats-cum-curve");
    // downsample gently when spanning many months so drawing stays razor-fast
    let downsample = |src: &[i64], max_pts: usize| -> Vec<i64> {
        if src.len() <= max_pts {
            return src.to_vec();
        }
        (0..max_pts)
            .map(|i| {
                let idx = (i * (src.len() - 1)) / (max_pts - 1);
                src[idx]
            })
            .collect()
    };
    let cur_pts = downsample(&s.cumulative_ms, 90);
    let prev_pts = downsample(&s.prev_cumulative_ms, 90);
    let has_prev = prev_pts.len() == cur_pts.len() && prev_pts.iter().any(|&v| v > 0);
    let max_cur = cur_pts.iter().copied().max().unwrap_or(0);
    let max_prev = if has_prev { prev_pts.iter().copied().max().unwrap_or(0) } else { 0 };
    let max_v = max_cur.max(max_prev).max(60_000) as f32;

    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.65);
    let count = cur_pts.len();

    let hovered_idx = if ui.hovered(chart_id) {
        ui.rect(chart_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) || count < 2 {
                return None;
            }
            let t = ((px - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
            Some((t * (count - 1) as f32).round() as usize)
        })
    } else {
        None
    };
    let shown_idx = hovered_idx.unwrap_or(count - 1);
    let shown_cur = cur_pts[shown_idx];
    let shown_prev = prev_pts.get(shown_idx).copied().unwrap_or(0);
    let shown_day_num = if s.cumulative_ms.len() > 1 {
        ((shown_idx as f32 / (count - 1) as f32) * (s.cumulative_ms.len() - 1) as f32).round() as usize + 1
    } else {
        1
    };

    let readout = if has_prev {
        format!(
            "Day {shown_day_num} · {} vs. {}",
            format_short_duration(shown_cur),
            format_short_duration(shown_prev)
        )
    } else {
        format!("Day {shown_day_num} · {}", format_short_duration(shown_cur))
    };

    let prev_name = s.range.comparison_name();
    let total_days = s.cumulative_ms.len();
    let cur_draw = cur_pts;
    let prev_draw = prev_pts;

    let canvas = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        if rect.w <= 12.0 || rect.h <= 30.0 || cur_draw.len() < 2 {
            return;
        }
        let top = rect.y + 18.0;
        let bottom = rect.y + rect.h - 22.0;
        let chart_h = (bottom - top).max(1.0);
        let n = cur_draw.len();
        let step = rect.w / (n - 1) as f32;

        // 4 evenly spaced thin solid horizontal gridlines matching the reference
        let grid_col = Color::hex(0x26282B);
        for gi in 0..=4usize {
            let gy = bottom - chart_h * (gi as f32 / 4.0);
            scene.fill(Rect::new(rect.x, gy, rect.w, 1.0), 0.0, grid_col);
        }

        // max & half labels
        let ml = format_short_duration(max_v as i64);
        let hl = format_short_duration((max_v * 0.5) as i64);
        let ms_style = font(10.5, INK_3);
        scene.text(p.text, &ml, rect.x, top - 15.0, &ms_style);
        scene.text(p.text, &hl, rect.x, (top + bottom) * 0.5 - 14.0, &ms_style);

        // Catmull-Rom smooth spline sampled densely at ~1px per step so the area fill has ZERO vertical bar seams
        let eval_y = |vals: &[i64], px: f32| -> f32 {
            let u = ((px - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (u.floor() as usize).min(n - 2);
            let t = u - i as f32;
            let y_of = |idx: isize| -> f32 {
                let ci = idx.clamp(0, n as isize - 1) as usize;
                bottom - (vals[ci] as f32 / max_v) * chart_h * grow
            };
            let p0 = y_of(i as isize - 1);
            let p1 = y_of(i as isize);
            let p2 = y_of(i as isize + 1);
            let p3 = y_of(i as isize + 2);
            let t2 = t * t;
            let t3 = t2 * t;
            let y = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            y.clamp(top, bottom)
        };

        // crisp electric-blue to indigo stroke palette matching the reference
        let line_start = Color::hex(0x389BFF);
        let line_end = Color::hex(0x5E7BFF);

        // previous period subtle dashed reference line
        if has_prev {
            let total_px = rect.w.ceil() as usize;
            for px_i in (0..=total_px).step_by(2) {
                if (px_i / 6) % 2 == 1 {
                    continue;
                }
                let x = rect.x + (px_i as f32).min(rect.w);
                let y = eval_y(&prev_draw, x);
                scene.fill(Rect::new(x - 0.75, y - 0.75, 1.5, 1.5), 0.75, Color::hex(0x5A606A).with_alpha(0.7));
            }
        }

        // pass 1: seamless 1.5px-overlapping translucent area gradient fill under the spline
        let limit_w = (rect.w * grow).max(0.0);
        let total_px = limit_w.ceil() as usize;
        for px_i in 0..=total_px {
            let x = rect.x + (px_i as f32).min(limit_w);
            let y = eval_y(&cur_draw, x);
            let h = (bottom - y).max(0.0);
            if h > 0.5 {
                let u = (x - rect.x) / rect.w.max(1.0);
                let c = line_start.lerp(line_end, u);
                scene.fill(
                    Rect::new(x - 0.25, y, 1.5, h),
                    0.0,
                    crate::gfx::Fill::Linear {
                        from: (x, y),
                        to: (x, bottom),
                        start: c.with_alpha(0.24),
                        end: c.with_alpha(0.04),
                    },
                );
            }
        }

        // pass 2: crisp smooth gradient curve stroke on top
        for px_i in 0..=total_px {
            let x = rect.x + (px_i as f32).min(limit_w);
            let y = eval_y(&cur_draw, x);
            let u = (x - rect.x) / rect.w.max(1.0);
            let c = line_start.lerp(line_end, u);
            scene.fill(Rect::new(x - 1.25, y - 1.25, 2.5, 2.5), 1.25, c);
        }

        // hover crosshair + crisp indicator dots
        let hx = rect.x + shown_idx as f32 * step;
        let hy = eval_y(&cur_draw, hx);
        let hu = (hx - rect.x) / rect.w.max(1.0);
        let hc = line_start.lerp(line_end, hu);
        if hovered_idx.is_some() {
            scene.fill(Rect::new(hx - 0.5, top, 1.0, bottom - top), 0.0, hc.with_alpha(0.32));
        }
        if has_prev {
            let py = eval_y(&prev_draw, hx);
            scene.fill(Rect::new(hx - 3.5, py - 3.5, 7.0, 7.0), 3.5, CARD_BG);
            scene.fill(Rect::new(hx - 2.4, py - 2.4, 4.8, 4.8), 2.4, Color::hex(0x7C8492));
        }
        scene.fill(Rect::new(hx - 7.5, hy - 7.5, 15.0, 15.0), 7.5, hc.with_alpha(0.22));
        scene.fill(Rect::new(hx - 4.8, hy - 4.8, 9.6, 9.6), 4.8, CARD_BG);
        scene.fill(Rect::new(hx - 3.4, hy - 3.4, 6.8, 6.8), 3.4, hc);

        // axis endpoints
        let start_lbl = "Day 1".to_string();
        let end_lbl = format!("Day {total_days}");
        let (ew, _) = p.text.measure(&end_lbl, &ms_style);
        scene.text(p.text, &start_lbl, rect.x, bottom + 6.0, &ms_style);
        scene.text(p.text, &end_lbl, rect.x + rect.w - ew, bottom + 6.0, &ms_style);
    })
    .id(chart_id)
    .w_full()
    .h(168.0);

    let legend = row()
        .gap(14.0)
        .align_center()
        .child(
            row()
                .align_center()
                .gap(6.0)
                .child(div().size(10.0, 3.0).radius(999.0).bg(UP_COLOR))
                .child(text("This period", font(11.0, INK_2).lines(1))),
        )
        .child(if has_prev {
            row()
                .align_center()
                .gap(6.0)
                .child(div().size(10.0, 2.0).bg(Color::hex(0x666666)))
                .child(text(
                    prev_name.unwrap_or_else(|| "Previous".to_string()),
                    font(11.0, INK_3).lines(1),
                ))
        } else {
            div()
        });

    let el = col()
        .w_full()
        .pad(0.0, 0.0, 14.0, 0.0)
        .child(section_header("CUMULATIVE GROWTH"))
        .child(
            col()
                .w_full()
                .radius(16.0)
                .bg(CARD_BG)
                .stroke(1.0, CARD_BORDER)
                .pad(14.0, 20.0, 14.0, 20.0)
                .gap(8.0)
                .clip()
                .child(
                    row()
                        .w_full()
                        .h(18.0)
                        .clip()
                        .justify_between()
                        .align_center()
                        .child(legend)
                        .child(text(readout, font(11.5, if hovered_idx.is_some() { UP_COLOR } else { INK_2 }).lines(1))),
                )
                .child(canvas),
        );
    Some(el)
}
