// Last.fm / stats.fm-style desktop listening stats dashboard
// design is the hero: bento overview, podium leaderboards, activity heatmap, genre donut & live scrobble feed
// logics are the nerves: instant timeframe switching, plays/time sorting, one-click play & artist navigation

use crate::backend::{Backend, CollectionId};
use crate::gfx::{Color, Fill, ImageId, Rect, Scene};
use crate::pages::{Covers, Opened};
use crate::theme::{bold, font, SURFACE_HOVER};
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, text_raw, El, Id, Ui};
use crate::widgets::{hover, text_field, TextFieldOpts};
use mochy_core::recap::YearRecap;
use mochy_core::stats::{
    format_hours_decimal, format_relative_time, format_short_duration, genre_shares,
    month_short_name, now_epoch_ms, today_local, GenreShare, HeatmapDay, ListeningStats, NaiveDate,
    RecentPlay, StatAlbum, StatArtist, StatSong, StatsKind, StatsRange,
};
use mochy_core::youtube::models::SongItem;
use std::collections::{HashMap, HashSet};

// crisp dark surface hierarchy with subtle borders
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
const BAR_REST: Color = Color::hex(0x343434);
const HEAT_EMPTY: Color = Color::hex(0x191919);

// CVD-safe categorical genre palette
const GENRE_COLORS: [Color; 5] = [
    Color::hex(0x3987E5),
    Color::hex(0xD95926),
    Color::hex(0x199E70),
    Color::hex(0xC98500),
    Color::hex(0xD55181),
];
const GENRE_OTHER: Color = Color::hex(0x5A5A5A);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsTab {
    Overview,
    Tracks,
    Artists,
    Albums,
    Genres,
    Insights,
    Recent,
    Recap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Time,
    Plays,
}

#[derive(Clone, Debug)]
pub enum GenreState {
    Loading,
    Unavailable,
    Ready(Vec<GenreShare>),
}

pub enum StatsAction {
    RangeChanged(StatsRange),
    PlaySong(SongItem),
    OpenArtist(String, String),
    OpenAlbum(Opened),
    LoadRecap(i32),
    SwitchTab(StatsTab),
    ExportCsv,
    ExportJson,
}

pub struct StatsPage {
    pub range: StatsRange,
    pub tab: StatsTab,
    pub sort: SortBy,
    pub stats: Option<ListeningStats>,
    pub available: HashSet<StatsRange>,
    pub first_day: Option<NaiveDate>,
    pub genres: GenreState,
    pub track_years: HashMap<String, i32>,
    pub selected_decade: Option<usize>,
    pub selected_day: Option<NaiveDate>,
    pub selected_genre: Option<usize>,
    pub filter_query: String,
    pub list_limit: usize, // 0 = show all
    last_month_year: i32,
    last_month: u32,
    pub years_loading: bool,
    year_batches_left: u8,
    pub recap: Option<YearRecap>,
    pub recap_year: i32,
    pub recap_loading: bool,
    pub loading: bool,
    pub loaded_once: bool,
    pub insights: crate::pages::stats_insights::InsightsState,
}

impl Default for StatsPage {
    fn default() -> Self {
        let today = today_local();
        let initial_cal = StatsRange::month_of(today);
        Self {
            range: StatsRange::days30(),
            tab: StatsTab::Overview,
            sort: SortBy::Time,
            stats: None,
            available: HashSet::new(),
            first_day: None,
            genres: GenreState::Loading,
            track_years: HashMap::new(),
            selected_decade: None,
            selected_day: None,
            selected_genre: None,
            filter_query: String::new(),
            list_limit: 50,
            last_month_year: initial_cal.year,
            last_month: initial_cal.month,
            years_loading: false,
            year_batches_left: 4,
            recap: None,
            recap_year: initial_cal.year,
            recap_loading: false,
            loading: false,
            loaded_once: false,
            insights: crate::pages::stats_insights::InsightsState::default(),
        }
    }
}

impl StatsPage {
    pub fn ensure_loaded(&mut self, backend: &Backend) {
        if !self.loaded_once && !self.loading {
            self.request(backend, self.range);
        }
    }

    pub fn request(&mut self, backend: &Backend, range: StatsRange) {
        if range.kind == StatsKind::Month {
            self.last_month_year = range.year;
            self.last_month = range.month;
        }
        self.range = range;
        self.loading = true;
        self.loaded_once = true;
        self.genres = GenreState::Loading;
        backend.stats(range);
    }

    pub fn accept_stats(
        &mut self,
        backend: &Backend,
        stats: ListeningStats,
        available: HashSet<StatsRange>,
        first_day: Option<NaiveDate>,
    ) {
        let artists: Vec<String> = stats.top_artists.iter().map(|a| a.name.clone()).collect();
        let tracks_for_years: Vec<(String, String, String)> = stats
            .top_songs
            .iter()
            .take(40)
            .map(|s| (s.id.clone(), s.title.clone(), s.artist_name.clone()))
            .collect();
        self.range = stats.range;
        self.available = available;
        self.first_day = first_day;
        self.loading = false;
        if artists.is_empty() {
            self.genres = GenreState::Unavailable;
        } else {
            self.genres = GenreState::Loading;
            backend.stats_genres(artists);
        }
        if !tracks_for_years.is_empty() {
            self.years_loading = true;
            self.year_batches_left = 4;
            backend.stats_years(tracks_for_years);
        }
        self.stats = Some(stats);
    }

    pub fn accept_genres(&mut self, known: HashMap<String, String>) {
        let Some(stats) = &self.stats else {
            self.genres = GenreState::Unavailable;
            return;
        };
        let shares = genre_shares(&stats.top_artists, &known);
        self.genres = if shares.is_empty() {
            GenreState::Unavailable
        } else {
            GenreState::Ready(shares)
        };
    }

    pub fn accept_years(&mut self, known: HashMap<String, i32>, backend: &Backend) {
        let grew = known.len() > self.track_years.len();
        self.track_years = known;
        self.years_loading = false;
        // progressively fetch remaining top track release years live in the background
        if grew && self.year_batches_left > 0 {
            if let Some(s) = &self.stats {
                let missing: Vec<(String, String, String)> = s
                    .top_songs
                    .iter()
                    .take(40)
                    .filter(|t| !self.track_years.contains_key(&t.id))
                    .map(|t| (t.id.clone(), t.title.clone(), t.artist_name.clone()))
                    .collect();
                if !missing.is_empty() {
                    self.year_batches_left -= 1;
                    self.years_loading = true;
                    backend.stats_years(missing);
                }
            }
        }
    }

    pub fn request_recap(&mut self, backend: &Backend, year: i32) {
        self.recap_year = year;
        self.recap_loading = true;
        backend.year_recap(year);
    }

    pub fn accept_recap(&mut self, recap: YearRecap) {
        self.recap_year = recap.year;
        self.recap_loading = false;
        self.recap = Some(recap);
    }
}

pub fn view<'a>(
    page: &mut StatsPage,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    content_x: f32,
    gutter: f32,
    (width, _height): (f32, f32),
) -> (El<'a>, Option<StatsAction>) {
    let mut action: Option<StatsAction> = None;
    let wide = width >= 980.0;

    let mut root = col()
        .scroll_y(id("stats-scroll"))
        .w_full()
        .h_full()
        .pad(26.0, content_x + gutter, 120.0, content_x);

    // --- Header: Title + Timeframe Pills + Sort Toggle ---
    let timeframes: [(StatsKind, &'static str, StatsRange); 6] = [
        (StatsKind::Days7, "7D", StatsRange::days7()),
        (StatsKind::Days30, "30D", StatsRange::days30()),
        (StatsKind::Days90, "3M", StatsRange::days90()),
        (StatsKind::Days180, "6M", StatsRange::days180()),
        (StatsKind::Days365, "1Y", StatsRange::days365()),
        (StatsKind::AllTime, "All", StatsRange::all_time()),
    ];

    let mut tf_bar = row()
        .radius(999.0)
        .bg(CHIP_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(3.0, 3.0, 3.0, 3.0)
        .gap(2.0);
    for (i, (kind, lbl, target)) in timeframes.iter().enumerate() {
        let pid = id_at("stats-tf", i);
        let active = page.range.kind == *kind;
        if ui.clicked(pid) && (!active || page.range.offset > 0) {
            action = Some(StatsAction::RangeChanged(*target));
        }
        let lit = hover(ui, pid);
        tf_bar = tf_bar.child(
            row()
                .id(pid)
                .radius(999.0)
                .bg(if active {
                    CHIP_ACTIVE
                } else {
                    Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.45)
                })
                .pad(6.0, 12.0, 6.0, 12.0)
                .child(text(
                    *lbl,
                    font(12.5, if active { INK } else { INK_2 }).lines(1),
                )),
        );
    }

    let sort_time_id = id("stats-sort-time");
    let sort_plays_id = id("stats-sort-plays");
    if ui.clicked(sort_time_id) {
        page.sort = SortBy::Time;
    }
    if ui.clicked(sort_plays_id) {
        page.sort = SortBy::Plays;
    }
    let sort_bar = row()
        .radius(999.0)
        .bg(CHIP_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(3.0, 3.0, 3.0, 3.0)
        .gap(2.0)
        .child(seg_pill(ui, sort_time_id, "Time", page.sort == SortBy::Time))
        .child(seg_pill(ui, sort_plays_id, "Plays", page.sort == SortBy::Plays));

    let subtitle = match &page.stats {
        Some(s) => format!(
            "{}  ·  {} – {}",
            page.range.label(),
            short_date(s.period_start),
            short_date(s.period_end)
        ),
        None => page.range.label(),
    };

    // prev / next stepper for the currently selected timeframe (e.g. 7D: Dec 19 – Dec 25 -> Dec 12 – Dec 18)
    let today_now = today_local();
    let is_all = page.range.kind == StatsKind::AllTime;
    let shifted = page.range.offset > 0;
    let prev_range = page.range.previous();
    let next_range = page.range.next();
    let can_prev = !is_all
        && page
            .first_day
            .map(|d| prev_range.end_exclusive_for(today_now) > d)
            .unwrap_or(true);
    let can_next = !is_all && shifted;

    let cal_prev_id = id("stats-cal-prev");
    let cal_lbl_id = id("stats-cal-label");
    let cal_next_id = id("stats-cal-next");
    if ui.clicked(cal_prev_id) && can_prev {
        action = Some(StatsAction::RangeChanged(prev_range));
    }
    if ui.clicked(cal_next_id) && can_next {
        action = Some(StatsAction::RangeChanged(next_range));
    }
    if ui.clicked(cal_lbl_id) && shifted {
        action = Some(StatsAction::RangeChanged(page.range.latest()));
    }

    let step_start = page.range.start_for(today_now, page.first_day);
    let step_end = page
        .range
        .end_exclusive_for(today_now)
        .pred_opt()
        .unwrap_or(step_start);
    let step_label = if is_all {
        "All time".to_string()
    } else {
        format!("{} – {}", short_date(step_start), short_date(step_end))
    };

    let cal_jumper = row()
        .radius(999.0)
        .bg(if shifted { CHIP_ACTIVE } else { CHIP_BG })
        .stroke(1.0, if shifted { ACCENT.with_alpha(0.45) } else { CARD_BORDER })
        .pad(3.0, 4.0, 3.0, 4.0)
        .gap(2.0)
        .align_center()
        .child(
            row()
                .id(cal_prev_id)
                .size(24.0, 24.0)
                .radius(999.0)
                .center()
                .opacity(if can_prev { 1.0 } else { 0.3 })
                .child(icon("arrowLeft", 12.0, INK_2)),
        )
        .child(
            row()
                .id(cal_lbl_id)
                .radius(999.0)
                .pad(3.0, 8.0, 3.0, 8.0)
                .child(text(
                    step_label,
                    font(12.0, if shifted { ACCENT } else { INK_2 }).lines(1),
                )),
        )
        .child(
            row()
                .id(cal_next_id)
                .size(24.0, 24.0)
                .radius(999.0)
                .center()
                .opacity(if can_next { 1.0 } else { 0.3 })
                .child(icon("arrowRight", 12.0, INK_2)),
        );

    let exp_csv_id = id("stats-export-csv");
    let exp_json_id = id("stats-export-json");
    if ui.clicked(exp_csv_id) {
        action = Some(StatsAction::ExportCsv);
    }
    if ui.clicked(exp_json_id) {
        action = Some(StatsAction::ExportJson);
    }
    let export_bar = row()
        .radius(999.0)
        .bg(CHIP_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(3.0, 4.0, 3.0, 4.0)
        .gap(2.0)
        .child(seg_pill(ui, exp_csv_id, "CSV", false))
        .child(seg_pill(ui, exp_json_id, "JSON", false));

    let header = row()
        .w_full()
        .justify_between()
        .align_center()
        .gap(16.0)
        .child(
            col()
                .gap(2.0)
                .child(text("Stats", bold(38.0, INK).lines(1)))
                .child(text(subtitle, font(13.0, INK_3).lines(1))),
        )
        .child(row().align_center().gap(8.0).child(tf_bar).child(cal_jumper));

    root = root.child(header);

    // --- Sub-Tab Navigation Bar + right-aligned Sort & Export controls (never clips off-screen!) ---
    let tabs: [(StatsTab, &'static str); 8] = [
        (StatsTab::Overview, "Overview"),
        (StatsTab::Tracks, "Tracks"),
        (StatsTab::Artists, "Artists"),
        (StatsTab::Albums, "Albums"),
        (StatsTab::Genres, "Genres"),
        (StatsTab::Insights, "Insights"),
        (StatsTab::Recent, "Recent"),
        (StatsTab::Recap, "Recap"),
    ];
    let mut tab_left = row().gap(6.0).align_center();
    for (i, (t, lbl)) in tabs.iter().enumerate() {
        let tid = id_at("stats-tab", i);
        let active = page.tab == *t;
        if ui.clicked(tid) {
            page.tab = *t;
            if *t == StatsTab::Recap && page.recap.is_none() && !page.recap_loading {
                action = Some(StatsAction::LoadRecap(page.recap_year));
            }
        }
        let lit = hover(ui, tid);
        tab_left = tab_left.child(
            row()
                .id(tid)
                .radius(10.0)
                .bg(if active {
                    ACCENT.with_alpha(0.14)
                } else {
                    CHIP_BG.with_alpha(lit * 0.7)
                })
                .stroke(
                    1.0,
                    if active {
                        ACCENT.with_alpha(0.45)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .pad(7.0, 14.0, 7.0, 14.0)
                .child(text(
                    *lbl,
                    if active {
                        bold(13.0, ACCENT).lines(1)
                    } else {
                        font(13.0, INK_2).lines(1)
                    },
                )),
        );
    }
    let tab_row = row()
        .w_full()
        .justify_between()
        .align_center()
        .gap(10.0)
        .pad(18.0, 0.0, 18.0, 0.0)
        .child(tab_left)
        .child(row().align_center().gap(8.0).child(sort_bar).child(export_bar));
    root = root.child(tab_row);

    // --- Loading / Empty states ---
    let Some(stats) = page.stats.as_ref() else {
        root = root.child(card(
            text("Loading listening stats…", font(14.0, INK_3)),
        ));
        return (root, action);
    };

    if stats.is_empty() {
        root = root.child(card(
            col()
                .gap(6.0)
                .child(text(
                    format!("No plays recorded in {}", page.range.label()),
                    bold(18.0, INK),
                ))
                .child(text(
                    "Try a wider timeframe like 1Y or All, or play a few songs to populate your dashboard.",
                    font(13.0, INK_3),
                )),
        ));
        return (root, action);
    }

    // --- KPI Hero Strip (shown on Overview) ---
    let mut songs_sorted = stats.top_songs.clone();
    let mut artists_sorted = stats.top_artists.clone();
    let mut albums_sorted = stats.top_albums.clone();
    match page.sort {
        SortBy::Time => {
            songs_sorted.sort_by(|a, b| b.play_time_ms.cmp(&a.play_time_ms).then_with(|| b.plays.cmp(&a.plays)));
            artists_sorted.sort_by(|a, b| b.play_time_ms.cmp(&a.play_time_ms).then_with(|| b.plays.cmp(&a.plays)));
            albums_sorted.sort_by(|a, b| b.play_time_ms.cmp(&a.play_time_ms).then_with(|| b.plays.cmp(&a.plays)));
        }
        SortBy::Plays => {
            songs_sorted.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));
            artists_sorted.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));
            albums_sorted.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.play_time_ms.cmp(&a.play_time_ms)));
        }
    }

    match page.tab {
        StatsTab::Overview => {
            // Section 1: KPI Strip + Quick Facts
            root = root.child(kpi_strip(stats));
            root = root.child(crate::pages::stats_visuals::quick_facts(stats));

            // Section 2: Top Rankings (2 equal columns: Top Artists & Top Tracks)
            let (artists_el, a_act) = overview_artists(&artists_sorted, page.sort, ui, covers);
            if a_act.is_some() {
                action = a_act;
            }
            let (tracks_el, t_act) = overview_tracks(&songs_sorted, page.sort, ui, covers);
            if t_act.is_some() {
                action = t_act;
            }
            if wide {
                root = root.child(
                    row()
                        .w_full()
                        .gap(14.0)
                        .pad(0.0, 0.0, 14.0, 0.0)
                        .align_start()
                        .child(div().grow(1.0).min_w(0.0).child(artists_el))
                        .child(div().grow(1.0).min_w(0.0).child(tracks_el)),
                );
            } else {
                root = root
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(artists_el))
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(tracks_el));
            }

            // Section 3: Listening Patterns (full-width Heatmap, Cumulative Growth Curve, then 2-col Polar Clock & Weekly Rhythm)
            if !stats.heatmap.is_empty() {
                let (hm_el, hm_act) = heatmap_card(ui, covers, &stats.heatmap, &mut page.selected_day);
                if hm_act.is_some() {
                    action = hm_act;
                }
                root = root.child(
                    div()
                        .w_full()
                        .pad(0.0, 0.0, 14.0, 0.0)
                        .child(hm_el),
                );
            }
            if let Some(cum_el) = crate::pages::stats_visuals::cumulative_growth_curve(ui, stats) {
                root = root.child(cum_el);
            }
            let pol_el = crate::pages::stats_visuals::polar_listening_clock(ui, stats);
            let wk_el = weekly_rhythm_card(ui, stats);
            if wide {
                root = root.child(
                    row()
                        .w_full()
                        .gap(14.0)
                        .pad(0.0, 0.0, 14.0, 0.0)
                        .align_start()
                        .child(div().grow(1.0).min_w(0.0).child(pol_el))
                        .child(div().grow(1.0).min_w(0.0).child(wk_el)),
                );
            } else {
                root = root
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(pol_el))
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(wk_el));
            }

            // Section 4: Taste & Discovery (2-col Decade & Ratio, then 2-col Genres & Top Albums)
            let (dec_el, dec_act) = crate::pages::stats_visuals::music_by_decade(
                ui,
                covers,
                stats,
                &page.track_years,
                page.years_loading,
                &mut page.selected_decade,
            );
            if dec_act.is_some() {
                action = dec_act;
            }
            let (rat_el, rat_act) = crate::pages::stats_visuals::music_ratio(ui, stats);
            if rat_act.is_some() {
                action = rat_act;
            }
            if wide {
                root = root.child(
                    row()
                        .w_full()
                        .gap(14.0)
                        .pad(0.0, 0.0, 14.0, 0.0)
                        .align_start()
                        .child(div().grow(1.0).min_w(0.0).child(dec_el))
                        .child(div().grow(1.0).min_w(0.0).child(rat_el)),
                );
            } else {
                root = root
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(dec_el))
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(rat_el));
            }

            let (g_card, g_act) = genre_mini_card(ui, &page.genres);
            if g_act.is_some() {
                action = g_act;
            }
            let (alb_card, alb_act) = albums_mini_card(&albums_sorted, page.sort, ui, covers);
            if alb_act.is_some() {
                action = alb_act;
            }
            if wide {
                root = root.child(
                    row()
                        .w_full()
                        .gap(14.0)
                        .pad(0.0, 0.0, 14.0, 0.0)
                        .align_start()
                        .child(div().grow(1.0).min_w(0.0).child(g_card))
                        .child(div().grow(1.0).min_w(0.0).child(alb_card)),
                );
            } else {
                root = root
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(g_card))
                    .child(div().w_full().pad(0.0, 0.0, 14.0, 0.0).child(alb_card));
            }

            // Section 5: Highlights strip (On Repeat, New Finds, Longest Session, Biggest Day)
            let (hl_el, hl_act) = highlights_strip(ui, stats, covers);
            if hl_act.is_some() {
                action = hl_act;
            }
            root = root.child(hl_el);

            // Section 6: Anniversaries · Since first play
            if let Some((ann_el, ann_act)) = crate::pages::stats_visuals::anniversaries_card(ui, covers, stats) {
                if ann_act.is_some() {
                    action = ann_act;
                }
                root = root.child(ann_el);
            }
        }

        StatsTab::Tracks => {
            let (search_el, _, _) = text_field(
                ui,
                id("stats-filter-tracks"),
                &mut page.filter_query,
                TextFieldOpts {
                    placeholder: "Filter tracks or artists…",
                    max_len: 120,
                    icon: Some("search"),
                    clearable: true,
                    height: 36.0,
                    radius: 18.0,
                    px: 14.0,
                    icon_size: 14.0,
                    border: true,
                    font_size: 13.0,
                    bg: Some(CARD_BG),
                    ..TextFieldOpts::default()
                },
            );
            let limit_bar = limit_switcher(ui, &mut page.list_limit);
            root = root.child(
                row()
                    .w_full()
                    .justify_between()
                    .align_center()
                    .gap(12.0)
                    .pad(0.0, 0.0, 12.0, 0.0)
                    .child(div().grow(1.0).max_w(420.0).child(search_el))
                    .child(limit_bar),
            );
            let (el, picked) = tracks_tab(&songs_sorted, &page.filter_query, page.list_limit, page.sort, wide, ui, covers);
            if let Some(s) = picked {
                action = Some(StatsAction::PlaySong(s));
            }
            root = root.child(el);
        }

        StatsTab::Artists => {
            let (search_el, _, _) = text_field(
                ui,
                id("stats-filter-artists"),
                &mut page.filter_query,
                TextFieldOpts {
                    placeholder: "Filter artists…",
                    max_len: 120,
                    icon: Some("search"),
                    clearable: true,
                    height: 36.0,
                    radius: 18.0,
                    px: 14.0,
                    icon_size: 14.0,
                    border: true,
                    font_size: 13.0,
                    bg: Some(CARD_BG),
                    ..TextFieldOpts::default()
                },
            );
            let limit_bar = limit_switcher(ui, &mut page.list_limit);
            root = root.child(
                row()
                    .w_full()
                    .justify_between()
                    .align_center()
                    .gap(12.0)
                    .pad(0.0, 0.0, 12.0, 0.0)
                    .child(div().grow(1.0).max_w(420.0).child(search_el))
                    .child(limit_bar),
            );
            let (el, picked) = artists_tab(&artists_sorted, &page.filter_query, page.list_limit, page.sort, wide, ui, covers);
            if let Some((aid, aname)) = picked {
                action = Some(StatsAction::OpenArtist(aid, aname));
            }
            root = root.child(el);
        }

        StatsTab::Albums => {
            let (search_el, _, _) = text_field(
                ui,
                id("stats-filter-albums"),
                &mut page.filter_query,
                TextFieldOpts {
                    placeholder: "Filter albums or artists…",
                    max_len: 120,
                    icon: Some("search"),
                    clearable: true,
                    height: 36.0,
                    radius: 18.0,
                    px: 14.0,
                    icon_size: 14.0,
                    border: true,
                    font_size: 13.0,
                    bg: Some(CARD_BG),
                    ..TextFieldOpts::default()
                },
            );
            let limit_bar = limit_switcher(ui, &mut page.list_limit);
            root = root.child(
                row()
                    .w_full()
                    .justify_between()
                    .align_center()
                    .gap(12.0)
                    .pad(0.0, 0.0, 12.0, 0.0)
                    .child(div().grow(1.0).max_w(420.0).child(search_el))
                    .child(limit_bar),
            );
            let (el, alb_act) = albums_tab(&albums_sorted, &page.filter_query, page.list_limit, page.sort, wide, ui, covers);
            if alb_act.is_some() {
                action = alb_act;
            }
            root = root.child(el);
        }

        StatsTab::Genres => {
            let (el, g_act) = genres_tab(ui, covers, &page.genres, &songs_sorted, &mut page.selected_genre, wide);
            if g_act.is_some() {
                action = g_act;
            }
            root = root.child(el);
        }

        StatsTab::Insights => {
            let (ins_el, ins_act) =
                crate::pages::stats_insights::view(ui, stats, &mut page.insights, wide);
            if ins_act.is_some() {
                action = ins_act;
            }
            root = root.child(ins_el);
        }

        StatsTab::Recent => {
            let (search_el, _, _) = text_field(
                ui,
                id("stats-filter-recent"),
                &mut page.filter_query,
                TextFieldOpts {
                    placeholder: "Filter recent scrobbles…",
                    max_len: 120,
                    icon: Some("search"),
                    clearable: true,
                    height: 36.0,
                    radius: 18.0,
                    px: 14.0,
                    icon_size: 14.0,
                    border: true,
                    font_size: 13.0,
                    bg: Some(CARD_BG),
                    ..TextFieldOpts::default()
                },
            );
            let limit_bar = limit_switcher(ui, &mut page.list_limit);
            root = root.child(
                row()
                    .w_full()
                    .justify_between()
                    .align_center()
                    .gap(12.0)
                    .pad(0.0, 0.0, 12.0, 0.0)
                    .child(div().grow(1.0).max_w(420.0).child(search_el))
                    .child(limit_bar),
            );
            let (el, picked) = recent_tab(&stats.recent_plays, &page.filter_query, page.list_limit, ui, covers);
            if let Some(s) = picked {
                action = Some(StatsAction::PlaySong(s));
            }
            root = root.child(el);
        }

        StatsTab::Recap => {
            let (el, r_act) = crate::pages::stats_recap::view(
                page.recap.as_ref(),
                page.recap_year,
                wide,
                ui,
                covers,
            );
            if r_act.is_some() {
                action = r_act;
            }
            root = root.child(el);
        }
    }

    root = root.child(
        text(
            "100% local analytics · calculated on this computer from your play history.",
            font(11.0, INK_3),
        )
        .pad(16.0, 4.0, 0.0, 4.0),
    );

    (root, action)
}

// --- Shared small widgets ---

fn limit_switcher<'a>(ui: &mut Ui, limit: &mut usize) -> El<'a> {
    let opts: [(usize, &'static str); 5] = [
        (25, "25"),
        (50, "50"),
        (100, "100"),
        (250, "250"),
        (0, "All"),
    ];
    let mut bar = row()
        .radius(999.0)
        .bg(CHIP_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(3.0, 3.0, 3.0, 3.0)
        .gap(2.0);
    for (i, (val, lbl)) in opts.iter().enumerate() {
        let pid = id_at("stats-limit", i);
        let active = *limit == *val;
        if ui.clicked(pid) {
            *limit = *val;
        }
        let lit = hover(ui, pid);
        bar = bar.child(
            row()
                .id(pid)
                .radius(999.0)
                .bg(if active {
                    CHIP_ACTIVE
                } else {
                    Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.45)
                })
                .pad(5.0, 10.0, 5.0, 10.0)
                .child(text(
                    *lbl,
                    font(11.5, if active { ACCENT } else { INK_2 }).lines(1),
                )),
        );
    }
    bar
}

fn seg_pill<'a>(ui: &mut Ui, pid: Id, label: &'static str, active: bool) -> El<'a> {
    let lit = hover(ui, pid);
    row()
        .id(pid)
        .radius(999.0)
        .bg(if active {
            CHIP_ACTIVE
        } else {
            Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.45)
        })
        .pad(6.0, 12.0, 6.0, 12.0)
        .child(text(
            label,
            font(12.5, if active { INK } else { INK_2 }).lines(1),
        ))
}

fn card<'a>(content: El<'a>) -> El<'a> {
    col()
        .w_full()
        .radius(18.0)
        .bg(CARD_BG)
        .stroke(1.0, CARD_BORDER)
        .pad(18.0, 18.0, 18.0, 18.0)
        .child(content)
}

fn thumb_box<'a>(thumb: Option<ImageId>, w: f32, h: f32, radius: f32) -> El<'a> {
    match thumb {
        Some(img) => image(img).size(w, h).radius(radius).no_shrink(),
        None => div().size(w, h).radius(radius).bg(CHIP_BG).no_shrink(),
    }
}

fn share_bar<'a>(fraction: f32, accent: bool, height: f32) -> El<'a> {
    let pct = fraction.clamp(0.02, 1.0);
    let color = if accent { ACCENT } else { INK_2.with_alpha(0.55) };
    paint(move |p, rect| {
        p.scene.fill(rect, rect.h * 0.5, GRID);
        p.scene.fill(
            Rect::new(rect.x, rect.y, (rect.w * pct).max(2.0), rect.h),
            rect.h * 0.5,
            color,
        );
    })
    .w_full()
    .h(height)
}

fn metric_value(ms: i64, plays: usize, sort: SortBy) -> i64 {
    match sort {
        SortBy::Time => ms,
        SortBy::Plays => plays as i64,
    }
}

fn metric_label(ms: i64, plays: usize, sort: SortBy) -> (String, String) {
    match sort {
        SortBy::Time => (
            format_short_duration(ms),
            format!("{} play{}", plays, if plays == 1 { "" } else { "s" }),
        ),
        SortBy::Plays => (
            format!("{plays}"),
            format_short_duration(ms),
        ),
    }
}

// --- KPI Hero Strip ---

fn kpi_strip<'a>(s: &ListeningStats) -> El<'a> {
    let pct_delta = |cur: f64, prev: f64, prev_label: String| -> Option<(String, Color)> {
        if prev <= 0.0 {
            return None;
        }
        let pct = ((cur - prev) / prev * 100.0).round() as i64;
        if pct > 0 {
            Some((format!("↑ {pct}% vs. {prev_label}"), ACCENT))
        } else if pct < 0 {
            Some((format!("↓ {}% vs. {prev_label}", -pct), Color::hex(0xF87171)))
        } else {
            Some((format!("= 0% vs. {prev_label}"), INK_3))
        }
    };

    let time_sub = s.previous_total_ms.and_then(|p| {
        pct_delta(s.total_ms as f64, p as f64, format_short_duration(p))
    });
    let plays_sub = pct_delta(
        s.plays as f64,
        s.previous_plays as f64,
        format!("{}", s.previous_plays),
    )
    .or_else(|| Some(("recorded plays".into(), INK_3)));
    let tracks_sub = pct_delta(
        s.song_count as f64,
        s.previous_song_count as f64,
        format!("{}", s.previous_song_count),
    )
    .or_else(|| Some(("unique songs".into(), INK_3)));
    let artists_sub = pct_delta(
        s.artist_count as f64,
        s.previous_artist_count as f64,
        format!("{}", s.previous_artist_count),
    )
    .or_else(|| Some(("unique artists".into(), INK_3)));
    let albums_sub = pct_delta(
        s.album_count as f64,
        s.previous_album_count as f64,
        format!("{}", s.previous_album_count),
    )
    .or_else(|| Some(("unique albums".into(), INK_3)));

    let streak = s
        .habits
        .as_ref()
        .map(|h| h.longest_streak)
        .unwrap_or(0);

    let tile = |label: &'static str, value: String, sub: Option<(String, Color)>| -> El<'a> {
        let mut c = col()
            .grow(1.0)
            .min_w(0.0)
            .radius(16.0)
            .bg(CARD_BG)
            .stroke(1.0, CARD_BORDER)
            .pad(14.0, 16.0, 14.0, 16.0)
            .gap(4.0)
            .child(text(label, font(11.5, INK_3).lines(1)))
            .child(text(value, bold(24.0, INK).lines(1)));
        if let Some((txt, col)) = sub {
            c = c.child(text(txt, font(11.0, col).lines(1)));
        }
        c
    };

    row()
        .w_full()
        .gap(12.0)
        .pad(0.0, 0.0, 14.0, 0.0)
        .child(tile("Listening time", format_short_duration(s.total_ms), time_sub))
        .child(tile("Streams", format!("{}", s.plays), plays_sub))
        .child(tile("Tracks", format!("{}", s.song_count), tracks_sub))
        .child(tile("Artists", format!("{}", s.artist_count), artists_sub))
        .child(tile("Albums", format!("{}", s.album_count), albums_sub))
        .child(tile(
            "Best streak",
            format!("{streak}d"),
            s.habits.as_ref().map(|h| (format!("{}/{} active days", h.active_days, h.elapsed_days), INK_3)),
        ))
}

// --- Overview Top Pick Showcases ---

fn overview_artists<'a>(
    artists: &[StatArtist],
    sort: SortBy,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let best = artists
        .first()
        .map(|a| metric_value(a.play_time_ms, a.plays, sort))
        .unwrap_or(1)
        .max(1) as f32;

    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text("Top artists", bold(16.0, INK)))
                .child(text("TOP 5", font(10.5, INK_3))),
        );

    for (i, a) in artists.iter().take(5).enumerate() {
        let rid = id_at("stats-ov-art", i);
        let clickable = a.id.is_some();
        if clickable && ui.clicked(rid) {
            if let Some(aid) = &a.id {
                act = Some(StatsAction::OpenArtist(aid.clone(), a.name.clone()));
            }
        }
        let lit = if clickable { hover(ui, rid) } else { 0.0 };
        let thumb_sz = if i == 0 { 52.0 } else { 38.0 };
        let thumb = a
            .thumbnail_url
            .as_deref()
            .and_then(|u| covers.get(u, thumb_sz, thumb_sz));
        let (primary, secondary) = metric_label(a.play_time_ms, a.plays, sort);
        let frac = metric_value(a.play_time_ms, a.plays, sort) as f32 / best;

        let mut r = row()
            .w_full()
            .align_center()
            .gap(12.0)
            .radius(12.0)
            .bg(if i == 0 {
                TILE_BG.lerp(SURFACE_HOVER, lit * 0.45)
            } else {
                Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.35)
            })
            .pad(if i == 0 { 10.0 } else { 4.0 }, 10.0, if i == 0 { 10.0 } else { 4.0 }, 8.0);
        if clickable {
            r = r.id(rid);
        }
        r = r
            .child(
                text_raw(
                    format!("{:02}", i + 1),
                    if i == 0 { bold(13.0, ACCENT).lines(1) } else { font(12.0, INK_3).lines(1) },
                )
                .w(24.0)
                .no_shrink(),
            )
            .child(thumb_box(thumb, thumb_sz, thumb_sz, 999.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .align_center()
                            .gap(8.0)
                            .child(text(
                                a.name.clone(),
                                bold(if i == 0 { 16.0 } else { 14.0 }, INK).lines(1),
                            ))
                            .child(text(
                                format!("{primary} · {secondary}"),
                                font(11.5, if i == 0 { ACCENT } else { INK_3 }).lines(1),
                            )),
                    )
                    .child(share_bar(frac, i == 0, 3.0)),
            );
        body = body.child(r);
    }

    (card(body), act)
}

fn overview_tracks<'a>(
    songs: &[StatSong],
    sort: SortBy,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let best = songs
        .first()
        .map(|s| metric_value(s.play_time_ms, s.plays, sort))
        .unwrap_or(1)
        .max(1) as f32;

    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text("Top tracks", bold(16.0, INK)))
                .child(text("CLICK TO PLAY", font(10.5, INK_3))),
        );

    for (i, s) in songs.iter().take(5).enumerate() {
        let rid = id_at("stats-ov-song", i);
        if ui.clicked(rid) {
            act = Some(StatsAction::PlaySong(s.song.clone()));
        }
        let lit = hover(ui, rid);
        let thumb_sz = if i == 0 { 52.0 } else { 38.0 };
        let thumb = (!s.thumbnail_url.is_empty())
            .then(|| covers.get(&s.thumbnail_url, thumb_sz, thumb_sz))
            .flatten();
        let (primary, secondary) = metric_label(s.play_time_ms, s.plays, sort);
        let frac = metric_value(s.play_time_ms, s.plays, sort) as f32 / best;

        let r = row()
            .id(rid)
            .w_full()
            .align_center()
            .gap(12.0)
            .radius(12.0)
            .bg(if i == 0 {
                TILE_BG.lerp(SURFACE_HOVER, lit * 0.45)
            } else {
                Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.35)
            })
            .pad(if i == 0 { 10.0 } else { 4.0 }, 10.0, if i == 0 { 10.0 } else { 4.0 }, 8.0)
            .child(
                text_raw(
                    format!("{:02}", i + 1),
                    if i == 0 { bold(13.0, ACCENT).lines(1) } else { font(12.0, INK_3).lines(1) },
                )
                .w(24.0)
                .no_shrink(),
            )
            .child(thumb_box(thumb, thumb_sz, thumb_sz, 8.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .align_center()
                            .gap(8.0)
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(text(
                                        s.title.clone(),
                                        bold(if i == 0 { 15.5 } else { 13.5 }, INK).lines(1),
                                    ))
                                    .child(text(s.artist_name.clone(), font(11.5, INK_3).lines(1))),
                            )
                            .child(text(
                                format!("{primary} · {secondary}"),
                                font(11.5, if i == 0 { ACCENT } else { INK_3 }).lines(1),
                            )),
                    )
                    .child(share_bar(frac, i == 0, 3.0)),
            );
        body = body.child(r);
    }

    (card(body), act)
}

// --- Activity Heatmap (GitHub / stats.fm style) ---

// --- Activity Heatmap (fixed-size squircles, crisp focus border, click day to view/play songs) ---

fn heatmap_card<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    days: &[HeatmapDay],
    selected_day: &mut Option<NaiveDate>,
) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let chart_id = id("stats-heatmap");
    let max_ms = days.iter().map(|d| d.play_time_ms).max().unwrap_or(0).max(60_000) as f32;
    let total = days.len();
    let cols = ((total as f32 / 7.0).ceil() as usize).max(1);
    let rows = 7usize;
    let cell = 18.0_f32;
    let gap = 4.0_f32;
    let step = cell + gap;
    let radius = 4.5_f32;
    let chart_h = rows as f32 * cell + (rows - 1) as f32 * gap;

    let hovered = ui.rect(chart_id).and_then(|r| {
        let (px, py) = ui.input.pointer?;
        if !r.contains(px, py) || total == 0 {
            return None;
        }
        let lx = px - r.x;
        let ly = py - r.y;
        let c = (lx / step).floor() as isize;
        let rw = (ly / step).floor() as isize;
        if c < 0 || c as usize >= cols || rw < 0 || rw as usize >= rows {
            return None;
        }
        // ignore pointer resting inside the gap between squircles
        let in_x = lx - c as f32 * step;
        let in_y = ly - rw as f32 * step;
        if in_x > cell || in_y > cell {
            return None;
        }
        let idx = c as usize * rows + rw as usize;
        days.get(idx).map(|d| (idx, d.clone()))
    });

    if ui.clicked(chart_id) {
        if let Some((_, d)) = &hovered {
            if *selected_day == Some(d.date) {
                *selected_day = None;
            } else {
                *selected_day = Some(d.date);
            }
        }
    }

    let tip_text = hovered.as_ref().map(|(_, d)| {
        if d.plays == 0 {
            format!("{} · No plays", short_date(d.date))
        } else {
            format!(
                "{} · {} · {} play{} — click to view songs",
                short_date(d.date),
                format_short_duration(d.play_time_ms),
                d.plays,
                if d.plays == 1 { "" } else { "s" }
            )
        }
    });

    let sel_idx = selected_day.and_then(|sd| days.iter().position(|d| d.date == sd));
    let days_draw: Vec<(i64, usize)> = days.iter().map(|d| (d.play_time_ms, d.plays)).collect();
    let hover_idx = hovered.map(|(i, _)| i);

    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text("Listening activity", bold(16.0, INK)))
                .child(
                    div().h(16.0).clip().child(text(
                        tip_text.unwrap_or_else(|| "Click any day to view its songs".to_string()),
                        font(12.0, if hover_idx.is_some() || sel_idx.is_some() { ACCENT } else { INK_3 }).lines(1),
                    )),
                ),
        )
        .child(
            paint(move |p, rect| {
                for (i, (ms, _)) in days_draw.iter().enumerate() {
                    let c = i / rows;
                    let r = i % rows;
                    let x = rect.x + c as f32 * step;
                    let y = rect.y + r as f32 * step;
                    if x + cell > rect.x + rect.w + 1.0 {
                        continue;
                    }
                    let color = if *ms <= 0 {
                        HEAT_EMPTY
                    } else {
                        let t = (*ms as f32 / max_ms).sqrt().clamp(0.18, 1.0);
                        Color::hex(0x1C3A18).lerp(ACCENT, t)
                    };
                    // crisp focused border around ONLY the hovered or selected squircle
                    if sel_idx == Some(i) {
                        p.scene.fill(
                            Rect::new(x - 1.5, y - 1.5, cell + 3.0, cell + 3.0),
                            radius + 1.5,
                            ACCENT,
                        );
                    } else if hover_idx == Some(i) {
                        p.scene.fill(
                            Rect::new(x - 1.5, y - 1.5, cell + 3.0, cell + 3.0),
                            radius + 1.5,
                            INK,
                        );
                    }
                    p.scene.fill(Rect::new(x, y, cell, cell), radius, color);
                }
            })
            .id(chart_id)
            .w_full()
            .h(chart_h),
        );

    // expanded song list for the clicked day
    if let Some(sd) = *selected_day {
        if let Some(day) = days.iter().find(|d| d.date == sd) {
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
                        .child(text(
                            format!(
                                "{} · {} ({} play{})",
                                short_date(day.date),
                                format_short_duration(day.play_time_ms),
                                day.plays,
                                if day.plays == 1 { "" } else { "s" }
                            ),
                            bold(12.5, ACCENT),
                        ))
                        .child(text("Click a song to play", font(10.5, INK_3))),
                );

            if day.songs.is_empty() {
                list = list.child(text("No songs played on this day.", font(12.0, INK_3)).pad(4.0, 4.0, 4.0, 4.0));
            } else {
                for (k, song) in day.songs.iter().enumerate() {
                    let sid = id_at("stats-hm-song", k);
                    if ui.clicked(sid) {
                        act = Some(StatsAction::PlaySong(song.song.clone()));
                    }
                    let lit = hover(ui, sid);
                    let thumb = (!song.thumbnail_url.is_empty())
                        .then(|| covers.get(&song.thumbnail_url, 34.0, 34.0))
                        .flatten();
                    list = list.child(
                        row()
                            .id(sid)
                            .w_full()
                            .align_center()
                            .gap(10.0)
                            .radius(8.0)
                            .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.4))
                            .pad(4.0, 8.0, 4.0, 6.0)
                            .child(thumb_box(thumb, 34.0, 34.0, 6.0))
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(text(song.title.clone(), bold(13.0, INK).lines(1)))
                                    .child(text(song.artist_name.clone(), font(11.0, INK_3).lines(1))),
                            )
                            .child(text(
                                format!("{} · {}×", format_short_duration(song.play_time_ms), song.plays),
                                font(11.0, INK_2).lines(1),
                            )),
                    );
                }
            }
            body = body.child(list);
        }
    }

    (card(body), act)
}

// --- Overview Row 3: Genre Mini, Albums Mini, Listening Clock ---

fn genre_mini_card<'a>(ui: &mut Ui, state: &GenreState) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text("Genres", bold(16.0, INK)))
                .child(text("CLICK TO EXPLORE", font(10.0, INK_3).lines(1))),
        );

    match state {
        GenreState::Loading => {
            body = body.child(text("Looking up genres…", font(13.0, INK_3)).pad(18.0, 0.0, 18.0, 0.0));
        }
        GenreState::Unavailable => {
            body = body.child(text("No genre data available yet.", font(13.0, INK_3)).pad(18.0, 0.0, 18.0, 0.0));
        }
        GenreState::Ready(shares) => {
            let slices = donut_slices(shares);
            let mut hovered_idx: Option<usize> = None;
            for i in 0..slices.len().min(5) {
                let rid = id_at("stats-ov-gen", i);
                if ui.rect(rid).is_some_and(|r| ui.input.pointer.is_some_and(|(px, py)| r.contains(px, py))) {
                    hovered_idx = Some(i);
                }
                if ui.clicked(rid) {
                    act = Some(StatsAction::SwitchTab(StatsTab::Genres));
                }
            }
            let donut_id = id("stats-ov-gen-donut");
            if ui.clicked(donut_id) {
                act = Some(StatsAction::SwitchTab(StatsTab::Genres));
            }
            let shown_idx = hovered_idx.unwrap_or(0);
            let shown = shares.get(shown_idx).unwrap_or(&shares[0]);

            let mut legend = col().grow(1.0).min_w(0.0).gap(4.0);
            for (i, (_, color)) in slices.iter().take(5).enumerate() {
                if let Some(g) = shares.get(i) {
                    let rid = id_at("stats-ov-gen", i);
                    let is_hov = hovered_idx == Some(i);
                    legend = legend.child(
                        row()
                            .id(rid)
                            .w_full()
                            .h(22.0)
                            .justify_between()
                            .align_center()
                            .gap(6.0)
                            .radius(6.0)
                            .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, if is_hov { 0.4 } else { 0.0 }))
                            .pad(0.0, 6.0, 0.0, 4.0)
                            .child(
                                row()
                                    .align_center()
                                    .gap(6.0)
                                    .child(div().size(8.0, 8.0).radius(999.0).bg(*color).no_shrink())
                                    .child(text(g.name.clone(), font(12.0, if is_hov { INK } else { INK_2 }).lines(1))),
                            )
                            .child(text(
                                format!("{}%", (g.fraction * 100.0) as i32),
                                font(11.5, if is_hov { *color } else { INK_3 }).lines(1),
                            )),
                    );
                }
            }

            let donut_el = div()
                .id(donut_id)
                .size(96.0, 96.0)
                .no_shrink()
                .child(genre_donut_interactive(slices, 96.0, hovered_idx));

            body = body.child(
                row()
                    .w_full()
                    .align_center()
                    .gap(16.0)
                    .child(donut_el)
                    .child(legend),
            );
            body = body.child(
                div().w_full().h(16.0).clip().child(
                    text(
                        format!(
                            "{}: {} ({}% · {})",
                            if hovered_idx.is_some() { "Selected" } else { "Dominant" },
                            shown.name,
                            (shown.fraction * 100.0) as i32,
                            format_short_duration(shown.play_time_ms)
                        ),
                        font(12.0, ACCENT).lines(1),
                    ),
                ),
            );
        }
    }

    (card(body), act)
}

fn albums_mini_card<'a>(
    albums: &[StatAlbum],
    sort: SortBy,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text("Top albums", bold(16.0, INK)))
                .child(text("CLICK TO OPEN", font(10.0, INK_3))),
        );

    if albums.is_empty() {
        body = body.child(text("No album metadata in this period.", font(13.0, INK_3)));
    } else {
        for (i, alb) in albums.iter().take(4).enumerate() {
            let rid = id_at("stats-ov-alb", i);
            let clickable = alb.id.starts_with("MPREb_");
            if clickable && ui.clicked(rid) {
                act = Some(StatsAction::OpenAlbum(Opened {
                    id: CollectionId::Album(alb.id.clone()),
                    title: alb.title.clone(),
                    cover: alb.thumbnail_url.clone(),
                }));
            }
            let lit = if clickable { hover(ui, rid) } else { 0.0 };
            let thumb = alb
                .thumbnail_url
                .as_deref()
                .and_then(|u| covers.get(u, 36.0, 36.0));
            let (p, s) = metric_label(alb.play_time_ms, alb.plays, sort);
            let mut r = row()
                .w_full()
                .align_center()
                .gap(10.0)
                .radius(8.0)
                .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.4))
                .pad(4.0, 6.0, 4.0, 4.0)
                .child(text_raw(format!("{:02}", i + 1), font(11.5, if i == 0 { ACCENT } else { INK_3 }).lines(1)).w(20.0).no_shrink())
                .child(thumb_box(thumb, 36.0, 36.0, 7.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(alb.title.clone(), bold(13.0, INK).lines(1)))
                        .child(text(alb.artist_name.clone(), font(11.0, INK_3).lines(1))),
                )
                .child(text(format!("{p} · {s}"), font(11.0, INK_3).lines(1)));
            if clickable {
                r = r.id(rid);
            }
            body = body.child(r);
        }
    }
    (card(body), act)
}

fn weekly_rhythm_card<'a>(ui: &mut Ui, s: &ListeningStats) -> El<'a> {
    let best_wd = s.weekday_ms.iter().enumerate().max_by_key(|(_, &v)| v).map(|(i, _)| i).unwrap_or(0);
    let total_wd: i64 = s.weekday_ms.iter().sum();
    let avg_wd = total_wd / 7;
    let day_names = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let short = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
    let chart_id = id("stats-ov-wd");
    let max_v = s.weekday_ms.iter().copied().max().unwrap_or(0).max(60_000) as f32;
    let grow = ui.anim(id("stats-wd-grow"), 1.0, 0.55, crate::ui::Curve::Ios);

    let hovered_idx = ui.rect(chart_id).and_then(|r| {
        let (px, py) = ui.input.pointer?;
        if !r.contains(px, py) {
            return None;
        }
        let slot = r.w / 7.0;
        let idx = ((px - r.x) / slot).floor() as isize;
        Some(idx.clamp(0, 6) as usize)
    });
    let shown = hovered_idx.unwrap_or(best_wd);
    let values = s.weekday_ms;

    let bars = paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let top = rect.y + 20.0;
        let bottom = rect.y + rect.h - 22.0;
        let chart_h = (bottom - top).max(1.0);
        let slot = rect.w / 7.0;
        let bar_w = (slot * 0.52).min(38.0);

        // baseline + subtle dashed average line
        scene.fill(Rect::new(rect.x, bottom, rect.w, 1.0), 0.0, GRID);
        if avg_wd > 0 {
            let avg_y = bottom - (avg_wd as f32 / max_v) * chart_h;
            let mut dx = 0.0;
            while dx < rect.w {
                scene.fill(Rect::new(rect.x + dx, avg_y, 5.0_f32.min(rect.w - dx), 1.0), 0.0, Color::hex(0x363636));
                dx += 10.0;
            }
        }

        let lbl_style = font(10.0, INK_3);
        let val_style = font(10.0, INK_2);
        for (i, &v) in values.iter().enumerate() {
            let h = (v.max(0) as f32 / max_v) * chart_h * grow;
            let bx = rect.x + slot * i as f32 + (slot - bar_w) * 0.5;
            let is_peak = i == best_wd;
            let is_hov = hovered_idx == Some(i);
            let bar_col = if is_hov {
                INK
            } else if is_peak {
                ACCENT
            } else {
                BAR_REST
            };
            if h > 1.0 {
                let fill = if is_peak && !is_hov {
                    Fill::Linear {
                        from: (bx, bottom - h),
                        to: (bx, bottom),
                        start: ACCENT,
                        end: ACCENT.with_alpha(0.45),
                    }
                } else {
                    Fill::Solid(bar_col)
                };
                scene.fill(Rect::new(bx, bottom - h, bar_w, h), 6.0, fill);
                let sq = h.min(6.0);
                scene.fill(Rect::new(bx, bottom - sq, bar_w, sq), 0.0, if is_peak && !is_hov { ACCENT.with_alpha(0.45) } else { bar_col });
            }
            // duration label right above bar on hover or peak
            if (is_peak || is_hov) && v > 0 {
                let vl = format!("{}h", format_hours_decimal(v));
                let (tw, _) = p.text.measure(&vl, &val_style);
                let sty = font(10.0, if is_hov { INK } else { ACCENT });
                scene.text(p.text, &vl, bx + (bar_w - tw) * 0.5, (bottom - h - 15.0).max(rect.y), &sty);
            }
            // weekday label under baseline
            let (lw, _) = p.text.measure(short[i], &lbl_style);
            let lcol = if is_hov || is_peak { INK } else { INK_3 };
            let lsty = font(10.0, lcol);
            scene.text(p.text, short[i], rect.x + slot * i as f32 + (slot - lw) * 0.5, bottom + 6.0, &lsty);
        }
    })
    .id(chart_id)
    .w_full()
    .h(146.0);

    let footer = row()
        .w_full()
        .h(18.0)
        .clip()
        .justify_between()
        .align_center()
        .gap(8.0)
        .child(
            div().grow(1.0).min_w(0.0).clip().child(
                text(
                    format!(
                        "{}: {} · {}h",
                        if hovered_idx.is_some() { "Selected" } else { "Busiest" },
                        day_names[shown],
                        format_hours_decimal(values[shown])
                    ),
                    font(11.5, if hovered_idx.is_some() { INK } else { ACCENT }).lines(1),
                ),
            ),
        )
        .child(
            text(
                format!("Avg: {}h / day", format_hours_decimal(avg_wd)),
                font(11.0, INK_3).lines(1),
            )
            .w(88.0)
            .no_shrink(),
        );

    // match the exact header + height (224px) of the polar LISTENING CLOCK beside it!
    col()
        .w_full()
        .child(
            col()
                .w_full()
                .gap(6.0)
                .pad(4.0, 0.0, 10.0, 0.0)
                .child(text("WEEKLY RHYTHM", bold(12.5, INK).lines(1)))
                .child(div().w_full().h(1.0).bg(Color::hex(0x282828))),
        )
        .child(
            col()
                .w_full()
                .h(224.0)
                .clip()
                .radius(16.0)
                .bg(CARD_BG)
                .stroke(1.0, CARD_BORDER)
                .pad(16.0, 20.0, 14.0, 20.0)
                .justify_between()
                .child(bars)
                .child(footer),
        )
}

// --- Overview Row 4: Highlights Strip ---

fn highlights_strip<'a>(ui: &mut Ui, s: &ListeningStats, covers: &mut Covers<'_>) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let click_tile = |ui: &mut Ui, tid: Id, label: &'static str, title: String, sub: String, color: Color, thumb: Option<ImageId>| -> El<'a> {
        let lit = hover(ui, tid);
        col()
            .id(tid)
            .w_full()
            .radius(18.0)
            .bg(CARD_BG.lerp(SURFACE_HOVER, lit * 0.35))
            .stroke(1.0, CARD_BORDER)
            .pad(18.0, 18.0, 18.0, 18.0)
            .child(
                row()
                    .w_full()
                    .align_center()
                    .gap(12.0)
                    .child(thumb_box(thumb, 44.0, 44.0, 8.0))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(label, font(11.0, INK_3).lines(1)))
                            .child(text(title, bold(14.0, INK).lines(1)))
                            .child(text(sub, font(11.5, color).lines(1))),
                    ),
            )
    };

    let mut items: Vec<El<'a>> = Vec::new();
    if let Some(r) = &s.repeat {
        let rid = id("stats-hl-repeat");
        if ui.clicked(rid) {
            act = Some(StatsAction::PlaySong(r.song.song.clone()));
        }
        let th = (!r.song.thumbnail_url.is_empty()).then(|| covers.get(&r.song.thumbnail_url, 44.0, 44.0)).flatten();
        items.push(click_tile(
            ui,
            rid,
            "ON REPEAT · CLICK TO PLAY",
            r.song.title.clone(),
            format!("{} plays on {}", r.plays, short_date(r.date)),
            ACCENT,
            th,
        ));
    }
    if s.new_song_count > 0 && s.new_song_count < s.song_count {
        let nid = id("stats-hl-new");
        if ui.clicked(nid) {
            if let Some(first_new) = s.new_songs.first() {
                act = Some(StatsAction::PlaySong(first_new.song.clone()));
            }
        }
        let share = if s.total_ms > 0 { s.new_ms * 100 / s.total_ms } else { 0 };
        let th = s.new_songs.first().and_then(|n| (!n.thumbnail_url.is_empty()).then(|| covers.get(&n.thumbnail_url, 44.0, 44.0)).flatten());
        items.push(click_tile(
            ui,
            nid,
            "NEW DISCOVERIES · CLICK TO PLAY",
            format!("{} new songs", s.new_song_count),
            format!("{share}% of listening time"),
            INK_2,
            th,
        ));
    }
    if let Some(h) = &s.habits {
        items.push(card(
            col()
                .gap(2.0)
                .child(text("LONGEST SESSION", font(11.0, INK_3)))
                .child(text(format_short_duration(h.longest_session_ms), bold(18.0, INK)))
                .child(text(
                    h.longest_session_start
                        .map(|dt| short_date(dt.date()))
                        .unwrap_or_default(),
                    font(11.5, INK_2),
                )),
        ));
        items.push(card(
            col()
                .gap(2.0)
                .child(text("BIGGEST DAY", font(11.0, INK_3)))
                .child(text(format_short_duration(h.biggest_day_ms), bold(18.0, INK)))
                .child(text(
                    h.biggest_day.map(short_date).unwrap_or_default(),
                    font(11.5, ACCENT),
                )),
        ));
    }

    let mut strip = row().w_full().gap(12.0).align_start();
    for item in items {
        strip = strip.child(div().grow(1.0).min_w(0.0).child(item));
    }
    (strip, act)
}

// --- Full Leaderboard Tabs ---

fn tracks_tab<'a>(
    songs: &[StatSong],
    query: &str,
    limit: usize,
    sort: SortBy,
    wide: bool,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<SongItem>) {
    let mut picked = None;
    let q = query.trim().to_lowercase();
    let best = songs
        .first()
        .map(|s| metric_value(s.play_time_ms, s.plays, sort))
        .unwrap_or(1)
        .max(1) as f32;

    let mut body = col().w_full().gap(14.0);

    // Podium for top 3 (only when not filtering)
    if q.is_empty() && wide && songs.len() >= 3 {
        let mut pod = row().w_full().gap(12.0).align_start();
        for (i, s) in songs.iter().take(3).enumerate() {
            let pid = id_at("stats-tr-pod", i);
            if ui.clicked(pid) {
                picked = Some(s.song.clone());
            }
            let lit = hover(ui, pid);
            let thumb = (!s.thumbnail_url.is_empty()).then(|| covers.get(&s.thumbnail_url, 64.0, 64.0)).flatten();
            let (p, sec) = metric_label(s.play_time_ms, s.plays, sort);
            pod = pod.child(
                row()
                    .id(pid)
                    .grow(1.0)
                    .min_w(0.0)
                    .radius(16.0)
                    .bg(CARD_BG.lerp(SURFACE_HOVER, lit * 0.4))
                    .stroke(1.0, if i == 0 { ACCENT.with_alpha(0.45) } else { CARD_BORDER })
                    .pad(14.0, 14.0, 14.0, 14.0)
                    .gap(12.0)
                    .align_center()
                    .child(thumb_box(thumb, 64.0, 64.0, 10.0))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(format!("#{}", i + 1), bold(12.0, if i == 0 { ACCENT } else { INK_3 })))
                            .child(text(s.title.clone(), bold(15.0, INK).lines(1)))
                            .child(text(s.artist_name.clone(), font(12.0, INK_3).lines(1)))
                            .child(text(format!("{p} · {sec}"), font(11.5, if i == 0 { ACCENT } else { INK_2 }))),
                    ),
            );
        }
        body = body.child(pod);
    }

    // Dense table (preserves true original rank even when filtered!)
    let mut table = col().w_full().gap(6.0);
    let mut shown_count = 0usize;
    let mut shown_any = false;
    for (i, s) in songs.iter().enumerate() {
        if !q.is_empty()
            && !s.title.to_lowercase().contains(&q)
            && !s.artist_name.to_lowercase().contains(&q)
        {
            continue;
        }
        if limit > 0 && shown_count >= limit {
            break;
        }
        shown_count += 1;
        shown_any = true;
        let rid = id_at("stats-tr-row", i);
        if ui.clicked(rid) {
            picked = Some(s.song.clone());
        }
        let lit = hover(ui, rid);
        let thumb = (!s.thumbnail_url.is_empty()).then(|| covers.get(&s.thumbnail_url, 38.0, 38.0)).flatten();
        let (p, sec) = metric_label(s.play_time_ms, s.plays, sort);
        let frac = metric_value(s.play_time_ms, s.plays, sort) as f32 / best;
        table = table.child(
            row()
                .id(rid)
                .w_full()
                .align_center()
                .gap(12.0)
                .radius(10.0)
                .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.4))
                .pad(6.0, 10.0, 6.0, 8.0)
                .child(text_raw(format!("{:02}", i + 1), font(12.5, if i == 0 { ACCENT } else { INK_3 }).lines(1)).w(26.0).no_shrink())
                .child(thumb_box(thumb, 38.0, 38.0, 7.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text(s.title.clone(), bold(14.0, INK).lines(1)))
                        .child(text(s.artist_name.clone(), font(11.5, INK_3).lines(1)))
                        .child(share_bar(frac, i == 0, 2.5)),
                )
                .child(
                    col()
                        .align_end()
                        .no_shrink()
                        .child(text(p, bold(13.0, if i == 0 { ACCENT } else { INK }).lines(1)))
                        .child(text(sec, font(11.0, INK_3).lines(1))),
                ),
        );
    }

    if !shown_any {
        table = table.child(text("No tracks match your filter.", font(13.0, INK_3)).pad(8.0, 8.0, 8.0, 8.0));
    } else if limit > 0 && songs.len() > shown_count && q.is_empty() {
        table = table.child(
            text(format!("Showing {shown_count} of {} tracks · select a higher cap or All above", songs.len()), font(11.5, INK_3))
                .pad(8.0, 8.0, 2.0, 8.0),
        );
    }
    body = body.child(card(table));
    (body, picked)
}

fn artists_tab<'a>(
    artists: &[StatArtist],
    query: &str,
    limit: usize,
    sort: SortBy,
    wide: bool,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<(String, String)>) {
    let mut picked = None;
    let q = query.trim().to_lowercase();
    let best = artists
        .first()
        .map(|a| metric_value(a.play_time_ms, a.plays, sort))
        .unwrap_or(1)
        .max(1) as f32;

    let mut body = col().w_full().gap(14.0);

    if q.is_empty() && wide && artists.len() >= 3 {
        let mut pod = row().w_full().gap(12.0).align_start();
        for (i, a) in artists.iter().take(3).enumerate() {
            let pid = id_at("stats-ar-pod", i);
            let clickable = a.id.is_some();
            if clickable && ui.clicked(pid) {
                if let Some(aid) = &a.id {
                    picked = Some((aid.clone(), a.name.clone()));
                }
            }
            let lit = if clickable { hover(ui, pid) } else { 0.0 };
            let thumb = a.thumbnail_url.as_deref().and_then(|u| covers.get(u, 68.0, 68.0));
            let (p, sec) = metric_label(a.play_time_ms, a.plays, sort);
            let mut c = row()
                .grow(1.0)
                .min_w(0.0)
                .radius(16.0)
                .bg(CARD_BG.lerp(SURFACE_HOVER, lit * 0.4))
                .stroke(1.0, if i == 0 { ACCENT.with_alpha(0.45) } else { CARD_BORDER })
                .pad(14.0, 14.0, 14.0, 14.0)
                .gap(12.0)
                .align_center();
            if clickable {
                c = c.id(pid);
            }
            c = c
                .child(thumb_box(thumb, 68.0, 68.0, 999.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(format!("#{}", i + 1), bold(12.0, if i == 0 { ACCENT } else { INK_3 })))
                        .child(text(a.name.clone(), bold(16.0, INK).lines(1)))
                        .child(text(format!("{p} · {sec}"), font(12.0, if i == 0 { ACCENT } else { INK_2 }))),
                );
            pod = pod.child(c);
        }
        body = body.child(pod);
    }

    let mut table = col().w_full().gap(6.0);
    let mut shown_count = 0usize;
    let mut shown_any = false;
    for (i, a) in artists.iter().enumerate() {
        if !q.is_empty() && !a.name.to_lowercase().contains(&q) {
            continue;
        }
        if limit > 0 && shown_count >= limit {
            break;
        }
        shown_count += 1;
        shown_any = true;
        let rid = id_at("stats-ar-row", i);
        let clickable = a.id.is_some();
        if clickable && ui.clicked(rid) {
            if let Some(aid) = &a.id {
                picked = Some((aid.clone(), a.name.clone()));
            }
        }
        let lit = if clickable { hover(ui, rid) } else { 0.0 };
        let thumb = a.thumbnail_url.as_deref().and_then(|u| covers.get(u, 40.0, 40.0));
        let (p, sec) = metric_label(a.play_time_ms, a.plays, sort);
        let frac = metric_value(a.play_time_ms, a.plays, sort) as f32 / best;
        let mut r = row()
            .w_full()
            .align_center()
            .gap(12.0)
            .radius(10.0)
            .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.4))
            .pad(6.0, 10.0, 6.0, 8.0);
        if clickable {
            r = r.id(rid);
        }
        r = r
            .child(text_raw(format!("{:02}", i + 1), font(12.5, if i == 0 { ACCENT } else { INK_3 }).lines(1)).w(26.0).no_shrink())
            .child(thumb_box(thumb, 40.0, 40.0, 999.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(a.name.clone(), bold(14.5, INK).lines(1)))
                    .child(share_bar(frac, i == 0, 2.5)),
            )
            .child(
                col()
                    .align_end()
                    .no_shrink()
                    .child(text(p, bold(13.0, if i == 0 { ACCENT } else { INK }).lines(1)))
                    .child(text(sec, font(11.0, INK_3).lines(1))),
            );
        table = table.child(r);
    }

    if !shown_any {
        table = table.child(text("No artists match your filter.", font(13.0, INK_3)).pad(8.0, 8.0, 8.0, 8.0));
    } else if limit > 0 && artists.len() > shown_count && q.is_empty() {
        table = table.child(
            text(format!("Showing {shown_count} of {} artists · select a higher cap or All above", artists.len()), font(11.5, INK_3))
                .pad(8.0, 8.0, 2.0, 8.0),
        );
    }
    body = body.child(card(table));
    (body, picked)
}

fn albums_tab<'a>(
    albums: &[StatAlbum],
    query: &str,
    limit: usize,
    sort: SortBy,
    wide: bool,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    let q = query.trim().to_lowercase();
    let best = albums
        .first()
        .map(|a| metric_value(a.play_time_ms, a.plays, sort))
        .unwrap_or(1)
        .max(1) as f32;

    let mut body = col().w_full().gap(14.0);
    if q.is_empty() && wide && albums.len() >= 3 {
        let mut pod = row().w_full().gap(12.0).align_start();
        for (i, alb) in albums.iter().take(3).enumerate() {
            let pid = id_at("stats-alb-pod", i);
            let clickable = alb.id.starts_with("MPREb_");
            if clickable && ui.clicked(pid) {
                act = Some(StatsAction::OpenAlbum(Opened {
                    id: CollectionId::Album(alb.id.clone()),
                    title: alb.title.clone(),
                    cover: alb.thumbnail_url.clone(),
                }));
            }
            let lit = if clickable { hover(ui, pid) } else { 0.0 };
            let thumb = alb.thumbnail_url.as_deref().and_then(|u| covers.get(u, 64.0, 64.0));
            let (p, sec) = metric_label(alb.play_time_ms, alb.plays, sort);
            let mut c = row()
                .grow(1.0)
                .min_w(0.0)
                .radius(16.0)
                .bg(CARD_BG.lerp(SURFACE_HOVER, lit * 0.4))
                .stroke(1.0, if i == 0 { ACCENT.with_alpha(0.45) } else { CARD_BORDER })
                .pad(14.0, 14.0, 14.0, 14.0)
                .gap(12.0)
                .align_center()
                .child(thumb_box(thumb, 64.0, 64.0, 10.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(format!("#{}", i + 1), bold(12.0, if i == 0 { ACCENT } else { INK_3 })))
                        .child(text(alb.title.clone(), bold(15.0, INK).lines(1)))
                        .child(text(alb.artist_name.clone(), font(12.0, INK_3).lines(1)))
                        .child(text(format!("{p} · {sec}"), font(11.5, if i == 0 { ACCENT } else { INK_2 }))),
                );
            if clickable {
                c = c.id(pid);
            }
            pod = pod.child(c);
        }
        body = body.child(pod);
    }

    let mut table = col().w_full().gap(6.0);
    let mut shown_count = 0usize;
    let mut shown_any = false;
    for (i, alb) in albums.iter().enumerate() {
        if !q.is_empty()
            && !alb.title.to_lowercase().contains(&q)
            && !alb.artist_name.to_lowercase().contains(&q)
        {
            continue;
        }
        if limit > 0 && shown_count >= limit {
            break;
        }
        shown_count += 1;
        shown_any = true;
        let rid = id_at("stats-alb-row", i);
        let clickable = alb.id.starts_with("MPREb_");
        if clickable && ui.clicked(rid) {
            act = Some(StatsAction::OpenAlbum(Opened {
                id: CollectionId::Album(alb.id.clone()),
                title: alb.title.clone(),
                cover: alb.thumbnail_url.clone(),
            }));
        }
        let lit = if clickable { hover(ui, rid) } else { 0.0 };
        let thumb = alb.thumbnail_url.as_deref().and_then(|u| covers.get(u, 40.0, 40.0));
        let (p, sec) = metric_label(alb.play_time_ms, alb.plays, sort);
        let frac = metric_value(alb.play_time_ms, alb.plays, sort) as f32 / best;
        let mut r = row()
            .w_full()
            .align_center()
            .gap(12.0)
            .radius(10.0)
            .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.4))
            .pad(6.0, 10.0, 6.0, 8.0)
            .child(text_raw(format!("{:02}", i + 1), font(12.5, if i == 0 { ACCENT } else { INK_3 }).lines(1)).w(26.0).no_shrink())
            .child(thumb_box(thumb, 40.0, 40.0, 8.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(alb.title.clone(), bold(14.0, INK).lines(1)))
                    .child(text(alb.artist_name.clone(), font(11.5, INK_3).lines(1)))
                    .child(share_bar(frac, i == 0, 2.5)),
            )
            .child(
                col()
                    .align_end()
                    .no_shrink()
                    .child(text(p, bold(13.0, if i == 0 { ACCENT } else { INK }).lines(1)))
                    .child(text(sec, font(11.0, INK_3).lines(1))),
            );
        if clickable {
            r = r.id(rid);
        }
        table = table.child(r);
    }
    if !shown_any {
        table = table.child(text("No albums match your filter.", font(13.0, INK_3)).pad(8.0, 8.0, 8.0, 8.0));
    } else if limit > 0 && albums.len() > shown_count && q.is_empty() {
        table = table.child(
            text(format!("Showing {shown_count} of {} albums · select a higher cap or All above", albums.len()), font(11.5, INK_3))
                .pad(8.0, 8.0, 2.0, 8.0),
        );
    }
    (body.child(card(table)), act)
}

fn genres_tab<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    state: &GenreState,
    songs: &[StatSong],
    selected_genre: &mut Option<usize>,
    wide: bool,
) -> (El<'a>, Option<StatsAction>) {
    let mut act = None;
    match state {
        GenreState::Loading => (card(text("Looking up artist genres…", font(14.0, INK_3))), None),
        GenreState::Unavailable => (card(text("No genre data available for this period.", font(14.0, INK_3))), None),
        GenreState::Ready(shares) => {
            let top = &shares[0];
            let slices = donut_slices(shares);
            let hero = card(
                col()
                    .w_full()
                    .align_center()
                    .gap(12.0)
                    .child(genre_donut_interactive(slices, 160.0, *selected_genre))
                    .child(text(top.name.clone(), bold(26.0, INK)))
                    .child(text(
                        format!(
                            "{}% of your listening · {}",
                            (top.fraction * 100.0) as i32,
                            format_short_duration(top.play_time_ms)
                        ),
                        font(13.0, ACCENT),
                    )),
            );

            let best = top.play_time_ms.max(1) as f32;
            let mut list = col().w_full().gap(8.0);
            for (i, g) in shares.iter().enumerate() {
                let gid = id_at("stats-gen-row", i);
                let is_sel = *selected_genre == Some(i);
                if ui.clicked(gid) {
                    if is_sel {
                        *selected_genre = None;
                    } else {
                        *selected_genre = Some(i);
                    }
                }
                let lit = hover(ui, gid);
                let sw = *GENRE_COLORS.get(i).unwrap_or(&GENRE_OTHER);
                let frac = g.play_time_ms as f32 / best;
                let artists_line = g.top_artists.join(", ");

                let mut row_box = col()
                    .id(gid)
                    .w_full()
                    .gap(4.0)
                    .radius(12.0)
                    .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, if is_sel { 0.38 } else { lit * 0.28 }))
                    .pad(10.0, 12.0, 10.0, 12.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .align_center()
                            .child(
                                row()
                                    .align_center()
                                    .gap(8.0)
                                    .child(div().size(10.0, 10.0).radius(999.0).bg(sw))
                                    .child(text(g.name.clone(), bold(14.5, INK))),
                            )
                            .child(text(
                                format!("{}% · {}", (g.fraction * 100.0) as i32, format_short_duration(g.play_time_ms)),
                                font(12.5, if is_sel { sw } else { INK_2 }),
                            )),
                    )
                    .child(share_bar(frac, i == 0, 4.0))
                    .child(text(format!("{artists_line} · Click to view tracks"), font(11.5, INK_3).lines(1)));

                if is_sel {
                    let artist_keys: Vec<String> = g.top_artists.iter().map(|n| n.trim().to_lowercase()).collect();
                    let matched: Vec<&StatSong> = songs
                        .iter()
                        .filter(|s| {
                            let sa = s.artist_name.to_lowercase();
                            artist_keys.iter().any(|ak| !ak.is_empty() && sa.contains(ak))
                        })
                        .take(10)
                        .collect();
                    if !matched.is_empty() {
                        let mut sub = col()
                            .w_full()
                            .gap(4.0)
                            .pad(8.0, 0.0, 0.0, 0.0)
                            .child(div().w_full().h(1.0).bg(GRID));
                        for (k, song) in matched.iter().enumerate() {
                            let sid = id_at("stats-gen-song", i * 100 + k);
                            if ui.clicked(sid) {
                                act = Some(StatsAction::PlaySong(song.song.clone()));
                            }
                            let slit = hover(ui, sid);
                            let thumb = (!song.thumbnail_url.is_empty())
                                .then(|| covers.get(&song.thumbnail_url, 32.0, 32.0))
                                .flatten();
                            sub = sub.child(
                                row()
                                    .id(sid)
                                    .w_full()
                                    .align_center()
                                    .gap(10.0)
                                    .radius(8.0)
                                    .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, slit * 0.4))
                                    .pad(4.0, 8.0, 4.0, 6.0)
                                    .child(thumb_box(thumb, 32.0, 32.0, 6.0))
                                    .child(
                                        col()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .child(text(song.title.clone(), bold(12.5, INK).lines(1)))
                                            .child(text(song.artist_name.clone(), font(10.5, INK_3).lines(1))),
                                    )
                                    .child(text(
                                        format!("{} · {}×", format_short_duration(song.play_time_ms), song.plays),
                                        font(10.5, INK_2).lines(1),
                                    )),
                            );
                        }
                        row_box = row_box.child(sub);
                    }
                }
                list = list.child(row_box);
            }
            let right = card(list);

            let out = if wide {
                row()
                    .w_full()
                    .gap(14.0)
                    .align_start()
                    .child(div().w(280.0).no_shrink().child(hero))
                    .child(div().grow(1.0).min_w(0.0).child(right))
            } else {
                col().w_full().gap(14.0).child(hero).child(right)
            };
            (out, act)
        }
    }
}

fn recent_tab<'a>(
    recent: &[RecentPlay],
    query: &str,
    limit: usize,
    ui: &mut Ui,
    covers: &mut Covers<'_>,
) -> (El<'a>, Option<SongItem>) {
    let mut picked = None;
    let q = query.trim().to_lowercase();
    let now = now_epoch_ms();
    let mut list = col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .pad(0.0, 8.0, 8.0, 8.0)
                .child(text("Recent scrobbles", bold(16.0, INK)))
                .child(text(format!("Last {} plays", recent.len()), font(11.5, INK_3))),
        );

    let mut shown_count = 0usize;
    let mut shown_any = false;
    for (i, rp) in recent.iter().enumerate() {
        if !q.is_empty()
            && !rp.title.to_lowercase().contains(&q)
            && !rp.artist_name.to_lowercase().contains(&q)
            && !rp.album_name.as_deref().unwrap_or("").to_lowercase().contains(&q)
        {
            continue;
        }
        if limit > 0 && shown_count >= limit {
            break;
        }
        shown_count += 1;
        shown_any = true;
        let rid = id_at("stats-rec-row", i);
        if ui.clicked(rid) {
            picked = Some(rp.song.clone());
        }
        let lit = hover(ui, rid);
        let thumb = (!rp.thumbnail_url.is_empty()).then(|| covers.get(&rp.thumbnail_url, 38.0, 38.0)).flatten();
        let rel = format_relative_time(rp.played_at_ms, now);
        let sub = match &rp.album_name {
            Some(alb) if !alb.is_empty() => format!("{} · {alb}", rp.artist_name),
            _ => rp.artist_name.clone(),
        };

        list = list.child(
            row()
                .id(rid)
                .w_full()
                .align_center()
                .gap(12.0)
                .radius(10.0)
                .bg(Color::TRANSPARENT.lerp(SURFACE_HOVER, lit * 0.4))
                .pad(6.0, 10.0, 6.0, 8.0)
                .child(thumb_box(thumb, 38.0, 38.0, 7.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(rp.title.clone(), bold(13.5, INK).lines(1)))
                        .child(text(sub, font(11.5, INK_3).lines(1))),
                )
                .child(text(format_short_duration(rp.play_time_ms), font(11.5, INK_3).lines(1)).pad(0.0, 8.0, 0.0, 0.0))
                .child(text(rel, font(11.5, INK_2).lines(1)).w(76.0).no_shrink()),
        );
    }

    if !shown_any {
        list = list.child(text("No scrobbles match your filter.", font(13.0, INK_3)).pad(8.0, 8.0, 8.0, 8.0));
    } else if limit > 0 && recent.len() > shown_count && q.is_empty() {
        list = list.child(
            text(format!("Showing {shown_count} of {} plays · select a higher cap or All above", recent.len()), font(11.5, INK_3))
                .pad(8.0, 8.0, 2.0, 8.0),
        );
    }

    (card(list), picked)
}

// --- Canvas / GPU Charts ---

fn donut_slices(shares: &[GenreShare]) -> Vec<(f32, Color)> {
    let mut v: Vec<(f32, Color)> = shares
        .iter()
        .take(GENRE_COLORS.len())
        .enumerate()
        .map(|(i, g)| (g.fraction, GENRE_COLORS[i]))
        .collect();
    let rest: f32 = shares.iter().skip(GENRE_COLORS.len()).map(|g| g.fraction).sum();
    if rest > 0.001 {
        v.push((rest, GENRE_OTHER));
    }
    v
}

fn genre_donut_interactive<'a>(
    slices: Vec<(f32, Color)>,
    size: f32,
    highlighted: Option<usize>,
) -> El<'a> {
    let stroke = (size * 0.14).clamp(11.0, 22.0);
    paint(move |p, rect| {
        let scene: &mut Scene = p.scene;
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.5;
        let outer_r = rect.w.min(rect.h) * 0.5;
        let mid_r = outer_r - stroke * 0.5;
        let gap_deg = (2.2_f32 / mid_r.max(1.0)).to_degrees();
        let mut start_deg = -90.0_f32;

        for (i, (fraction, color)) in slices.iter().enumerate() {
            let sweep = fraction * 360.0;
            if sweep <= gap_deg {
                start_deg += sweep;
                continue;
            }
            let draw_color = if highlighted.is_some() && highlighted != Some(i) {
                color.with_alpha(0.28)
            } else {
                *color
            };
            let a0 = start_deg + gap_deg * 0.5;
            let a1 = start_deg + sweep - gap_deg * 0.5;
            let steps = ((a1 - a0) / 2.0).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let deg = a0 + (a1 - a0) * (k as f32 / steps as f32);
                let rad = deg.to_radians();
                let x = cx + rad.cos() * mid_r;
                let y = cy + rad.sin() * mid_r;
                scene.fill(
                    Rect::new(x - stroke * 0.5, y - stroke * 0.5, stroke, stroke),
                    stroke * 0.5,
                    draw_color,
                );
            }
            start_deg += sweep;
        }
    })
    .size(size, size)
    .no_shrink()
}

// --- Formatting helpers ---

fn short_date(date: NaiveDate) -> String {
    let s = date.to_string();
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        let m: u32 = parts[1].parse().unwrap_or(1);
        let d: u32 = parts[2].parse().unwrap_or(1);
        format!("{} {d}", month_short_name(m))
    } else {
        s
    }
}
