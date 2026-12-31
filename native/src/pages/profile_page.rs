// Self-contained Profile page gated behind Settings -> Appearance -> UI features mode -> Mochy 2.1.0.
// Works seamlessly alongside the Bento Library without replacing any existing screens.

use super::shelves::Frame;
use super::Covers;
use crate::gfx::{Color, ImageId};
use crate::theme::{bold, font, ACCENT, BORDER_SUBTLE, SURFACE, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Ui};
use crate::widgets::{bounce, hover};
use mochy_core::library::LibrarySnapshot;
use mochy_core::youtube::models::SongItem;

pub(crate) struct You<'a> {
    pub name: String,
    pub number: String,
    pub joined: String,
    pub picture: Option<ImageId>,
    pub playing: Option<&'a str>,
}

pub(crate) enum Action {
    Edit,
    Settings,
    Artist { id: String, name: String },
    Play { queue: Vec<SongItem>, index: usize },
}

pub(crate) fn view<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    _frame: &Frame,
    you: &You<'_>,
    snap: Option<&LibrarySnapshot>,
) -> (El<'a>, Option<Action>) {
    let mut action: Option<Action> = None;

    let edit_id = id("pfv-edit");
    let st_id = id("pfv-settings");
    if ui.clicked(edit_id) {
        action = Some(Action::Edit);
    }
    if ui.clicked(st_id) {
        action = Some(Action::Settings);
    }

    let name_display = if you.name.trim().is_empty() { "You".to_string() } else { you.name.clone() };
    let initial = name_display.chars().next().unwrap_or('Y').to_uppercase().to_string();

    let avatar_el = match you.picture {
        Some(img) => image(img).size(88.0, 88.0).radius(44.0).no_shrink(),
        None => div()
            .size(88.0, 88.0)
            .radius(44.0)
            .no_shrink()
            .center()
            .bg(ACCENT.with_alpha(0.24))
            .stroke(1.5, ACCENT.with_alpha(0.45))
            .child(text_raw(initial, bold(34.0, *TEXT))),
    };

    let edit_h = hover(ui, edit_id);
    let st_h = hover(ui, st_id);
    let hero = row()
        .w_full()
        .p(24.0)
        .gap(22.0)
        .radius(22.0)
        .align_center()
        .bg(*SURFACE)
        .stroke(1.0, *BORDER_SUBTLE)
        .child(avatar_el)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(text_raw(name_display, bold(28.0, *TEXT).lines(1)))
                .child(
                    row()
                        .gap(12.0)
                        .align_center()
                        .child(text_raw(format!("Card #{}", you.number), font(12.5, *TEXT_SECONDARY)))
                        .child(text_raw(format!("Joined {}", you.joined), font(12.5, *TEXT_TERTIARY))),
                )
                .child(
                    row()
                        .gap(8.0)
                        .margin(6.0, 0.0, 0.0, 0.0)
                        .child(
                            row()
                                .id(edit_id)
                                .h(34.0)
                                .px(16.0)
                                .gap(6.0)
                                .radius(17.0)
                                .center()
                                .bg(Color::WHITE.with_alpha(0.92 + 0.08 * edit_h))
                                .scale(bounce(ui, edit_id, 1.03, 0.95))
                                .child(text("Edit profile", bold(13.0, Color::BLACK))),
                        )
                        .child(
                            row()
                                .id(st_id)
                                .h(34.0)
                                .px(16.0)
                                .gap(6.0)
                                .radius(17.0)
                                .center()
                                .bg(Color::WHITE.with_alpha(0.10 + 0.08 * st_h))
                                .scale(bounce(ui, st_id, 1.03, 0.95))
                                .child(icon("settings", 14.0, *TEXT))
                                .child(text("Settings", bold(13.0, *TEXT))),
                        ),
                ),
        );

    let (total_plays, total_mins, unique_artists, liked_count) = match snap {
        Some(sn) => {
            let plays: usize = sn.song_stats.values().map(|s| s.plays).sum();
            let secs: f64 = sn.song_stats.values().map(|s| s.play_time_ms as f64 / 1000.0).sum();
            (plays, (secs / 60.0).round() as usize, sn.artist_stats.len(), sn.liked_songs.len())
        }
        None => (0, 0, 0, 0),
    };

    let stat_tile = |label: &'static str, value: String| {
        col()
            .grow(1.0)
            .min_w(0.0)
            .p(16.0)
            .gap(4.0)
            .radius(18.0)
            .bg(*SURFACE)
            .stroke(1.0, *BORDER_SUBTLE)
            .child(text(label, font(11.5, *TEXT_SECONDARY)))
            .child(text_raw(value, bold(22.0, *TEXT)))
    };
    let stats_row = row()
        .w_full()
        .gap(12.0)
        .child(stat_tile("Total plays", format!("{total_plays}")))
        .child(stat_tile("Minutes listened", format!("{total_mins}")))
        .child(stat_tile("Artists", format!("{unique_artists}")))
        .child(stat_tile("Liked songs", format!("{liked_count}")));

    // Top songs from snapshot
    let mut top_songs_col = col().w_full().gap(6.0);
    if let Some(sn) = snap {
        let mut songs: Vec<(&SongItem, usize)> = sn
            .liked_songs
            .iter()
            .chain(sn.recent_songs.iter())
            .filter_map(|s| {
                let p = sn.song_stats.get(&s.id).map(|st| st.plays).unwrap_or(0);
                Some((s, p))
            })
            .collect();
        songs.sort_by(|a, b| b.1.cmp(&a.1));
        songs.dedup_by(|a, b| a.0.id == b.0.id);
        let queue: Vec<SongItem> = songs.iter().take(10).map(|(s, _)| (*s).clone()).collect();
        for (i, (song, plays)) in songs.into_iter().take(8).enumerate() {
            let rid = id_at("pfv-song", i);
            let h = hover(ui, rid);
            let is_playing = you.playing == Some(song.id.as_str());
            if ui.clicked(rid) && action.is_none() {
                action = Some(Action::Play { queue: queue.clone(), index: i });
            }
            let art = covers
                .get(&song.thumbnail, 42.0, 42.0)
                .map(|img| image(img).size(42.0, 42.0).radius(8.0).no_shrink())
                .unwrap_or_else(|| div().size(42.0, 42.0).radius(8.0).bg(Color::WHITE.with_alpha(0.08)).no_shrink());
            top_songs_col = top_songs_col.child(
                row()
                    .id(rid)
                    .w_full()
                    .p(8.0)
                    .gap(12.0)
                    .radius(12.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(if is_playing { 0.12 } else { 0.04 + 0.05 * h }))
                    .child(text_raw(format!("{}", i + 1), bold(12.5, *TEXT_TERTIARY)).w(20.0))
                    .child(art)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text_raw(song.title.clone(), bold(13.5, if is_playing { *ACCENT } else { *TEXT }).lines(1)))
                            .child(text_raw(song.artist_names(), font(11.5, *TEXT_SECONDARY).lines(1))),
                    )
                    .child(text_raw(format!("{plays} plays"), font(11.5, *TEXT_TERTIARY))),
            );
        }
    }

    // Top artists from snapshot
    let mut artists_row = row().w_full().wrap().gap(10.0);
    if let Some(sn) = snap {
        let mut arts: Vec<(&String, usize)> = sn.artist_stats.iter().map(|(name, st)| (name, st.plays)).collect();
        arts.sort_by(|a, b| b.1.cmp(&a.1));
        for (i, (name, plays)) in arts.into_iter().take(12).enumerate() {
            let aid = id_at("pfv-art", i);
            let h = hover(ui, aid);
            if ui.clicked(aid) && action.is_none() {
                action = Some(Action::Artist { id: String::new(), name: name.clone() });
            }
            artists_row = artists_row.child(
                row()
                    .id(aid)
                    .h(38.0)
                    .px(14.0)
                    .gap(8.0)
                    .radius(19.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.06 + 0.07 * h))
                    .stroke(1.0, *BORDER_SUBTLE)
                    .scale(bounce(ui, aid, 1.03, 0.96))
                    .child(text_raw(name.clone(), bold(12.5, *TEXT).lines(1)))
                    .child(text_raw(format!("{plays}"), font(11.0, *TEXT_TERTIARY))),
            );
        }
    }

    let body = col()
        .w_full()
        .h_full()
        .scroll_y(id("pfv-scroll"))
        .clip()
        .pad(24.0, 28.0, 120.0, 28.0)
        .gap(20.0)
        .child(hero)
        .child(stats_row)
        .child(
            col()
                .w_full()
                .gap(10.0)
                .child(text("Top songs", bold(17.0, *TEXT)))
                .child(top_songs_col),
        )
        .child(
            col()
                .w_full()
                .gap(10.0)
                .child(text("Top artists", bold(17.0, *TEXT)))
                .child(artists_row),
        );

    (body, action)
}
