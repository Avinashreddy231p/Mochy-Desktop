// deep analytics & complex charts screen inside Stats -> Insights
// interactive hover cross-highlighting (zero resize jitter) + click-to-drill-down drawers
// replay rate vs exploration, daypart breakdown, weekday/weekend split, frequency & length histograms,
// artist concentration (Pareto), consistency score, daily velocity, and artist breadth

use crate::gfx::{Color, Fill, Rect, Scene};
use crate::pages::stats::StatsAction;
use crate::theme::{bold, font};
use crate::ui::{col, div, id, id_at, paint, row, text, El, Id, Ui};
use crate::widgets::hover;
use mochy_core::stats::{
    format_hours_decimal, format_short_duration, month_short_name, ListeningStats, NaiveDate,
    StatArtist, StatSong,
};
use std::collections::{HashMap, HashSet};

const CARD_BG: Color = Color::hex(0x0F0F0F);
const CARD_BORDER: Color = Color::hex(0x1E1E1E);
const TILE_BG: Color = Color::hex(0x161616);
const TILE_HOVER: Color = Color::hex(0x1F1F1F);
const TRACK_DARK: Color = Color::hex(0x1D1D1D);
const ACCENT: Color = Color::hex(0x88FF76);
const BLUE: Color = Color::hex(0x4B9BFF);
const MINT: Color = Color::hex(0x5EE0B6);
const PURPLE: Color = Color::hex(0xC58BFF);
const AMBER: Color = Color::hex(0xF5B041);
const INK: Color = Color::WHITE;
const INK_2: Color = Color::hex(0xB8B8B8);
const INK_3: Color = Color::hex(0x787878);

#[derive(Default)]
pub struct InsightsState {
    pub selected_daypart: Option<usize>,
    pub selected_freq_bin: Option<usize>,
    pub selected_len_bin: Option<usize>,
    pub selected_conc_tier: Option<usize>,
    pub selected_breadth: Option<usize>,
    pub selected_velocity_day: Option<NaiveDate>,
}

// --- Shared depth-styled bar chart helpers ---

fn draw_depth_segmented_bar(
    scene: &mut Scene,
    rect: Rect,
    fracs: &[f32],
    colors: &[Color],
    active: Option<usize>,
) {
    let rad = (rect.h * 0.5).min(8.0);
    // recessed outer track with subtle inner rim
    scene.fill(rect, rad, Color::hex(0x141414));
    scene.stroke(rect, rad, 1.0, Color::hex(0x282828));
    let pad = 2.0_f32;
    let inner_x = rect.x + pad;
    let inner_y = rect.y + pad;
    let inner_w = (rect.w - pad * 2.0).max(0.0);
    let inner_h = (rect.h - pad * 2.0).max(2.0);
    let seg_gap = 3.0_f32;
    let mut x = inner_x;
    for (i, (&frac, &base)) in fracs.iter().zip(colors.iter()).enumerate() {
        let w = inner_w * frac.clamp(0.0, 1.0);
        if w <= 2.0 {
            x += w;
            continue;
        }
        let draw_w = (w - if i + 1 < fracs.len() { seg_gap } else { 0.0 }).max(2.0);
        let is_active = active == Some(i);
        let dimmed = active.is_some() && !is_active;
        let seg_r = (inner_h * 0.5).min(6.0);
        let top_c = if dimmed {
            base.with_alpha(0.28)
        } else if is_active {
            base.lerp(INK, 0.22)
        } else {
            base.lerp(INK, 0.1)
        };
        let bot_c = if dimmed {
            base.with_alpha(0.16)
        } else {
            base.lerp(Color::BLACK, 0.28)
        };
        let seg_rect = Rect::new(x, inner_y, draw_w, inner_h);
        if is_active {
            scene.fill(
                Rect::new(x - 1.5, inner_y - 1.5, draw_w + 3.0, inner_h + 3.0),
                seg_r + 1.5,
                base.with_alpha(0.28),
            );
        }
        scene.fill(
            seg_rect,
            seg_r,
            Fill::Linear {
                from: (x, inner_y),
                to: (x, inner_y + inner_h),
                start: top_c,
                end: bot_c,
            },
        );
        // subtle top specular sheen for 3D pill depth
        if !dimmed && draw_w > 8.0 {
            scene.fill(
                Rect::new(x + 2.0, inner_y + 1.0, (draw_w - 4.0).max(2.0), 1.5),
                0.75,
                Color::WHITE.with_alpha(if is_active { 0.42 } else { 0.22 }),
            );
        }
        x += w;
    }
}

fn draw_depth_vertical_bar(
    scene: &mut Scene,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: Color,
    is_active: bool,
    is_selected: bool,
    dimmed: bool,
) {
    if h < 1.5 || w < 1.5 {
        return;
    }
    // clean reference-style pill bar rounded on BOTH top and bottom
    let rad = (w * 0.34).clamp(3.0, 9.0);
    let draw_h = h.max(rad * 1.15);
    let draw_y = (y + h) - draw_h;
    let fill_col = if dimmed {
        color.with_alpha(0.28)
    } else if is_active {
        color.lerp(INK, 0.22)
    } else {
        color
    };
    scene.fill(Rect::new(x, draw_y, w, draw_h), rad, fill_col);
    if is_selected && !is_active {
        scene.fill(Rect::new(x + w * 0.15, y + h + 3.0, w * 0.7, 2.5), 1.25, color);
    }
}

fn section_header<'a>(title: &'static str) -> El<'a> {
    col()
        .w_full()
        .gap(6.0)
        .pad(4.0, 0.0, 10.0, 0.0)
        .child(text(title, bold(12.5, INK).lines(1)))
        .child(div().w_full().h(1.0).bg(Color::hex(0x282828)))
}

fn card<'a>(content: El<'a>) -> El<'a> {
    col()
        .w_full()
        .radius(16.0)
        .bg(CARD_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(18.0, 20.0, 18.0, 20.0)
        .gap(12.0)
        .child(content)
}

fn mini_song_row<'a>(
    ui: &mut Ui,
    rid: Id,
    song: &StatSong,
    right_label: String,
    right_color: Color,
) -> (El<'a>, Option<StatsAction>) {
    let lit = hover(ui, rid);
    let act = if ui.clicked(rid) {
        Some(StatsAction::PlaySong(song.song.clone()))
    } else {
        None
    };
    let el = row()
        .id(rid)
        .w_full()
        .justify_between()
        .align_center()
        .gap(10.0)
        .radius(9.0)
        .bg(TILE_BG.lerp(TILE_HOVER, lit))
        .stroke(1.0, if lit > 0.05 { ACCENT.with_alpha(0.35 * lit) } else { Color::TRANSPARENT })
        .pad(7.0, 11.0, 7.0, 11.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(song.title.clone(), bold(12.0, INK).lines(1)))
                .child(text(song.artist_name.clone(), font(10.5, INK_3).lines(1))),
        )
        .child(text(right_label, bold(11.5, right_color).lines(1)));
    (el, act)
}

fn mini_artist_row<'a>(
    ui: &mut Ui,
    rid: Id,
    artist_name: &str,
    artist_id: Option<&str>,
    right_label: String,
    right_color: Color,
) -> (El<'a>, Option<StatsAction>) {
    let lit = hover(ui, rid);
    let act = if ui.clicked(rid) {
        if let Some(aid) = artist_id {
            if !aid.is_empty() {
                Some(StatsAction::OpenArtist(aid.to_string(), artist_name.to_string()))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    let el = row()
        .id(rid)
        .w_full()
        .justify_between()
        .align_center()
        .gap(10.0)
        .radius(9.0)
        .bg(TILE_BG.lerp(TILE_HOVER, lit))
        .stroke(1.0, if lit > 0.05 { right_color.with_alpha(0.38 * lit) } else { Color::TRANSPARENT })
        .pad(7.0, 11.0, 7.0, 11.0)
        .child(text(artist_name.to_string(), bold(12.0, INK).lines(1)))
        .child(text(right_label, bold(11.5, right_color).lines(1)));
    (el, act)
}

fn drawer_box<'a>(title: String, hint: &'static str, rows: El<'a>) -> El<'a> {
    col()
        .w_full()
        .radius(11.0)
        .bg(Color::hex(0x131313))
        .stroke(1.0, CARD_BORDER)
        .pad(10.0, 10.0, 10.0, 10.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .pad(0.0, 2.0, 2.0, 2.0)
                .child(text(title, bold(11.5, INK_2).lines(1)))
                .child(text(hint, font(10.5, INK_3).lines(1))),
        )
        .child(rows)
}

pub fn view<'a>(
    ui: &mut Ui,
    s: &ListeningStats,
    state: &mut InsightsState,
    wide: bool,
    anim_start: f32,
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let mut root = col().w_full().gap(16.0);

    // 0. Grounded listening portrait
    root = root.child(insights_story(s));

    // 1. Replay Rate & Variety KPIs + Interactive Dual Ratio Bar
    root = root.child(replay_variety_section(ui, s));

    // 2. Daypart Breakdown + Weekend vs Weekday Split (2-col)
    let dp = daypart_card(ui, s, state);
    let wk = weekend_split_card(ui, s);
    if wide {
        root = root.child(
            row()
                .w_full()
                .gap(14.0)
                .align_start()
                .child(div().grow(1.0).min_w(0.0).child(dp))
                .child(div().grow(1.0).min_w(0.0).child(wk)),
        );
    } else {
        root = root.child(dp).child(wk);
    }

    // 3. Play Frequency Distribution Histogram + Artist Concentration (Pareto) (2-col)
    let (hist, h_act) = frequency_histogram(ui, s, state, anim_start);
    if h_act.is_some() {
        action = h_act;
    }
    let (conc, c_act) = concentration_card(ui, s, state);
    if c_act.is_some() {
        action = c_act;
    }
    if wide {
        root = root.child(
            row()
                .w_full()
                .gap(14.0)
                .align_start()
                .child(div().grow(1.0).min_w(0.0).child(hist))
                .child(div().grow(1.0).min_w(0.0).child(conc)),
        );
    } else {
        root = root.child(hist).child(conc);
    }

    // 4. Consistency Score & Track Length Distribution (2-col)
    let consistency = consistency_card(ui, s);
    let (lengths, l_act) = track_length_card(ui, s, state, anim_start);
    if l_act.is_some() {
        action = l_act;
    }
    if wide {
        root = root.child(
            row()
                .w_full()
                .gap(14.0)
                .align_start()
                .child(div().grow(1.0).min_w(0.0).child(consistency))
                .child(div().grow(1.0).min_w(0.0).child(lengths)),
        );
    } else {
        root = root.child(consistency).child(lengths);
    }

    // 5. Daily Listening Velocity (full-width interactive bars + click day for top songs)
    if s.heatmap.len() >= 2 {
        let (vel, v_act) = daily_velocity_card(ui, s, state, anim_start);
        if v_act.is_some() {
            action = v_act;
        }
        root = root.child(vel);
    }

    // 6. One-Hit Wonders vs. Deep Dives (interactive artist breadth + click bucket to inspect)
    let (breadth, b_act) = artist_breadth_card(ui, s, state);
    if b_act.is_some() {
        action = b_act;
    }
    root = root.child(breadth);

    (root, action)
}

// --- 0. Insights Narrative Portrait ---

fn insights_story<'a>(s: &ListeningStats) -> El<'a> {
    let plays = s.plays.max(1) as f32;
    let unique = s.song_count.min(s.plays) as f32;
    let replay_pct = ((plays - unique) / plays * 100.0).clamp(0.0, 100.0).round() as i32;
    let style = if replay_pct >= 55 {
        "replay-driven"
    } else if replay_pct >= 30 {
        "balanced"
    } else {
        "discovery-led"
    };

    let mut ms_parts = [0i64; 4];
    for (hr, &ms) in s.hour_ms.iter().enumerate() {
        let idx = match hr {
            5..=11 => 0,
            12..=16 => 1,
            17..=21 => 2,
            _ => 3,
        };
        ms_parts[idx] += ms;
    }
    let part_names = ["morning", "afternoon", "evening", "late-night"];
    let part = ms_parts
        .iter()
        .enumerate()
        .max_by_key(|(_, &v)| v)
        .map(|(i, _)| part_names[i])
        .unwrap_or("all-day");

    let wd_avg = s.weekday_ms[0..5].iter().sum::<i64>() / 5;
    let we_avg = s.weekday_ms[5..7].iter().sum::<i64>() / 2;
    let cadence = if we_avg > wd_avg {
        "heavier on weekends"
    } else if wd_avg > we_avg {
        "stronger on weekdays"
    } else {
        "steady all week"
    };

    let (active, elapsed, streak) = match &s.habits {
        Some(h) => (h.active_days, h.elapsed_days.max(1), h.longest_streak),
        None => (0, 1, 0),
    };
    let score = (((active as f32 / elapsed as f32).clamp(0.0, 1.0) * 0.7
        + (streak as f32 / elapsed as f32).clamp(0.0, 1.0) * 0.3)
        * 100.0)
        .round() as i32;
    let habit = match score {
        80..=100 => "Daily staple",
        55..=79 => "Steady habit",
        30..=54 => "Casual rhythm",
        _ => "Burst listener",
    };

    let headline = format!("You're a {style} {part} listener, {cadence}.");
    let subline = format!(
        "{replay_pct}% replays  ·  Consistency {score}/100 ({habit})  ·  {active}/{elapsed} active days"
    );

    col()
        .w_full()
        .radius(16.0)
        .bg(CARD_BG)
        .stroke(1.0, ACCENT.with_alpha(0.22))
        .pad(16.0, 20.0, 16.0, 20.0)
        .gap(5.0)
        .child(text("YOUR LISTENING PORTRAIT", bold(10.5, ACCENT).tracking(0.08).lines(1)))
        .child(text(headline, bold(18.0, INK).line_height(1.3)))
        .child(text(subline, font(12.5, INK_2).line_height(1.35)))
}

// --- 1. Replay Rate & Variety ---

fn replay_variety_section<'a>(ui: &mut Ui, s: &ListeningStats) -> El<'a> {
    let plays = s.plays.max(1) as f32;
    let unique = s.song_count.min(s.plays) as f32;
    let repeats = s.plays.saturating_sub(s.song_count);
    let replay_pct = ((plays - unique) / plays * 100.0).clamp(0.0, 100.0);
    let fresh_pct = (100.0 - replay_pct).clamp(0.0, 100.0);
    let avg_plays_per_song = s.plays as f32 / s.song_count.max(1) as f32;
    let avg_song_ms = s.total_ms / s.plays.max(1) as i64;
    let top5_ms: i64 = s.top_artists.iter().take(5).map(|a| a.play_time_ms).sum();
    let top5_pct = if s.total_ms > 0 {
        (top5_ms as f32 / s.total_ms as f32 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let stat_tile = |ui: &mut Ui, tid: Id, label: &'static str, val: String, sub: String, color: Color| -> El<'a> {
        let lit = hover(ui, tid);
        col()
            .id(tid)
            .grow(1.0)
            .min_w(0.0)
            .radius(12.0)
            .bg(TILE_BG.lerp(TILE_HOVER, lit * 0.7))
            .stroke(1.0, if lit > 0.05 { color.with_alpha(0.32 * lit) } else { Color::TRANSPARENT })
            .pad(14.0, 16.0, 14.0, 16.0)
            .gap(4.0)
            .child(text(label, font(11.0, INK_3).lines(1)))
            .child(text(val, bold(26.0, color).lines(1)))
            .child(text(sub, font(11.0, INK_2).lines(1)))
    };

    let bar_id = id("stats-replay-bar");
    let replay_frac = (replay_pct / 100.0).clamp(0.0, 1.0);
    let hovered_side = if ui.hovered(bar_id) {
        ui.rect(bar_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) {
                return None;
            }
            let inner_x = r.x + 2.0;
            let inner_w = (r.w - 4.0).max(1.0);
            let split_x = inner_x + inner_w * replay_frac;
            Some(if px <= split_x { 0 } else { 1 })
        })
    } else {
        None
    };

    let left_txt = if hovered_side == Some(0) {
        format!("Replays · {:.0}% ({repeats} plays)", replay_pct)
    } else {
        format!("Replays · {:.0}%", replay_pct)
    };
    let right_txt = if hovered_side == Some(1) {
        format!("Unique first plays · {:.0}% ({} tracks)", fresh_pct, s.song_count)
    } else {
        format!("Unique first plays · {:.0}%", fresh_pct)
    };

    let ratio_bar = col()
        .w_full()
        .gap(8.0)
        .clip()
        .child(
            row()
                .w_full()
                .h(16.0)
                .clip()
                .justify_between()
                .child(text(left_txt, bold(11.5, if hovered_side == Some(1) { ACCENT.with_alpha(0.45) } else { ACCENT }).lines(1)))
                .child(text(right_txt, font(11.5, if hovered_side == Some(0) { BLUE.with_alpha(0.45) } else { BLUE }).lines(1))),
        )
        .child(
            paint(move |p, rect| {
                let left_c = if hovered_side == Some(1) { ACCENT.with_alpha(0.32) } else { ACCENT };
                let right_c = if hovered_side == Some(0) { BLUE.with_alpha(0.32) } else { BLUE };
                let active = hovered_side;
                draw_depth_segmented_bar(p.scene, rect, &[replay_frac, 1.0 - replay_frac], &[left_c, right_c], active);
            })
            .id(bar_id)
            .w_full()
            .h(18.0),
        );

    col()
        .w_full()
        .child(section_header("REPLAY RATE & VARIETY"))
        .child(card(
            col()
                .w_full()
                .gap(14.0)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(stat_tile(
                            ui,
                            id("ins-kpi-replay"),
                            "Replay rate",
                            format!("{:.0}%", replay_pct),
                            format!("{repeats} repeat plays"),
                            ACCENT,
                        ))
                        .child(stat_tile(
                            ui,
                            id("ins-kpi-avgplays"),
                            "Avg plays / song",
                            format!("{:.2}×", avg_plays_per_song),
                            format!("{} unique tracks", s.song_count),
                            INK,
                        ))
                        .child(stat_tile(
                            ui,
                            id("ins-kpi-avglen"),
                            "Avg listen length",
                            format!("{}:{:02}", (avg_song_ms / 60_000).max(0), ((avg_song_ms / 1000) % 60).max(0)),
                            "per recorded play".to_string(),
                            MINT,
                        ))
                        .child(stat_tile(
                            ui,
                            id("ins-kpi-top5"),
                            "Top 5 artists share",
                            format!("{:.0}%", top5_pct),
                            "of total listening time".to_string(),
                            PURPLE,
                        )),
                )
                .child(ratio_bar),
        ))
}

// --- 2. Daypart Breakdown (Morning / Afternoon / Evening / Night) ---

fn daypart_card<'a>(ui: &mut Ui, s: &ListeningStats, state: &mut InsightsState) -> El<'a> {
    let mut ms_parts = [0i64; 4];
    let mut play_parts = [0usize; 4];

    for (hr, &ms) in s.hour_ms.iter().enumerate() {
        let idx = match hr {
            5..=11 => 0,
            12..=16 => 1,
            17..=21 => 2,
            _ => 3,
        };
        ms_parts[idx] += ms;
        play_parts[idx] += s.hour_plays[hr];
    }
    let total = ms_parts.iter().sum::<i64>().max(1) as f32;
    let parts = [
        ("Morning", "5AM – 11AM", AMBER),
        ("Afternoon", "12PM – 4PM", MINT),
        ("Evening", "5PM – 9PM", BLUE),
        ("Night", "10PM – 4AM", PURPLE),
    ];
    let fracs = [
        ms_parts[0] as f32 / total,
        ms_parts[1] as f32 / total,
        ms_parts[2] as f32 / total,
        ms_parts[3] as f32 / total,
    ];
    let colors = [AMBER, MINT, BLUE, PURPLE];

    let bar_id = id("ins-dp-bar");
    let hovered_bar = if ui.hovered(bar_id) {
        ui.rect(bar_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) {
                return None;
            }
            let inner_x = r.x + 2.0;
            let inner_w = (r.w - 4.0).max(1.0);
            let mut x = inner_x;
            for i in 0..4 {
                let w = inner_w * fracs[i];
                if px >= x && px < x + w {
                    return Some(i);
                }
                x += w;
            }
            None
        })
    } else {
        None
    };

    if ui.clicked(bar_id) {
        if let Some(i) = hovered_bar {
            state.selected_daypart = if state.selected_daypart == Some(i) { None } else { Some(i) };
        }
    }

    let mut hovered_row = None;
    for i in 0..4 {
        let rid = id_at("ins-dp-row", i);
        if ui.hovered(rid) {
            hovered_row = Some(i);
        }
        if ui.clicked(rid) {
            state.selected_daypart = if state.selected_daypart == Some(i) { None } else { Some(i) };
        }
    }
    let active = hovered_row.or(hovered_bar).or(state.selected_daypart);

    let stacked = paint(move |p, rect| {
        draw_depth_segmented_bar(p.scene, rect, &fracs, &colors, active);
    })
    .id(bar_id)
    .w_full()
    .h(18.0);

    let mut list = col().w_full().gap(8.0);
    for (i, (name, range, color)) in parts.into_iter().enumerate() {
        let rid = id_at("ins-dp-row", i);
        let lit = hover(ui, rid);
        let focused = active == Some(i);
        let selected = state.selected_daypart == Some(i);
        let pct = (ms_parts[i] as f32 / total * 100.0).round() as i32;
        let dimmed = active.is_some() && !focused;
        let right_txt = if selected {
            format!("{pct}% · {} · {} plays", format_short_duration(ms_parts[i]), play_parts[i])
        } else {
            format!("{pct}% · {}", format_short_duration(ms_parts[i]))
        };
        list = list.child(
            row()
                .id(rid)
                .w_full()
                .h(48.0)
                .clip()
                .justify_between()
                .align_center()
                .radius(10.0)
                .bg(if selected {
                    TILE_HOVER
                } else {
                    TILE_BG.lerp(TILE_HOVER, lit * 0.85)
                })
                .stroke(
                    1.0,
                    if focused {
                        color.with_alpha(0.55)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .opacity(if dimmed { 0.55 } else { 1.0 })
                .pad(8.0, 12.0, 8.0, 12.0)
                .child(
                    row()
                        .align_center()
                        .gap(8.0)
                        .child(div().size(9.0, 9.0).radius(999.0).bg(color))
                        .child(
                            col()
                                .child(text(name, bold(13.0, INK).lines(1)))
                                .child(text(range, font(10.5, INK_3).lines(1))),
                        ),
                )
                .child(text(right_txt, bold(12.0, color).lines(1))),
        );
    }

    col()
        .w_full()
        .child(section_header("DAYPART BREAKDOWN"))
        .child(card(col().w_full().gap(12.0).child(stacked).child(list)))
}

// --- 3. Weekday vs. Weekend Split ---

fn weekend_split_card<'a>(ui: &mut Ui, s: &ListeningStats) -> El<'a> {
    let wd_ms: i64 = s.weekday_ms[0..5].iter().sum();
    let we_ms: i64 = s.weekday_ms[5..7].iter().sum();
    let total = (wd_ms + we_ms).max(1) as f32;
    let wd_pct = wd_ms as f32 / total * 100.0;
    let we_pct = we_ms as f32 / total * 100.0;
    let wd_avg = wd_ms / 5;
    let we_avg = we_ms / 2;
    let max_avg = wd_avg.max(we_avg).max(1) as f32;
    let wd_frac = (wd_pct / 100.0).clamp(0.0, 1.0);

    let bar_id = id("ins-wk-bar");
    let wd_id = id("ins-wk-wd");
    let we_id = id("ins-wk-we");

    let hovered_bar = if ui.hovered(bar_id) {
        ui.rect(bar_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) {
                return None;
            }
            let inner_x = r.x + 2.0;
            let inner_w = (r.w - 4.0).max(1.0);
            Some(if px <= inner_x + inner_w * wd_frac { 0 } else { 1 })
        })
    } else {
        None
    };
    let active = if ui.hovered(wd_id) {
        Some(0)
    } else if ui.hovered(we_id) {
        Some(1)
    } else {
        hovered_bar
    };

    let split_bar = paint(move |p, rect| {
        draw_depth_segmented_bar(p.scene, rect, &[wd_frac, 1.0 - wd_frac], &[BLUE, PURPLE], active);
    })
    .id(bar_id)
    .w_full()
    .h(18.0);

    let avg_row = |bid: Id, idx: usize, label: &'static str, avg_ms: i64, color: Color| -> El<'a> {
        let f = (avg_ms as f32 / max_avg).clamp(0.04, 1.0);
        let dimmed = active.is_some() && active != Some(idx);
        col()
            .id(bid)
            .w_full()
            .gap(4.0)
            .opacity(if dimmed { 0.48 } else { 1.0 })
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(text(label, font(12.0, INK_2).lines(1)))
                    .child(text(format!("{}h / day avg", format_hours_decimal(avg_ms)), bold(12.0, color).lines(1))),
            )
            .child(
                paint(move |p, rect| {
                    p.scene.fill(rect, 4.0, TRACK_DARK);
                    p.scene.fill(Rect::new(rect.x, rect.y, rect.w * f, rect.h), 4.0, color);
                })
                .w_full()
                .h(8.0),
            )
    };

    let verdict = if we_avg > wd_avg {
        "You listen more per day on weekends"
    } else if wd_avg > we_avg {
        "You listen more per day on weekdays"
    } else {
        "Balanced across weekdays and weekends"
    };
    let ratio_note = if active == Some(0) {
        format!("Mon–Fri · {} total across 5 days", format_short_duration(wd_ms))
    } else if active == Some(1) {
        format!("Sat–Sun · {} total across 2 days", format_short_duration(we_ms))
    } else if wd_avg > 0 && we_avg > 0 {
        let mult = we_avg.max(wd_avg) as f32 / we_avg.min(wd_avg) as f32;
        if we_avg > wd_avg {
            format!("{mult:.1}× heavier per day on weekends")
        } else {
            format!("{mult:.1}× heavier per day on weekdays")
        }
    } else {
        "Hover a segment to inspect".to_string()
    };

    col()
        .w_full()
        .child(section_header("WEEKDAY VS. WEEKEND"))
        .child(card(
            col()
                .w_full()
                .gap(14.0)
                .clip()
                .child(text(verdict, bold(15.0, INK).lines(1)))
                .child(
                    row()
                        .w_full()
                        .h(16.0)
                        .clip()
                        .justify_between()
                        .child(text(
                            format!("Mon–Fri · {:.0}% ({})", wd_pct, format_short_duration(wd_ms)),
                            font(12.0, if active == Some(1) { BLUE.with_alpha(0.45) } else { BLUE }).lines(1),
                        ))
                        .child(text(
                            format!("Sat–Sun · {:.0}% ({})", we_pct, format_short_duration(we_ms)),
                            font(12.0, if active == Some(0) { PURPLE.with_alpha(0.45) } else { PURPLE }).lines(1),
                        )),
                )
                .child(split_bar)
                .child(avg_row(wd_id, 0, "Weekday daily avg", wd_avg, BLUE))
                .child(avg_row(we_id, 1, "Weekend daily avg", we_avg, PURPLE))
                .child(div().w_full().h(16.0).clip().child(text(ratio_note, font(11.0, INK_3).lines(1)))),
        ))
}

// --- 4. Play Frequency Distribution Histogram (interactive hover + click drawer) ---

fn frequency_histogram<'a>(
    ui: &mut Ui,
    s: &ListeningStats,
    state: &mut InsightsState,
    anim_start: f32,
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let labels = ["1×", "2×", "3–4×", "5–9×", "10+×"];
    let mut bins = [0usize; 5];
    let mut bin_songs: [Vec<&StatSong>; 5] = [vec![], vec![], vec![], vec![], vec![]];
    for song in &s.top_songs {
        let idx = match song.plays {
            0 | 1 => 0,
            2 => 1,
            3..=4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        bins[idx] += 1;
        bin_songs[idx].push(song);
    }
    let total_songs = s.top_songs.len().max(1) as f32;
    let max_b = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.55);

    let chart_id = id("stats-hist-chart");
    let hovered = if ui.hovered(chart_id) {
        ui.rect(chart_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) {
                return None;
            }
            let slot = r.w / 5.0;
            Some(((px - r.x) / slot).floor().clamp(0.0, 4.0) as usize)
        })
    } else {
        None
    };
    if ui.clicked(chart_id) {
        if let Some(i) = hovered {
            if bins[i] > 0 {
                state.selected_freq_bin = if state.selected_freq_bin == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
        }
    }
    let selected = state.selected_freq_bin;
    let active = hovered.or(selected);

    let hint = match active {
        Some(i) => {
            let pct = (bins[i] as f32 / total_songs * 100.0).round() as i32;
            format!(
                "{} plays: {} track{} ({pct}%) · click to {}",
                labels[i],
                bins[i],
                if bins[i] == 1 { "" } else { "s" },
                if selected == Some(i) { "hide" } else { "view" }
            )
        }
        None => "Click a bar to inspect matching tracks".to_string(),
    };

    let canvas = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let top = rect.y + 20.0;
        let bottom = rect.y + rect.h - 22.0;
        let chart_h = (bottom - top).max(1.0);
        let slot = rect.w / 5.0;
        let bar_w = (slot * 0.56).min(52.0);
        scene.fill(Rect::new(rect.x, bottom, rect.w, 1.0), 0.0, Color::hex(0x242424));

        let lbl_style = font(11.0, INK_3);
        let val_style = bold(11.0, INK);
        for (i, &cnt) in bins.iter().enumerate() {
            let h = (cnt as f32 / max_b) * chart_h * grow;
            let bx = rect.x + slot * i as f32 + (slot - bar_w) * 0.5;
            let is_hov = hovered == Some(i);
            let is_sel = selected == Some(i);
            let dimmed = active.is_some() && active != Some(i);
            // recessed vertical slot guide for tactile depth
            scene.fill(Rect::new(bx, top, bar_w, chart_h), 6.0, Color::hex(0x161616));
            let base_col = if i >= 3 { ACCENT } else if i >= 1 { MINT } else { BLUE };
            draw_depth_vertical_bar(scene, bx, bottom - h, bar_w, h, base_col, is_hov, is_sel, dimmed);
            let vl = format!("{cnt}");
            let (vw, _) = p.text.measure(&vl, &val_style);
            scene.text(p.text, &vl, bx + (bar_w - vw) * 0.5, (bottom - h - 16.0).max(rect.y), &val_style);
            let (lw, _) = p.text.measure(labels[i], &lbl_style);
            scene.text(p.text, labels[i], rect.x + slot * i as f32 + (slot - lw) * 0.5, bottom + 6.0, &lbl_style);
        }
    })
    .id(chart_id)
    .w_full()
    .h(168.0);

    let mut inner = col()
        .w_full()
        .gap(8.0)
        .clip()
        .child(
            div()
                .w_full()
                .h(18.0)
                .clip()
                .child(text(hint, font(11.5, if active.is_some() { ACCENT } else { INK_3 }).lines(1))),
        )
        .child(canvas);

    if let Some(bi) = selected {
        let mut drawer_rows = col().w_full().gap(5.0);
        for (idx, song) in bin_songs[bi].iter().take(6).enumerate() {
            let (r_el, r_act) = mini_song_row(
                ui,
                id_at("ins-hist-song", bi * 16 + idx),
                song,
                format!("{}×", song.plays),
                ACCENT,
            );
            if r_act.is_some() {
                action = r_act;
            }
            drawer_rows = drawer_rows.child(r_el);
        }
        inner = inner.child(drawer_box(
            format!("Tracks played {} times", labels[bi]),
            "Click song to play",
            drawer_rows,
        ));
    }

    (
        col()
            .w_full()
            .child(section_header("PLAY FREQUENCY DISTRIBUTION"))
            .child(card(inner)),
        action,
    )
}

// --- 5. Top Artists Concentration (Pareto, click tier to inspect artists) ---

fn concentration_card<'a>(
    ui: &mut Ui,
    s: &ListeningStats,
    state: &mut InsightsState,
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let total = s.total_ms.max(1) as f32;
    let tiers = [
        (1usize, "Top 1 artist", ACCENT),
        (3, "Top 3 artists", MINT),
        (5, "Top 5 artists", BLUE),
        (10, "Top 10 artists", PURPLE),
    ];
    let mut rows = col().w_full().gap(10.0);

    for (i, (n, label, color)) in tiers.into_iter().enumerate() {
        let tid = id_at("ins-conc-tier", i);
        let lit = hover(ui, tid);
        let selected = state.selected_conc_tier == Some(i);
        if ui.clicked(tid) {
            state.selected_conc_tier = if selected { None } else { Some(i) };
        }
        let sum_ms: i64 = s.top_artists.iter().take(n).map(|a| a.play_time_ms).sum();
        let pct = (sum_ms as f32 / total * 100.0).clamp(0.0, 100.0);
        let frac = (pct / 100.0).clamp(0.02, 1.0);
        rows = rows.child(
            col()
                .id(tid)
                .w_full()
                .radius(9.0)
                .bg(if selected {
                    TILE_HOVER
                } else {
                    Color::TRANSPARENT.lerp(TILE_BG, lit)
                })
                .stroke(
                    1.0,
                    if selected || lit > 0.05 {
                        color.with_alpha(if selected { 0.5 } else { 0.3 * lit })
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .pad(6.0, 8.0, 6.0, 8.0)
                .gap(5.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(text(label, font(12.5, if selected { INK } else { INK_2 }).lines(1)))
                        .child(text(format!("{:.0}% · {}", pct, format_short_duration(sum_ms)), bold(12.5, color).lines(1))),
                )
                .child(
                    paint(move |p, rect| {
                        p.scene.fill(rect, 4.0, TRACK_DARK);
                        p.scene.fill(Rect::new(rect.x, rect.y, rect.w * frac, rect.h), 4.0, color);
                    })
                    .w_full()
                    .h(9.0),
                ),
        );
    }

    let mut inner = col()
        .w_full()
        .gap(12.0)
        .child(text("Click a tier to see which artists make up that share", font(11.5, INK_3).lines(1)))
        .child(rows);

    if let Some(ti) = state.selected_conc_tier {
        let (n, label, color) = tiers[ti];
        let mut drawer_rows = col().w_full().gap(5.0);
        for (idx, a) in s.top_artists.iter().take(n).enumerate() {
            let pct = (a.play_time_ms as f32 / total * 100.0).clamp(0.0, 100.0);
            let (r_el, r_act) = mini_artist_row(
                ui,
                id_at("ins-conc-art", ti * 16 + idx),
                &a.name,
                a.id.as_deref(),
                format!("{:.1}% · {}", pct, format_short_duration(a.play_time_ms)),
                color,
            );
            if r_act.is_some() {
                action = r_act;
            }
            drawer_rows = drawer_rows.child(r_el);
        }
        inner = inner.child(drawer_box(label.to_string(), "Click artist to open", drawer_rows));
    }

    (
        col()
            .w_full()
            .child(section_header("ARTIST CONCENTRATION"))
            .child(card(inner)),
        action,
    )
}

// --- 6. Consistency Score & Daily Pace ---

fn consistency_card<'a>(ui: &mut Ui, s: &ListeningStats) -> El<'a> {
    let (active, elapsed, streak, biggest_ms) = match &s.habits {
        Some(h) => (h.active_days, h.elapsed_days.max(1), h.longest_streak, h.biggest_day_ms),
        None => (0, 1, 0, 0),
    };
    let active_ratio = (active as f32 / elapsed as f32).clamp(0.0, 1.0);
    let streak_ratio = (streak as f32 / elapsed as f32).clamp(0.0, 1.0);
    let score = ((active_ratio * 0.7 + streak_ratio * 0.3) * 100.0).round() as i32;
    let avg_active_ms = s.total_ms / active.max(1) as i64;
    let silent = elapsed.saturating_sub(active);
    let spike = if avg_active_ms > 0 {
        biggest_ms as f32 / avg_active_ms as f32
    } else {
        1.0
    };
    let label = match score {
        80..=100 => "Daily staple",
        55..=79 => "Steady habit",
        30..=54 => "Casual rhythm",
        _ => "Burst listener",
    };

    let bar_id = id("ins-cons-bar");
    let bar_lit = hover(ui, bar_id);
    let bar = paint(move |p, rect| {
        p.scene.fill(rect, 5.0, TRACK_DARK);
        if active_ratio > 0.01 {
            let c = ACCENT.lerp(INK, bar_lit * 0.25);
            p.scene.fill(Rect::new(rect.x, rect.y, (rect.w * active_ratio).max(6.0), rect.h), 5.0, c);
        }
    })
    .id(bar_id)
    .w_full()
    .h(10.0);

    let kv = |ui: &mut Ui, kid: Id, k: &'static str, v: String, col: Color| -> El<'a> {
        let lit = hover(ui, kid);
        row()
            .id(kid)
            .w_full()
            .justify_between()
            .radius(10.0)
            .bg(TILE_BG.lerp(TILE_HOVER, lit * 0.8))
            .stroke(1.0, if lit > 0.05 { col.with_alpha(0.32 * lit) } else { Color::TRANSPARENT })
            .pad(9.0, 12.0, 9.0, 12.0)
            .child(text(k, font(12.0, INK_3).lines(1)))
            .child(text(v, bold(12.5, col).lines(1)))
    };

    let bar_note = if bar_lit > 0.05 {
        format!("{:.0}% of days active ({active} / {elapsed}) · best streak {streak}d", active_ratio * 100.0)
    } else {
        label.to_string()
    };

    col()
        .w_full()
        .child(section_header("CONSISTENCY & PACE"))
        .child(card(
            col()
                .w_full()
                .gap(12.0)
                .clip()
                .child(
                    row()
                        .w_full()
                        .h(44.0)
                        .clip()
                        .justify_between()
                        .align_end()
                        .child(
                            row()
                                .align_end()
                                .gap(8.0)
                                .child(text(format!("{score}"), bold(36.0, ACCENT).lines(1)))
                                .child(text("/ 100", font(13.0, INK_3).lines(1)).pad(0.0, 0.0, 6.0, 0.0)),
                        )
                        .child(text(bar_note, bold(12.0, if bar_lit > 0.05 { ACCENT } else { INK }).lines(1)).pad(0.0, 0.0, 6.0, 0.0)),
                )
                .child(bar)
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(kv(ui, id("ins-cons-days"), "Active vs. silent days", format!("{active} active · {silent} silent"), INK))
                        .child(kv(ui, id("ins-cons-avg"), "Avg per active day", format_short_duration(avg_active_ms), MINT))
                        .child(kv(ui, id("ins-cons-spike"), "Peak-to-avg ratio", format!("{spike:.1}×"), if spike > 2.5 { AMBER } else { BLUE })),
                ),
        ))
}

// --- 7. Track Length Distribution (interactive hover + click drawer) ---

fn track_length_card<'a>(
    ui: &mut Ui,
    s: &ListeningStats,
    state: &mut InsightsState,
    anim_start: f32,
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let labels = ["<2m", "2–3m", "3–4m", "4–5m", "5m+"];
    let mut bins = [0usize; 5];
    let mut bin_songs: [Vec<&StatSong>; 5] = [vec![], vec![], vec![], vec![], vec![]];
    for song in &s.top_songs {
        let secs = song.song.duration.unwrap_or(0);
        if secs <= 0 {
            continue;
        }
        let idx = match secs {
            0..=119 => 0,
            120..=179 => 1,
            180..=239 => 2,
            240..=299 => 3,
            _ => 4,
        };
        bins[idx] += song.plays;
        bin_songs[idx].push(song);
    }
    let total_p = bins.iter().sum::<usize>().max(1) as f32;
    let max_b = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
    let peak = bins.iter().enumerate().max_by_key(|(_, &c)| c).map(|(i, _)| i).unwrap_or(2);
    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.55);

    let chart_id = id("stats-len-chart");
    let hovered = if ui.hovered(chart_id) {
        ui.rect(chart_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) {
                return None;
            }
            let slot = r.w / 5.0;
            Some(((px - r.x) / slot).floor().clamp(0.0, 4.0) as usize)
        })
    } else {
        None
    };
    if ui.clicked(chart_id) {
        if let Some(i) = hovered {
            if !bin_songs[i].is_empty() {
                state.selected_len_bin = if state.selected_len_bin == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
        }
    }
    let selected = state.selected_len_bin;
    let active = hovered.or(selected);

    let hint = match active {
        Some(i) => {
            let pct = (bins[i] as f32 / total_p * 100.0).round() as i32;
            format!(
                "{}: {} plays ({pct}%) · {} tracks · click to {}",
                labels[i],
                bins[i],
                bin_songs[i].len(),
                if selected == Some(i) { "hide" } else { "view" }
            )
        }
        None => format!("Sweet spot: {} (weighted by plays) · click a bar", labels[peak]),
    };

    let canvas = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let top = rect.y + 20.0;
        let bottom = rect.y + rect.h - 22.0;
        let chart_h = (bottom - top).max(1.0);
        let slot = rect.w / 5.0;
        let bar_w = (slot * 0.56).min(52.0);
        scene.fill(Rect::new(rect.x, bottom, rect.w, 1.0), 0.0, Color::hex(0x242424));

        let lbl_style = font(11.0, INK_3);
        let val_style = bold(11.0, INK);
        for (i, &cnt) in bins.iter().enumerate() {
            let h = (cnt as f32 / max_b) * chart_h * grow;
            let bx = rect.x + slot * i as f32 + (slot - bar_w) * 0.5;
            let is_hov = hovered == Some(i);
            let is_sel = selected == Some(i);
            let dimmed = active.is_some() && active != Some(i);
            // recessed vertical slot guide for tactile depth
            scene.fill(Rect::new(bx, top, bar_w, chart_h), 6.0, Color::hex(0x161616));
            let base_col = if i == peak { AMBER } else { MINT };
            draw_depth_vertical_bar(scene, bx, bottom - h, bar_w, h, base_col, is_hov, is_sel, dimmed);
            let vl = format!("{cnt}");
            let (vw, _) = p.text.measure(&vl, &val_style);
            scene.text(p.text, &vl, bx + (bar_w - vw) * 0.5, (bottom - h - 16.0).max(rect.y), &val_style);
            let (lw, _) = p.text.measure(labels[i], &lbl_style);
            scene.text(p.text, labels[i], rect.x + slot * i as f32 + (slot - lw) * 0.5, bottom + 6.0, &lbl_style);
        }
    })
    .id(chart_id)
    .w_full()
    .h(168.0);

    let mut inner = col()
        .w_full()
        .gap(8.0)
        .clip()
        .child(
            div()
                .w_full()
                .h(18.0)
                .clip()
                .child(text(hint, font(11.5, if active.is_some() { AMBER } else { INK_3 }).lines(1))),
        )
        .child(canvas);

    if let Some(bi) = selected {
        let mut drawer_rows = col().w_full().gap(5.0);
        for (idx, song) in bin_songs[bi].iter().take(6).enumerate() {
            let secs = song.song.duration.unwrap_or(0);
            let (r_el, r_act) = mini_song_row(
                ui,
                id_at("ins-len-song", bi * 16 + idx),
                song,
                format!("{}:{:02} · {}×", secs / 60, secs % 60, song.plays),
                AMBER,
            );
            if r_act.is_some() {
                action = r_act;
            }
            drawer_rows = drawer_rows.child(r_el);
        }
        inner = inner.child(drawer_box(
            format!("Tracks in {} bucket", labels[bi]),
            "Click song to play",
            drawer_rows,
        ));
    }

    (
        col()
            .w_full()
            .child(section_header("TRACK LENGTH DISTRIBUTION"))
            .child(card(inner)),
        action,
    )
}

// --- 8. Daily Listening Velocity (hover readout + click day for top songs) ---

fn daily_velocity_card<'a>(
    ui: &mut Ui,
    s: &ListeningStats,
    state: &mut InsightsState,
    anim_start: f32,
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let chart_id = id("stats-velocity");
    let days: Vec<(NaiveDate, i64, usize)> = if !s.daily_totals.is_empty() {
        s.daily_totals.iter().map(|d| (d.date, d.play_time_ms, d.plays)).collect()
    } else {
        s.heatmap.iter().map(|d| (d.date, d.play_time_ms, d.plays)).collect()
    };
    let n = days.len();
    let max_ms = days.iter().map(|d| d.1).max().unwrap_or(0).max(60_000) as f32;
    let avg_ms = if n > 0 {
        days.iter().map(|d| d.1).sum::<i64>() / n as i64
    } else {
        0
    };
    let grow = crate::pages::stats::grow_progress(ui, anim_start, 0.58);

    let hovered_idx = if ui.hovered(chart_id) {
        ui.rect(chart_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) || n == 0 {
                return None;
            }
            let slot = r.w / n as f32;
            Some(((px - r.x) / slot).floor().clamp(0.0, (n - 1) as f32) as usize)
        })
    } else {
        None
    };

    if ui.clicked(chart_id) {
        if let Some(i) = hovered_idx {
            let clicked_date = days[i].0;
            if days[i].2 > 0 {
                state.selected_velocity_day = if state.selected_velocity_day == Some(clicked_date) {
                    None
                } else {
                    Some(clicked_date)
                };
            }
        }
    }

    let selected_idx = state
        .selected_velocity_day
        .and_then(|sd| days.iter().position(|d| d.0 == sd));

    let shown = hovered_idx.or(selected_idx).unwrap_or_else(|| {
        days.iter()
            .enumerate()
            .max_by_key(|(_, d)| d.1)
            .map(|(i, _)| i)
            .unwrap_or(0)
    });
    let fmt_day = |date: NaiveDate| -> String {
        let ds = date.to_string();
        let parts: Vec<&str> = ds.split('-').collect();
        if parts.len() == 3 {
            let m: u32 = parts[1].parse().unwrap_or(1);
            let d: u32 = parts[2].parse().unwrap_or(1);
            format!("{} {d}", month_short_name(m))
        } else {
            ds
        }
    };
    let sd = days[shown];
    let readout = format!(
        "{} · {} · {} play{}{}",
        fmt_day(sd.0),
        format_short_duration(sd.1),
        sd.2,
        if sd.2 == 1 { "" } else { "s" },
        if selected_idx == Some(shown) { " · pinned" } else { "" }
    );
    let data: Vec<i64> = days.iter().map(|d| d.1).collect();

    let canvas = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let top = rect.y + 10.0;
        let bottom = rect.y + rect.h - 10.0;
        let chart_h = (bottom - top).max(1.0);
        let slot = rect.w / n.max(1) as f32;
        let bar_w = (slot - 1.5).clamp(2.0, 26.0);

        scene.fill(Rect::new(rect.x, bottom, rect.w, 1.0), 0.0, Color::hex(0x242424));
        if avg_ms > 0 {
            let ay = bottom - (avg_ms as f32 / max_ms) * chart_h;
            let mut dx = 0.0;
            while dx < rect.w {
                scene.fill(Rect::new(rect.x + dx, ay, 5.0_f32.min(rect.w - dx), 1.0), 0.0, Color::hex(0x454545));
                dx += 10.0;
            }
        }

        for (i, &ms) in data.iter().enumerate() {
            if ms <= 0 {
                continue;
            }
            let h = ((ms as f32 / max_ms) * chart_h * grow).max(2.0);
            let x = rect.x + i as f32 * slot + (slot - bar_w) * 0.5;
            let is_hov = hovered_idx == Some(i);
            let is_sel = selected_idx == Some(i) || (selected_idx.is_none() && i == shown);
            let dimmed = hovered_idx.is_some() && !is_hov;
            let base_col = if is_sel { ACCENT } else { BLUE };
            draw_depth_vertical_bar(scene, x, bottom - h, bar_w, h, base_col, is_hov, is_sel, dimmed);
        }
    })
    .id(chart_id)
    .w_full()
    .h(130.0);

    let mut inner = col()
        .w_full()
        .gap(8.0)
        .clip()
        .child(
            row()
                .w_full()
                .h(18.0)
                .clip()
                .justify_between()
                .align_center()
                .child(text(
                    format!("Daily avg: {} · click any bar for songs", format_short_duration(avg_ms)),
                    font(11.5, INK_3).lines(1),
                ))
                .child(text(
                    readout,
                    font(11.5, if hovered_idx.is_some() { INK } else { ACCENT }).lines(1),
                )),
        )
        .child(canvas);

    if let Some(si) = selected_idx {
        let day_date = days[si].0;
        if let Some(day) = s.heatmap.iter().find(|h| h.date == day_date) {
            if !day.songs.is_empty() {
                let mut drawer_rows = col().w_full().gap(5.0);
                for (idx, song) in day.songs.iter().take(6).enumerate() {
                    let (r_el, r_act) = mini_song_row(
                        ui,
                        id_at("ins-vel-song", idx),
                        song,
                        format!("{}× · {}", song.plays, format_short_duration(song.play_time_ms)),
                        ACCENT,
                    );
                    if r_act.is_some() {
                        action = r_act;
                    }
                    drawer_rows = drawer_rows.child(r_el);
                }
                inner = inner.child(drawer_box(
                    format!("Top tracks on {}", fmt_day(day.date)),
                    "Click song to play",
                    drawer_rows,
                ));
            }
        }
    }

    (
        col()
            .w_full()
            .child(section_header("DAILY LISTENING VELOCITY"))
            .child(card(inner)),
        action,
    )
}

// --- 9. One-Hit Wonders vs. Deep Dives (interactive cross-highlight + click drawer) ---

fn artist_breadth_card<'a>(
    ui: &mut Ui,
    s: &ListeningStats,
    state: &mut InsightsState,
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let artist_lookup: HashMap<String, &StatArtist> = s
        .top_artists
        .iter()
        .map(|a| {
            let key = a
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("id:{s}"))
                .unwrap_or_else(|| a.name.trim().to_lowercase());
            (key, a)
        })
        .collect();

    let mut tracks_per_artist: HashMap<String, (String, HashSet<&str>, usize)> = HashMap::new();
    for song in &s.top_songs {
        let mut seen_song_artists: HashSet<String> = HashSet::new();
        if !song.song.artists.is_empty() {
            for artist in &song.song.artists {
                let name = artist.name.trim();
                if name.is_empty() {
                    continue;
                }
                let key = artist
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("id:{s}"))
                    .unwrap_or_else(|| name.to_lowercase());
                if !seen_song_artists.insert(key.clone()) {
                    continue;
                }
                let entry = tracks_per_artist
                    .entry(key)
                    .or_insert_with(|| (name.to_string(), HashSet::new(), 0));
                entry.1.insert(song.id.as_str());
                entry.2 += song.plays;
            }
        } else {
            let name = song.artist_name.trim();
            if !name.is_empty() {
                let key = name.to_lowercase();
                let entry = tracks_per_artist
                    .entry(key)
                    .or_insert_with(|| (name.to_string(), HashSet::new(), 0));
                entry.1.insert(song.id.as_str());
                entry.2 += song.plays;
            }
        }
    }

    let mut buckets: [Vec<(String, usize, usize, Option<String>)>; 3] = [vec![], vec![], vec![]];

    for (key, (name, set, plays)) in tracks_per_artist {
        let n = set.len();
        let aid = artist_lookup.get(&key).and_then(|a| a.id.clone());
        let bi = if n <= 1 { 0 } else if n <= 4 { 1 } else { 2 };
        buckets[bi].push((name, n, plays, aid));
    }
    for b in &mut buckets {
        // deterministic tie-breaking so artists never flicker or swap on hover repaints
        b.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0)));
    }
    let deepest: Option<(String, usize)> = buckets[2]
        .first()
        .or_else(|| buckets[1].first())
        .or_else(|| buckets[0].first())
        .map(|(n, c, _, _)| (n.clone(), *c));

    let counts = [buckets[0].len(), buckets[1].len(), buckets[2].len()];
    let total = counts.iter().sum::<usize>().max(1) as f32;
    let fracs = [
        counts[0] as f32 / total,
        counts[1] as f32 / total,
        counts[2] as f32 / total,
    ];
    let colors = [BLUE, MINT, ACCENT];

    let bar_id = id("ins-breadth-bar");
    let hovered_bar = if ui.hovered(bar_id) {
        ui.rect(bar_id).and_then(|r| {
            let (px, py) = ui.input.pointer?;
            if !r.contains(px, py) {
                return None;
            }
            let inner_x = r.x + 2.0;
            let inner_w = (r.w - 4.0).max(1.0);
            let mut x = inner_x;
            for i in 0..3 {
                let w = inner_w * fracs[i];
                if px >= x && px < x + w {
                    return Some(i);
                }
                x += w;
            }
            None
        })
    } else {
        None
    };
    if ui.clicked(bar_id) {
        if let Some(i) = hovered_bar {
            if counts[i] > 0 {
                state.selected_breadth = if state.selected_breadth == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
        }
    }

    let mut hovered_tile = None;
    for i in 0..3 {
        let bid = id_at("ins-breadth-tile", i);
        if ui.hovered(bid) {
            hovered_tile = Some(i);
        }
        if ui.clicked(bid) && counts[i] > 0 {
            state.selected_breadth = if state.selected_breadth == Some(i) {
                None
            } else {
                Some(i)
            };
        }
    }
    let active = hovered_tile.or(hovered_bar).or(state.selected_breadth);

    let stacked = paint(move |p, rect| {
        draw_depth_segmented_bar(p.scene, rect, &fracs, &colors, active);
    })
    .id(bar_id)
    .w_full()
    .h(18.0);

    let meta = [
        ("One-hit wonders", "1 track played", BLUE),
        ("Sampling", "2–4 tracks played", MINT),
        ("Deep dives", "5+ tracks played", ACCENT),
    ];

    let mut tiles_row = row().w_full().gap(12.0);
    for (i, (label, sub, color)) in meta.into_iter().enumerate() {
        let bid = id_at("ins-breadth-tile", i);
        let lit = hover(ui, bid);
        let focused = active == Some(i);
        let selected = state.selected_breadth == Some(i);
        let pct = (counts[i] as f32 / total * 100.0).round() as i32;
        tiles_row = tiles_row.child(
            col()
                .id(bid)
                .grow(1.0)
                .min_w(0.0)
                .radius(12.0)
                .bg(if selected {
                    TILE_HOVER
                } else {
                    TILE_BG.lerp(TILE_HOVER, lit * 0.8)
                })
                .stroke(
                    1.0,
                    if focused {
                        color.with_alpha(0.55)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .opacity(if active.is_some() && !focused { 0.55 } else { 1.0 })
                .pad(12.0, 14.0, 12.0, 14.0)
                .gap(3.0)
                .child(text(label, font(11.0, INK_3).lines(1)))
                .child(text(format!("{} ({pct}%)", counts[i]), bold(22.0, color).lines(1)))
                .child(text(sub, font(11.0, INK_2).lines(1))),
        );
    }

    let deepest_line = deepest
        .map(|(n, c)| format!("Deepest dive: {n} ({c} unique track{}) · click a bucket to explore", if c == 1 { "" } else { "s" }))
        .unwrap_or_else(|| "Play more artists to see breadth".to_string());

    let mut inner = col()
        .w_full()
        .gap(12.0)
        .child(text(deepest_line, bold(13.0, INK).lines(1)))
        .child(stacked)
        .child(tiles_row);

    if let Some(bi) = state.selected_breadth {
        let (label, _, color) = meta[bi];
        let mut drawer_rows = col().w_full().gap(5.0);
        for (idx, (name, track_n, plays, aid)) in buckets[bi].iter().take(8).enumerate() {
            let (r_el, r_act) = mini_artist_row(
                ui,
                id_at("ins-breadth-art", bi * 16 + idx),
                name,
                aid.as_deref(),
                format!(
                    "{track_n} track{} · {plays}×",
                    if *track_n == 1 { "" } else { "s" }
                ),
                color,
            );
            if r_act.is_some() {
                action = r_act;
            }
            drawer_rows = drawer_rows.child(r_el);
        }
        inner = inner.child(drawer_box(label.to_string(), "Click artist to open", drawer_rows));
    }

    (
        col()
            .w_full()
            .child(section_header("ONE-HIT WONDERS VS. DEEP DIVES"))
            .child(card(inner)),
        action,
    )
}
