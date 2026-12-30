// lastfmstats.com-style yearly recap view rendered inside the Stats page's Recap tab
// editorial dark slides: intro, favourites, biggest moves, discoveries, day by day,
// 7x24 punchcard clock, sessions & consecutive runs, and year in words

use crate::gfx::{Color, Rect};
use crate::pages::stats::StatsAction;
use crate::pages::Covers;
use crate::theme::{bold, font, SURFACE_HOVER};
use crate::ui::{col, div, id, id_at, image, paint, row, text, text_raw, El, Ui};
use crate::widgets::hover;
use mochy_core::recap::{format_short_date, RecapItem, YearRecap};
use mochy_core::stats::{format_short_duration, month_short_name};

const CARD_BG: Color = Color::hex(0x0F0F0F);
const CARD_BORDER: Color = Color::hex(0x1E1E1E);
const TILE_BG: Color = Color::hex(0x161616);
const CHIP_BG: Color = Color::hex(0x1F1F1F);
const CHIP_ACTIVE: Color = Color::hex(0x2F2F2F);
const ACCENT: Color = Color::hex(0x88FF76);
const INK: Color = Color::WHITE;
const INK_2: Color = Color::hex(0xB8B8B8);
const INK_3: Color = Color::hex(0x787878);
const GRID: Color = Color::hex(0x242424);
const BAR_REST: Color = Color::hex(0x303030);
const PUNCH_EMPTY: Color = Color::hex(0x181818);
const RISE_COLOR: Color = Color::hex(0x88FF76);
const FALL_COLOR: Color = Color::hex(0xFF7B7B);

fn slide<'a>(content: El<'a>) -> El<'a> {
    col()
        .w_full()
        .radius(22.0)
        .bg(CARD_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(26.0, 26.0, 26.0, 26.0)
        .gap(14.0)
        .child(content)
}

fn eyebrow<'a>(label: &'static str) -> El<'a> {
    text(label, bold(11.0, ACCENT).lines(1))
}

fn dl_row<'a>(label: &'static str, value: String) -> El<'a> {
    row()
        .w_full()
        .justify_between()
        .align_center()
        .gap(12.0)
        .radius(12.0)
        .bg(TILE_BG)
        .pad(11.0, 14.0, 11.0, 14.0)
        .child(text(label, font(12.5, INK_3).lines(1)))
        .child(text(value, bold(13.0, INK).lines(1)))
}

fn recap_thumb<'a>(covers: &mut Covers<'_>, url: Option<&str>, sz: f32, radius: f32) -> El<'a> {
    match url.filter(|u| !u.is_empty()).and_then(|u| covers.get(u, sz, sz)) {
        Some(img) => image(img).size(sz, sz).radius(radius).no_shrink(),
        None => div().size(sz, sz).radius(radius).bg(CHIP_BG).no_shrink(),
    }
}

pub fn view<'a>(
    recap: Option<&YearRecap>,
    selected_year: i32,
    wide: bool,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<StatsAction>) {
    let mut action = None;
    let mut root = col().w_full().gap(16.0);

    let Some(r) = recap else {
        return (
            slide(
                col()
                    .gap(6.0)
                    .child(eyebrow("YEAR IN REVIEW"))
                    .child(text(format!("Building your {selected_year} recap…"), bold(22.0, INK)))
                    .child(text("Crunching plays, streaks, sessions, and rank moves locally.", font(13.0, INK_3))),
            ),
            None,
        );
    };

    // Year selector bar when multiple years exist
    if r.available_years.len() > 1 {
        let mut yr_bar = row().gap(6.0);
        for (i, &y) in r.available_years.iter().enumerate() {
            let yid = id_at("recap-yr", i);
            let active = y == r.year;
            if ui.clicked(yid) && !active {
                action = Some(StatsAction::LoadRecap(y));
            }
            let lit = hover(ui, yid);
            yr_bar = yr_bar.child(
                row()
                    .id(yid)
                    .radius(999.0)
                    .bg(if active {
                        CHIP_ACTIVE
                    } else {
                        CHIP_BG.lerp(*SURFACE_HOVER, lit * 0.4)
                    })
                    .stroke(1.0, if active { ACCENT.with_alpha(0.45) } else { CARD_BORDER })
                    .pad(6.0, 14.0, 6.0, 14.0)
                    .child(text(format!("{y}"), if active { bold(13.0, ACCENT).lines(1) } else { font(13.0, INK_2).lines(1) })),
            );
        }
        root = root.child(yr_bar);
    }

    if r.is_empty() {
        return (
            root.child(slide(
                col()
                    .gap(6.0)
                    .child(eyebrow("RECAP"))
                    .child(text(format!("Nothing played in {}", r.year), bold(28.0, INK)))
                    .child(text("Pick another year above once you have listening history.", font(13.0, INK_3))),
            )),
            action,
        );
    }

    // 1. Intro & Total Plays Slide
    let diff_line = r.diff_percent().map(|pct| {
        let period = if r.ongoing {
            format!("the same period of {}", r.year - 1)
        } else {
            format!("{}", r.year - 1)
        };
        if pct.abs() < 0.5 {
            format!("That's about as many as in {period}.")
        } else if pct > 0.0 {
            format!("That's {:.0}% more than in {period}.", pct)
        } else {
            format!("That's {:.0}% less than in {period}.", -pct)
        }
    });

    let mut intro = col()
        .gap(8.0)
        .child(eyebrow(if r.ongoing { "YOUR YEAR SO FAR" } else { "YOUR YEAR IN MUSIC" }))
        .child(
            row()
                .align_end()
                .gap(16.0)
                .child(text(format!("{}", r.year), bold(58.0, INK).lines(1)))
                .child(
                    col()
                        .pad(0.0, 0.0, 8.0, 0.0)
                        .child(text(format!("{} plays", r.total_plays), bold(24.0, ACCENT).lines(1)))
                        .child(text(
                            format!(
                                "{} · {} of {} days",
                                format_short_duration(r.total_ms),
                                r.days_listened,
                                r.days_elapsed
                            ),
                            font(13.5, INK_2).lines(1),
                        )),
                ),
        );
    if let Some(line) = diff_line {
        intro = intro.child(text(line, font(13.5, INK_2)));
    }
    if let (Some(first), Some(fdate)) = (&r.first_play, r.first_play_date) {
        intro = intro.child(
            row()
                .align_center()
                .gap(10.0)
                .pad(10.0, 0.0, 0.0, 0.0)
                .child(recap_thumb(covers, first.thumbnail_url.as_deref(), 36.0, 7.0))
                .child(text(
                    format!(
                        "It all started on {} with {} by {}.",
                        format_short_date(fdate),
                        first.name,
                        first.sub.as_deref().unwrap_or("Unknown")
                    ),
                    font(12.5, INK_3),
                )),
        );
    }
    root = root.child(slide(intro));

    // 2. Your Favourites Slide
    if let Some(top_a) = r.top_artists.first() {
        let mut fav = col()
            .gap(12.0)
            .child(eyebrow("YOUR FAVOURITES"))
            .child(
                row()
                    .align_center()
                    .gap(16.0)
                    .child(recap_thumb(covers, top_a.thumbnail_url.as_deref(), 72.0, 999.0))
                    .child(
                        col()
                            .gap(4.0)
                            .child(text(top_a.name.clone(), bold(30.0, INK).lines(1)))
                            .child(text(
                                match &r.top_artist_track {
                                    Some(t) => format!(
                                        "{} plays · mostly {} ({}×)",
                                        top_a.count, t.name, t.count
                                    ),
                                    None => format!("{} plays", top_a.count),
                                },
                                font(13.5, INK_2),
                            )),
                    ),
            );

        let art_col = mini_top_col("ARTISTS", &r.top_artists, format!("{} unique", r.unique_artists), true, covers);
        let alb_col = mini_top_col("ALBUMS", &r.top_albums, format!("{} unique", r.unique_albums), false, covers);
        let trk_col = mini_top_col("TRACKS", &r.top_tracks, format!("{} unique", r.unique_tracks), false, covers);

        if wide {
            fav = fav.child(
                row()
                    .w_full()
                    .gap(16.0)
                    .pad(8.0, 0.0, 0.0, 0.0)
                    .align_start()
                    .child(div().grow(1.0).min_w(0.0).child(art_col))
                    .child(div().grow(1.0).min_w(0.0).child(alb_col))
                    .child(div().grow(1.0).min_w(0.0).child(trk_col)),
            );
        } else {
            fav = fav.child(art_col).child(alb_col).child(trk_col);
        }
        root = root.child(slide(fav));
    }

    // 3. Biggest Moves (all-time rank changes)
    if !r.climbers.is_empty() || !r.fallers.is_empty() {
        let mut moves = col().gap(12.0).child(eyebrow("BIGGEST MOVES"));
        if let Some(c) = r.climbers.first() {
            moves = moves.child(text(
                format!("{} climbed from #{} to #{}", c.name, c.previous_rank, c.rank),
                bold(22.0, INK),
            ));
        }
        let mut cols = row().w_full().gap(16.0).align_start();
        if !r.climbers.is_empty() {
            let mut rising = col().grow(1.0).min_w(0.0).gap(6.0).child(text("RISING", font(11.0, RISE_COLOR)));
            for m in &r.climbers {
                rising = rising.child(
                    row()
                        .w_full()
                        .justify_between()
                        .radius(10.0)
                        .bg(TILE_BG)
                        .pad(8.0, 12.0, 8.0, 12.0)
                        .child(text(m.name.clone(), bold(13.0, INK).lines(1)))
                        .child(text(format!("#{} → #{}", m.previous_rank, m.rank), font(12.0, RISE_COLOR).lines(1))),
                );
            }
            cols = cols.child(rising);
        }
        if !r.fallers.is_empty() {
            let mut falling = col().grow(1.0).min_w(0.0).gap(6.0).child(text("FALLING", font(11.0, FALL_COLOR)));
            for m in &r.fallers {
                falling = falling.child(
                    row()
                        .w_full()
                        .justify_between()
                        .radius(10.0)
                        .bg(TILE_BG)
                        .pad(8.0, 12.0, 8.0, 12.0)
                        .child(text(m.name.clone(), bold(13.0, INK).lines(1)))
                        .child(text(format!("#{} → #{}", m.previous_rank, m.rank), font(12.0, FALL_COLOR).lines(1))),
                );
            }
            cols = cols.child(falling);
        }
        root = root.child(slide(moves.child(cols)));
    }

    // 4. Discoveries
    if r.new_artists_count > 0 {
        let pct = (r.new_artists_count as f32 / r.unique_artists.max(1) as f32 * 100.0).round() as i32;
        let mut disc = col()
            .gap(10.0)
            .child(eyebrow("YOU DISCOVERED"))
            .child(
                row()
                    .align_end()
                    .gap(12.0)
                    .child(text(format!("{}", r.new_artists_count), bold(44.0, INK).lines(1)))
                    .child(text(format!("new artists ({pct}% of everything you played)"), font(14.0, INK_2)).pad(0.0, 0.0, 8.0, 0.0)),
            );
        if !r.top_new_artists.is_empty() {
            let mut list = col().w_full().gap(6.0);
            for (i, a) in r.top_new_artists.iter().enumerate() {
                list = list.child(
                    row()
                        .w_full()
                        .align_center()
                        .gap(10.0)
                        .radius(10.0)
                        .bg(TILE_BG)
                        .pad(7.0, 12.0, 7.0, 10.0)
                        .child(text_raw(format!("{:02}", i + 1), font(12.0, if i == 0 { ACCENT } else { INK_3 }).lines(1)).w(22.0).no_shrink())
                        .child(recap_thumb(covers, a.thumbnail_url.as_deref(), 32.0, 999.0))
                        .child(div().grow(1.0).min_w(0.0).child(text(a.name.clone(), bold(13.5, INK).lines(1))))
                        .child(text(format!("{} plays", a.count), font(12.0, INK_2).lines(1))),
                );
            }
            disc = disc.child(list);
        }
        root = root.child(slide(disc));
    }

    // 5. Day by Day (12-month bars + busiest day + streak + longest break)
    let rhythm = col()
        .gap(12.0)
        .child(eyebrow("DAY BY DAY"))
        .child(
            row()
                .align_end()
                .gap(10.0)
                .child(text(r.busiest_month_name(), bold(32.0, INK).lines(1)))
                .child(text(format!("was your busiest month ({} plays)", r.months[r.busiest_month]), font(14.0, INK_2)).pad(0.0, 0.0, 6.0, 0.0)),
        )
        .child(months_bars(r.months, r.busiest_month));
    let mut facts = col().w_full().gap(6.0);
    if let Some((bd, bc)) = r.busiest_day {
        facts = facts.child(dl_row("Busiest day", format!("{} ({bc} plays)", format_short_date(bd))));
    }
    if let Some(st) = &r.longest_streak {
        facts = facts.child(dl_row(
            "Longest streak",
            format!("{} day{} ({} – {})", st.length, if st.length == 1 { "" } else { "s" }, format_short_date(st.start), format_short_date(st.end)),
        ));
    }
    if let Some(br) = &r.longest_break {
        facts = facts.child(dl_row(
            "Longest break",
            format!("{} day{} of silence ({} – {})", br.length, if br.length == 1 { "" } else { "s" }, format_short_date(br.start), format_short_date(br.end)),
        ));
    }
    root = root.child(slide(rhythm.child(facts)));

    // 6. Around the Clock (Listener type + 7x24 Weekday × Hour punchcard)
    let hour_str = hour_label(r.top_hour);
    let clock = col()
        .gap(12.0)
        .child(eyebrow("AROUND THE CLOCK"))
        .child(
            row()
                .align_end()
                .gap(12.0)
                .child(text(r.listener_type(), bold(32.0, INK).lines(1)))
                .child(text(format!("Most active on {}s around {hour_str}", r.top_weekday_name()), font(14.0, INK_2)).pad(0.0, 0.0, 6.0, 0.0)),
        )
        .child(punchcard(ui, &r.week_hours));
    root = root.child(slide(clock));

    // 7. In the Zone (Sessions + Artist / Album / Track consecutive runs)
    let mut zone = col().gap(10.0).child(eyebrow("IN THE ZONE"));
    if let Some(ls) = &r.longest_session {
        zone = zone.child(text(
            format!("{} plays in a row", ls.count),
            bold(30.0, INK),
        ));
        zone = zone.child(text(
            format!(
                "Longest session on {} lasting {}.",
                format_short_date(ls.start.date()),
                format_short_duration(ls.duration_ms)
            ),
            font(13.5, INK_2),
        ));
    }
    let mut zlist = col().w_full().gap(6.0).child(dl_row(
        "Sessions",
        format!("{} total · {:.1} plays on average", r.sessions_count, r.average_session),
    ));
    if let Some(run) = &r.artist_run {
        zlist = zlist.child(dl_row(
            "Artist streak",
            format!("{}× {} in a row ({})", run.count, run.name, format_short_date(run.date)),
        ));
    }
    if let Some(run) = &r.album_run {
        zlist = zlist.child(dl_row(
            "Album streak",
            format!("{} tracks of {} in a row ({})", run.count, run.name, format_short_date(run.date)),
        ));
    }
    if let Some(run) = &r.track_run {
        zlist = zlist.child(dl_row(
            "On repeat",
            format!("{}× {} in a row ({})", run.count, run.name, format_short_date(run.date)),
        ));
    }
    root = root.child(slide(zone.child(zlist)));

    // 8. Your Year in Words
    if !r.words.is_empty() {
        let top_w = &r.words[0];
        let mut cloud = row().w_full().gap(8.0);
        let mut row2 = row().w_full().gap(8.0);
        for (i, w) in r.words.iter().take(12).enumerate() {
            let chip = row()
                .radius(999.0)
                .bg(if i == 0 { ACCENT.with_alpha(0.16) } else { TILE_BG })
                .stroke(1.0, if i == 0 { ACCENT.with_alpha(0.45) } else { CARD_BORDER })
                .pad(7.0, 14.0, 7.0, 14.0)
                .gap(6.0)
                .align_center()
                .child(text(w.word.clone(), if i == 0 { bold(14.0, ACCENT).lines(1) } else { font(13.0, INK).lines(1) }))
                .child(text(format!("{}", w.count), font(11.0, INK_3).lines(1)));
            if i < 6 {
                cloud = cloud.child(chip);
            } else {
                row2 = row2.child(chip);
            }
        }
        let mut words_col = col()
            .gap(10.0)
            .child(eyebrow("YOUR YEAR IN WORDS"))
            .child(text(format!("\"{}\"", top_w.word), bold(32.0, INK)))
            .child(text(format!("appeared in {} of your track titles.", top_w.count), font(13.5, INK_2)))
            .child(cloud);
        if r.words.len() > 6 {
            words_col = words_col.child(row2);
        }
        root = root.child(slide(words_col));
    }

    (root, action)
}

fn mini_top_col<'a>(
    heading: &'static str,
    items: &[RecapItem],
    footer: String,
    circle: bool,
    covers: &mut Covers<'_>,
) -> El<'a> {
    let mut c = col()
        .w_full()
        .gap(8.0)
        .child(text(heading, font(11.0, INK_3)));
    for (i, item) in items.iter().take(5).enumerate() {
        c = c.child(
            row()
                .w_full()
                .align_center()
                .gap(8.0)
                .child(text_raw(format!("{:02}", i + 1), font(11.5, if i == 0 { ACCENT } else { INK_3 }).lines(1)).w(20.0).no_shrink())
                .child(recap_thumb(covers, item.thumbnail_url.as_deref(), 30.0, if circle { 999.0 } else { 6.0 }))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(item.name.clone(), bold(12.5, INK).lines(1)))
                        .child(if let Some(sub) = &item.sub {
                            text(sub.clone(), font(10.5, INK_3).lines(1))
                        } else {
                            div()
                        }),
                )
                .child(text(format!("{}", item.count), font(11.5, INK_2).lines(1))),
        );
    }
    c.child(text(footer, font(11.0, INK_3)).pad(2.0, 0.0, 0.0, 0.0))
}

fn months_bars<'a>(months: [usize; 12], peak: usize) -> El<'a> {
    let max_v = months.iter().copied().max().unwrap_or(1).max(1) as f32;
    paint(move |p, rect| {
        let top = rect.y + 8.0;
        let bottom = rect.y + rect.h - 20.0;
        let chart_h = (bottom - top).max(1.0);
        let slot = rect.w / 12.0;
        let bar_w = (slot * 0.56).min(36.0);
        p.scene.fill(Rect::new(rect.x, bottom, rect.w, 1.0), 0.0, GRID);
        let ax = font(11.0, INK_3);
        for (i, &v) in months.iter().enumerate() {
            let h = (v as f32 / max_v) * chart_h;
            let bx = rect.x + slot * i as f32 + (slot - bar_w) * 0.5;
            if h > 1.0 {
                let col = if i == peak { ACCENT } else { BAR_REST };
                p.scene.fill(Rect::new(bx, bottom - h, bar_w, h), 4.0, col);
                let sq = h.min(4.0);
                p.scene.fill(Rect::new(bx, bottom - sq, bar_w, sq), 0.0, col);
            }
            let lbl = month_short_name(i as u32 + 1);
            let (tw, _) = p.text.measure(lbl, &ax);
            p.scene.text(p.text, lbl, rect.x + slot * i as f32 + (slot - tw) * 0.5, bottom + 4.0, &ax);
        }
    })
    .w_full()
    .h(120.0)
}

fn punchcard<'a>(ui: &mut Ui, week_hours: &[usize]) -> El<'a> {
    let chart_id = id("recap-punchcard");
    let max_v = week_hours.iter().copied().max().unwrap_or(1).max(1) as f32;
    let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let hovered = ui.rect(chart_id).and_then(|r| {
        let (px, py) = ui.input.pointer?;
        if !r.contains(px, py) {
            return None;
        }
        let left = r.x + 36.0;
        if px < left {
            return None;
        }
        let cw = (r.w - 36.0) / 24.0;
        let ch = (r.h - 20.0) / 7.0;
        let hr = ((px - left) / cw).floor() as isize;
        let wd = ((py - r.y) / ch).floor() as isize;
        if !(0..24).contains(&hr) || !(0..7).contains(&wd) {
            return None;
        }
        let cnt = week_hours.get(wd as usize * 24 + hr as usize).copied().unwrap_or(0);
        Some((wd as usize, hr as usize, cnt))
    });

    let tip = hovered.map(|(wd, hr, cnt)| {
        format!("{} {} · {cnt} play{}", days[wd], hour_label(hr), if cnt == 1 { "" } else { "s" })
    });
    let data = week_hours.to_vec();

    col()
        .w_full()
        .gap(8.0)
        .child(
            paint(move |p, rect| {
                let left = rect.x + 36.0;
                let gw = (rect.w - 36.0).max(1.0);
                let gh = (rect.h - 20.0).max(1.0);
                let cw = gw / 24.0;
                let ch = gh / 7.0;
                let lbl_style = font(10.5, INK_3);
                for wd in 0..7usize {
                    let y = rect.y + wd as f32 * ch;
                    p.scene.text(p.text, days[wd], rect.x, y + (ch - 12.0) * 0.5, &lbl_style);
                    for hr in 0..24usize {
                        let cnt = data.get(wd * 24 + hr).copied().unwrap_or(0);
                        let x = left + hr as f32 * cw;
                        let pad = 2.0_f32;
                        let size = (cw.min(ch) - pad * 2.0).max(4.0);
                        let color = if cnt == 0 {
                            PUNCH_EMPTY
                        } else {
                            let t = (cnt as f32 / max_v).sqrt().clamp(0.2, 1.0);
                            Color::hex(0x1B3817).lerp(ACCENT, t)
                        };
                        p.scene.fill(
                            Rect::new(x + (cw - size) * 0.5, y + (ch - size) * 0.5, size, size),
                            3.0,
                            color,
                        );
                    }
                }
                for hr in (0..24).step_by(6) {
                    let lbl = hour_label(hr);
                    let x = left + hr as f32 * cw;
                    p.scene.text(p.text, &lbl, x, rect.y + gh + 4.0, &lbl_style);
                }
            })
            .id(chart_id)
            .w_full()
            .h(182.0),
        )
        .child(text(
            tip.unwrap_or_else(|| "Hover any cell to inspect your weekday × hour rhythm".to_string()),
            font(11.5, if hovered.is_some() { ACCENT } else { INK_3 }),
        ))
}

fn hour_label(h: usize) -> String {
    let (h12, s) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{h12}{s}")
}
