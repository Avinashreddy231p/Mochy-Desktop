// the downloads page: offline songs and playlists with summary stats, search, filters, sorting, quality badges, live speed/ETA, and expandable playlists

use crate::downloads::{offline_song, supported, Download, DownloadPlaylist, Status};
use crate::gfx::Color;
use crate::i18n::{tr, tr_str};
use crate::theme::{bold, font, ACCENT, ACCENT_INK, BORDER_SUBTLE, SURFACE, SURFACE_HOVER, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, image, row, text, El, Id, Ui};
use crate::widgets::{bounce, filter_capsule, hover, text_field, TextFieldOpts};
use mochy_core::youtube::models::SongItem;
use std::collections::HashMap;

pub(crate) const DL_FILTERS: [&str; 5] = ["All", "Ready", "Downloading", "Failed", "Missing lyrics"];
pub(crate) const DL_SORTS: [&str; 6] = ["Recent", "Rank", "Title", "Artist", "Size", "Quality"];

#[derive(Default)]
pub(crate) struct DownloadsUi {
    pub search: String,
    pub filter: usize,
    pub sort: usize,
    pub sort_open: bool,
    pub expanded_playlist: Option<String>,
    pub delete_armed_playlist: Option<String>,
}

pub(crate) enum Action {
    Play(Vec<SongItem>, usize),
    Shuffle(Vec<SongItem>),
    Remove { id: String, cancel: bool },
    Retry(SongItem),
    RetryAllFailed(Vec<SongItem>),
    ClearFailed(Vec<String>),
    CancelAll(Vec<String>),
    RetryPlaylist(DownloadPlaylist),
    RetryLyrics(Option<String>),
    ImportLyrics(SongItem),
    SaveCovers,
    Ungroup(String),
    DeletePlaylist(String),
    OpenFolder(Option<String>),
    OpenSettings,
    Menu(SongItem),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn view<'a>(
    state: &mut DownloadsUi,
    ui: &mut Ui,
    covers: &mut super::Covers<'_>,
    downloads: &[Download],
    playlists: &[DownloadPlaylist],
    song_stats: Option<&HashMap<String, mochy_core::library::EntityStat>>,
    left: f32,
    right: f32,
    viewport: (f32, f32),
) -> (El<'a>, Option<Action>) {
    let (body, overlay, action) = content(state, ui, covers, downloads, playlists, song_stats, left, right, viewport, true);
    let page = col()
        .scroll_y(id("downloads-scroll"))
        .w_full()
        .h_full()
        .pad(96.0, right, 128.0, left)
        .gap(14.0)
        .child(text("Downloads", bold(44.0, *TEXT).tracking(-0.05)))
        .child(body);
    (div().w_full().h_full().child(page).child_opt(overlay), action)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn content<'a>(
    state: &mut DownloadsUi,
    ui: &mut Ui,
    covers: &mut super::Covers<'_>,
    downloads: &[Download],
    playlists: &[DownloadPlaylist],
    song_stats: Option<&HashMap<String, mochy_core::library::EntityStat>>,
    left: f32,
    right: f32,
    viewport: (f32, f32),
    standalone: bool,
) -> (El<'a>, Option<El<'a>>, Option<Action>) {
    let mut out = col().w_full().gap(12.0);
    let mut action = None;

    let ready_all: Vec<&Download> = downloads.iter().filter(|d| matches!(d.status, Status::Ready { .. })).collect();
    let active_all: Vec<&Download> = downloads.iter().filter(|d| matches!(d.status, Status::Downloading { .. })).collect();
    let failed_all: Vec<&Download> = downloads.iter().filter(|d| matches!(d.status, Status::Failed(_))).collect();
    let total_bytes: u64 = ready_all.iter().map(|d| d.file_bytes()).sum();
    let missing_lyrics = ready_all.iter().any(|d| !d.has_lyrics);
    let missing_covers = ready_all.iter().any(|d| d.cover_file.is_none()) || playlists.iter().any(|p| p.cover_file.is_none());

    // summary stats line
    let mut stats_parts = vec![
        format!("{} {}", ready_all.len(), tr_str(if ready_all.len() == 1 { "song" } else { "songs" })),
        size(total_bytes),
    ];
    if !playlists.is_empty() {
        stats_parts.push(format!("{} {}", playlists.len(), tr_str(if playlists.len() == 1 { "playlist" } else { "playlists" })));
    }
    if !active_all.is_empty() {
        stats_parts.push(format!("{} {}", active_all.len(), tr_str("downloading")));
    }
    if !failed_all.is_empty() {
        stats_parts.push(format!("{} {}", failed_all.len(), tr_str("failed")));
    }
    out = out.child(text(stats_parts.join(" · "), font(13.0, *TEXT_SECONDARY)));

    // global action bar
    let play_all_id = id("downloads-play-all");
    let shuffle_id = id("downloads-shuffle-all");
    let retry_failed_id = id("downloads-retry-failed");
    let clear_failed_id = id("downloads-clear-failed");
    let cancel_all_id = id("downloads-cancel-all");
    let retry_lyrics_id = id("downloads-retry-lyrics");
    let save_covers_id = id("downloads-save-covers");
    let open_folder_id = id("downloads-open-folder");
    let settings_id = id("downloads-settings");

    let mut bar = row().w_full().wrap().align_center().gap(8.0);
    if !ready_all.is_empty() {
        bar = bar
            .child(primary_pill(ui, play_all_id, "play", "Play all"))
            .child(button(ui, shuffle_id, "Shuffle"));
        if ui.clicked(play_all_id) {
            let songs: Vec<_> = downloads.iter().filter_map(offline_song).collect();
            if !songs.is_empty() {
                action = Some(Action::Play(songs, 0));
            }
        }
        if ui.clicked(shuffle_id) {
            let songs: Vec<_> = downloads.iter().filter_map(offline_song).collect();
            if !songs.is_empty() {
                action = Some(Action::Shuffle(songs));
            }
        }
    }
    if !failed_all.is_empty() {
        bar = bar
            .child(button(ui, retry_failed_id, "Retry failed"))
            .child(button(ui, clear_failed_id, "Clear failed"));
        if ui.clicked(retry_failed_id) {
            action = Some(Action::RetryAllFailed(failed_all.iter().map(|d| d.song.clone()).collect()));
        }
        if ui.clicked(clear_failed_id) {
            action = Some(Action::ClearFailed(failed_all.iter().map(|d| d.song.id.clone()).collect()));
        }
    }
    if !active_all.is_empty() {
        bar = bar.child(button(ui, cancel_all_id, "Cancel all"));
        if ui.clicked(cancel_all_id) {
            action = Some(Action::CancelAll(active_all.iter().map(|d| d.song.id.clone()).collect()));
        }
    }
    if missing_lyrics {
        bar = bar.child(button(ui, retry_lyrics_id, "Retry missing lyrics"));
        if ui.clicked(retry_lyrics_id) {
            action = Some(Action::RetryLyrics(None));
        }
    }
    if missing_covers {
        bar = bar.child(button(ui, save_covers_id, "Save missing covers"));
        if ui.clicked(save_covers_id) {
            action = Some(Action::SaveCovers);
        }
    }
    bar = bar
        .child(button(ui, open_folder_id, "Open folder"))
        .child(button(ui, settings_id, "Settings"));
    if ui.clicked(open_folder_id) {
        action = Some(Action::OpenFolder(None));
    }
    if ui.clicked(settings_id) {
        action = Some(Action::OpenSettings);
    }
    out = out.child(bar);

    if downloads.is_empty() && playlists.is_empty() {
        return (
            out.child(
                col()
                    .w_full()
                    .py(48.0)
                    .center()
                    .gap(8.0)
                    .child(icon("download", 32.0, *TEXT_TERTIARY))
                    .child(text("No downloads yet", bold(16.0, *TEXT)))
                    .child(text("Downloaded songs are available here without internet.", font(13.0, *TEXT_SECONDARY))),
            ),
            None,
            action,
        );
    }

    // search + filter + sort dropdown controls
    let search_id = id("downloads-search");
    let (sort_btn, sort_overlay, picked_sort) = crate::widgets::sort_dropdown(ui, "downloads-sort", &DL_SORTS, state.sort, &mut state.sort_open, viewport.0);
    if let Some(idx) = picked_sort {
        state.sort = idx;
    }

    let filter_bar = filter_capsule(ui, "dl-filter", &DL_FILTERS, state.filter);
    for i in 0..DL_FILTERS.len() {
        if ui.clicked(crate::ui::id_at("dl-filter", i)) {
            state.filter = i;
        }
    }

    let (search_el, _, _) = text_field(
        ui,
        search_id,
        &mut state.search,
        TextFieldOpts {
            placeholder: "Search downloads…",
            clearable: true,
            icon: Some("search"),
            height: 36.0,
            radius: 18.0,
            ..TextFieldOpts::default()
        },
    );
    let search_box = div().min_w(180.0).grow(1.0).child(search_el);

    out = out.child(
        row().w_full().wrap().align_center().gap(10.0)
            .child(search_box)
            .child(sort_btn),
    );
    out = out.child(filter_bar);

    let query = state.search.trim().to_ascii_lowercase();
    let tracks_map: HashMap<_, _> = downloads.iter().map(|t| (t.song.id.as_str(), t)).collect();

    // playlist cards (shown on All or when query matches playlist)
    let visible_playlists: Vec<&DownloadPlaylist> = if state.filter == 0 {
        playlists.iter().filter(|p| {
            query.is_empty() || p.title.to_ascii_lowercase().contains(&query)
        }).collect()
    } else {
        Vec::new()
    };

    for playlist in &visible_playlists {
        let (card, clicked) = playlist_view(state, ui, covers, playlist, &tracks_map);
        out = out.child(card);
        action = clicked.or(action);
    }

    // filter + sort downloads
    let mut filtered: Vec<&Download> = downloads.iter().filter(|d| {
        let matches_filter = match state.filter {
            1 => matches!(d.status, Status::Ready { .. }),
            2 => matches!(d.status, Status::Downloading { .. }),
            3 => matches!(d.status, Status::Failed(_)),
            4 => matches!(d.status, Status::Ready { .. }) && !d.has_lyrics,
            _ => true,
        };
        if !matches_filter {
            return false;
        }
        if query.is_empty() {
            return true;
        }
        d.song.title.to_ascii_lowercase().contains(&query)
            || d.song.artist_names().to_ascii_lowercase().contains(&query)
            || d.song.album.as_ref().is_some_and(|a| a.name.to_ascii_lowercase().contains(&query))
    }).collect();

    filtered.sort_by(|a, b| {
        let tier = |d: &Download| match d.status {
            Status::Downloading { .. } => 0u8,
            Status::Failed(_) => 1u8,
            Status::Ready { .. } => 2u8,
        };
        let ta = tier(a);
        let tb = tier(b);
        if state.filter == 0 && ta != tb {
            return ta.cmp(&tb);
        }
        match state.sort {
            1 => {
                let sa = song_stats.and_then(|m| m.get(&a.song.id));
                let sb = song_stats.and_then(|m| m.get(&b.song.id));
                let ra = sa.map(|s| s.rank).filter(|&r| r > 0).unwrap_or(usize::MAX);
                let rb = sb.map(|s| s.rank).filter(|&r| r > 0).unwrap_or(usize::MAX);
                ra.cmp(&rb)
                    .then_with(|| sb.map_or(0, |s| s.plays).cmp(&sa.map_or(0, |s| s.plays)))
                    .then_with(|| sb.map_or(0, |s| s.play_time_ms).cmp(&sa.map_or(0, |s| s.play_time_ms)))
            }
            2 => a.song.title.to_ascii_lowercase().cmp(&b.song.title.to_ascii_lowercase()),
            3 => a.song.artist_names().to_ascii_lowercase().cmp(&b.song.artist_names().to_ascii_lowercase()),
            4 => b.file_bytes().cmp(&a.file_bytes()),
            5 => b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)).then_with(|| b.sample_rate.unwrap_or(0).cmp(&a.sample_rate.unwrap_or(0))),
            _ => b.downloaded_at.unwrap_or(0).cmp(&a.downloaded_at.unwrap_or(0)),
        }
    });

    if filtered.is_empty() && visible_playlists.is_empty() {
        let clear_id = id("downloads-clear-filters");
        if ui.clicked(clear_id) {
            state.search.clear();
            state.filter = 0;
        }
        return (
            out.child(
                col()
                    .w_full()
                    .py(36.0)
                    .center()
                    .gap(10.0)
                    .child(text("No matching downloads", bold(15.0, *TEXT)))
                    .child(button(ui, clear_id, "Clear filters")),
            ),
            sort_overlay,
            action,
        );
    }

    let playable_queue: Vec<SongItem> = filtered.iter().filter_map(|d| offline_song(d)).collect();
    let can_import = !crate::system::MOBILE && (if standalone { left + right } else { 0.0 }) + 590.0 <= viewport.0;

    for (index, download) in filtered.iter().enumerate() {
        let song = &download.song;
        let row_id = id(&format!("download-row-{}", song.id));
        let art_id = id(&format!("download-art-{}", song.id));
        let remove = id(&format!("download-remove-{}", song.id));
        let retry = id(&format!("download-retry-{}", song.id));
        let redownload = id(&format!("download-redownload-{}", song.id));
        let retry_lyric = id(&format!("download-retry-lyrics-{}", song.id));
        let import_lyric = id(&format!("download-import-lyrics-{}", song.id));
        let open_dir_id = id(&format!("download-open-{}", song.id));

        let mut details = col().min_w(0.0).grow(1.0).gap(4.0);
        let mut title_row = row().align_center().gap(8.0).min_w(0.0)
            .child(text(song.title.clone(), bold(15.0, *TEXT).lines(1)));
        if let Some(q) = download.quality_label() {
            title_row = title_row.child(
                div().px(6.0).py(2.0).radius(5.0).no_shrink()
                    .bg(Color::WHITE.with_alpha(0.10))
                    .child(text(q, bold(10.0, *TEXT_SECONDARY))),
            );
        }
        details = details.child(title_row);
        details = details.child(text(song.artist_names(), font(12.0, *TEXT_SECONDARY).lines(1)));

        let remove_label = match &download.status {
            Status::Downloading { bytes, total, speed_bps } => {
                let speed_txt = if *speed_bps > 1024.0 {
                    format!(" · {}/s", size(*speed_bps as u64))
                } else {
                    String::new()
                };
                let eta_txt = match (*total, *speed_bps) {
                    (Some(t), sp) if t > *bytes && sp > 1024.0 => {
                        let secs = ((t - *bytes) as f64 / sp).ceil() as u64;
                        format!(" · {}", format_eta(secs))
                    }
                    _ => String::new(),
                };
                let progress = if *bytes > 0 && *total == Some(*bytes) {
                    format!("Audio · {}", tr_str("Finishing download…"))
                } else if let Some(total) = total.filter(|total| *total > 0) {
                    let fraction = (*bytes as f64 / total as f64).clamp(0.0, 1.0) as f32;
                    details = details.child(
                        div().w_full().h(4.0).radius(2.0).clip()
                            .bg(Color::WHITE.with_alpha(0.15))
                            .child(div().w_pct(fraction).h_full().bg(*ACCENT)),
                    );
                    format!("Audio · {:.0}% · {} / {}{}{}", (fraction * 100.0).floor(), size(*bytes), size(total), speed_txt, eta_txt)
                } else {
                    format!("Audio · {}{}", size(*bytes), speed_txt)
                };
                details = details.child(text(progress, font(12.0, *TEXT_SECONDARY)));
                match &download.video_status {
                    crate::downloads::VideoStatus::Downloading { bytes: vb, total: vt, speed_bps: vs, height } => {
                        let q_lbl = match height {
                            Some(h) if *h >= 2160 => "4K",
                            Some(h) if *h >= 1440 => "2K",
                            Some(h) if *h > 0 => "HD",
                            _ => "",
                        };
                        let prefix = if q_lbl.is_empty() { "Video".to_string() } else { format!("Video {q_lbl}") };
                        let vspeed = if *vs > 1024.0 { format!(" · {}/s", size(*vs as u64)) } else { String::new() };
                        let veta = match (*vt, *vs) {
                            (Some(t), sp) if t > *vb && sp > 1024.0 => format!(" · {}", format_eta(((t - *vb) as f64 / sp).ceil() as u64)),
                            _ => String::new(),
                        };
                        let vtxt = if let Some(total) = vt.filter(|t| *t > 0) {
                            let frac = (*vb as f64 / total as f64).clamp(0.0, 1.0) as f32;
                            details = details.child(
                                div().w_full().h(4.0).radius(2.0).clip()
                                    .bg(Color::WHITE.with_alpha(0.15))
                                    .child(div().w_pct(frac).h_full().bg(Color::hex(0xFF3355))),
                            );
                            format!("{prefix} · {:.0}% · {} / {}{}{}", (frac * 100.0).floor(), size(*vb), size(total), vspeed, veta)
                        } else {
                            format!("{prefix} · {}{}", size(*vb), vspeed)
                        };
                        details = details.child(text(vtxt, font(11.5, *TEXT_SECONDARY)));
                    }
                    crate::downloads::VideoStatus::Ready { bytes: vb, height, .. } => {
                        let res = if *height >= 2160 { "4K".to_string() } else if *height >= 1440 { "2K".to_string() } else if *height > 0 { format!("{height}p") } else { String::new() };
                        details = details.child(text(format!("Video {res} · {} saved", size(*vb)), font(11.5, Color::hex(0x6EE7B7))));
                    }
                    crate::downloads::VideoStatus::Failed(msg) => {
                        details = details.child(text(format!("Video: {msg}"), font(11.5, Color::hex(0xFF8282))));
                    }
                    crate::downloads::VideoStatus::None => {}
                }
                "Cancel"
            }
            Status::Ready { bytes } => {
                let mut meta_parts = vec![size(*bytes)];
                if let Some(dur) = download.duration.filter(|&d| d > 0.0) {
                    meta_parts.push(format_duration(dur));
                }
                let mut video_bar: Option<f32> = None;
                match &download.video_status {
                    crate::downloads::VideoStatus::Ready { bytes: vb, height, .. } => {
                        let res = if *height >= 2160 { "4K".to_string() } else if *height >= 1440 { "2K".to_string() } else if *height > 0 { format!("{height}p") } else { "Saved".to_string() };
                        meta_parts.push(format!("Video {res} ({})", size(*vb)));
                    }
                    crate::downloads::VideoStatus::Downloading { bytes: vb, total: vt, speed_bps: vs, height } => {
                        let res = match height {
                            Some(h) if *h >= 2160 => " 4K",
                            Some(h) if *h >= 1440 => " 2K",
                            Some(h) if *h > 0 => " HD",
                            _ => "",
                        };
                        let prog_txt = match vt {
                            Some(t) if *t > 0 => {
                                let pct = ((*vb as f64 / *t as f64) * 100.0).clamp(0.0, 100.0);
                                video_bar = Some((pct / 100.0) as f32);
                                format!("Downloading video{res} · {} / {} ({:.0}%)", size(*vb), size(*t), pct)
                            }
                            _ => format!("Downloading video{res} · {}", size(*vb)),
                        };
                        let vspeed = if *vs > 1024.0 { format!(" · {}/s", size(*vs as u64)) } else { String::new() };
                        meta_parts.push(format!("{prog_txt}{vspeed}"));
                    }
                    crate::downloads::VideoStatus::Failed(_) => {
                        meta_parts.push("Video failed".into());
                    }
                    crate::downloads::VideoStatus::None => {
                        meta_parts.push("No video".into());
                    }
                }
                meta_parts.push(tr_str(if download.has_lyrics { "Lyrics saved" } else { "No lyrics" }).into());
                if download.has_about {
                    meta_parts.push(tr_str("About saved").into());
                }
                details = details.child(text(meta_parts.join(" · "), font(12.0, *TEXT_SECONDARY)));
                if let Some(frac) = video_bar {
                    details = details.child(
                        div()
                            .w_full()
                            .h(3.0)
                            .radius(1.5)
                            .bg(Color::WHITE.with_alpha(0.12))
                            .clip()
                            .child(div().w_pct(frac.clamp(0.02, 1.0) * 100.0).h(3.0).radius(1.5).bg(*ACCENT)),
                    );
                }
                if !download.has_lyrics && ui.clicked(retry_lyric) {
                    action = Some(Action::RetryLyrics(Some(song.id.clone())));
                }
                if can_import && ui.clicked(import_lyric) {
                    action = Some(Action::ImportLyrics(song.clone()));
                }
                if ui.clicked(open_dir_id) {
                    action = Some(Action::OpenFolder(Some(song.id.clone())));
                }
                if ui.clicked(redownload) {
                    action = Some(Action::Retry(song.clone()));
                }
                "Remove"
            }
            Status::Failed(message) => {
                details = details
                    .child(text(tr_str("Download failed"), bold(12.0, Color::hex(0xFF8282))))
                    .child(text(crate::i18n::tr_exact(message).unwrap_or(message).to_string(), font(12.0, *TEXT_SECONDARY)));
                if ui.clicked(retry) {
                    action = Some(Action::Retry(song.clone()));
                }
                "Remove"
            }
        };

        let is_ready = matches!(download.status, Status::Ready { .. });
        let row_glow = hover(ui, row_id);
        if ui.context_clicked(row_id) {
            action = Some(Action::Menu(song.clone()));
        } else if is_ready && ui.clicked(row_id) && action.is_none() {
            if let Some(pos) = playable_queue.iter().position(|item| item.id == song.id) {
                action = Some(Action::Play(playable_queue.clone(), pos));
            }
        }
        if ui.clicked(remove) {
            action = Some(Action::Remove { id: song.id.clone(), cancel: matches!(download.status, Status::Downloading { .. }) });
        }

        let mut actions = row().align_center().gap(6.0).no_shrink();
        match download.status {
            Status::Ready { .. } => {
                actions = actions
                    .child_if(!download.has_lyrics, || button(ui, retry_lyric, "Retry lyrics"))
                    .child_if(can_import, || button(ui, import_lyric, "Import lyrics"))
                    .child(icon_btn(ui, open_dir_id, "folder", "Open folder"));
            }
            Status::Failed(_) => {
                actions = actions.child(button(ui, retry, "Try again"));
            }
            Status::Downloading { .. } => {}
        }
        let visible = ui.rect(art_id).map_or(index < 10, |rect| rect.bottom() > 0.0 && rect.y < viewport.1);
        let art = cover(covers, if visible { download.cover_file.as_deref() } else { None }, "download", 48.0).id(art_id);

        out = out.child(
            row()
                .id(row_id)
                .w_full()
                .align_center()
                .gap(12.0)
                .px(14.0)
                .py(11.0)
                .radius(14.0)
                .bg(SURFACE.lerp(*SURFACE_HOVER, row_glow * if is_ready { 1.0 } else { 0.4 }))
                .child(art)
                .child(details)
                .child(actions.child(button(ui, remove, remove_label))),
        );
    }

    (out, sort_overlay, action)
}

fn playlist_view<'a>(
    state: &mut DownloadsUi,
    ui: &mut Ui,
    covers: &mut super::Covers<'_>,
    playlist: &DownloadPlaylist,
    tracks: &HashMap<&str, &Download>,
) -> (El<'a>, Option<Action>) {
    let play = id(&format!("offline-playlist-play-{}", playlist.id));
    let retry = id(&format!("offline-playlist-retry-{}", playlist.id));
    let ungroup = id(&format!("offline-playlist-ungroup-{}", playlist.id));
    let delete_id = id(&format!("offline-playlist-delete-{}", playlist.id));
    let expand_id = id(&format!("offline-playlist-expand-{}", playlist.id));

    let mut ready = 0;
    let mut active = 0;
    let mut supported_count = 0;
    let mut total_bytes = 0u64;
    for song in playlist.songs.iter().filter(|song| supported(song)) {
        supported_count += 1;
        match tracks.get(song.id.as_str()) {
            Some(d) => match d.status {
                Status::Ready { bytes } => {
                    ready += 1;
                    total_bytes += bytes;
                }
                Status::Downloading { .. } => active += 1,
                _ => {}
            },
            None => {}
        }
    }
    let total = playlist.songs.len();
    let missing = supported_count - ready - active;
    let unavailable = total - supported_count;
    let mut status = format!("{ready}/{total} {}", tr_str("available offline"));
    if total_bytes > 0 {
        status.push_str(&format!(" · {}", size(total_bytes)));
    }
    if active > 0 {
        status.push_str(&format!(" · {active} {}", tr_str("in progress")));
    }
    if unavailable > 0 {
        status.push_str(&format!(" · {unavailable} {}", tr_str("not downloadable")));
    }

    let is_expanded = state.expanded_playlist.as_deref() == Some(playlist.id.as_str());
    let is_armed = state.delete_armed_playlist.as_deref() == Some(playlist.id.as_str());

    let mut action = None;
    if ui.clicked(expand_id) {
        state.expanded_playlist = if is_expanded { None } else { Some(playlist.id.clone()) };
    }
    if ready > 0 && ui.clicked(play) {
        let songs = playlist.songs.iter().filter(|song| supported(song))
            .filter_map(|song| offline_song(tracks.get(song.id.as_str())?)).collect();
        action = Some(Action::Play(songs, 0));
    } else if missing > 0 && ui.clicked(retry) {
        action = Some(Action::RetryPlaylist(playlist.clone()));
    } else if ui.clicked(ungroup) {
        action = Some(Action::Ungroup(playlist.id.clone()));
    } else if ui.clicked(delete_id) {
        if is_armed {
            state.delete_armed_playlist = None;
            action = Some(Action::DeletePlaylist(playlist.id.clone()));
        } else {
            state.delete_armed_playlist = Some(playlist.id.clone());
        }
    }

    let mut title_col = col().min_w(0.0).grow(1.0).gap(5.0)
        .child(text(playlist.title.clone(), bold(15.0, *TEXT).lines(1)))
        .child(text(status, font(12.0, *TEXT_SECONDARY)));
    if supported_count > 0 && (ready < supported_count || active > 0) {
        let frac = (ready as f32 / supported_count as f32).clamp(0.0, 1.0);
        title_col = title_col.child(
            div().w_full().h(4.0).radius(2.0).clip()
                .bg(Color::WHITE.with_alpha(0.14))
                .child(div().w_pct(frac).h_full().bg(*ACCENT)),
        );
    }

    let mut card = col().w_full().gap(10.0).px(14.0).py(12.0).radius(14.0).bg(*SURFACE).stroke(1.0, *BORDER_SUBTLE)
        .child(
            row().align_center().gap(12.0)
                .child(cover(covers, playlist.cover_file.as_deref(), "playlistPlay", 56.0))
                .child(title_col)
                .child(button(ui, expand_id, if is_expanded { "Hide tracks" } else { "Show tracks" })),
        )
        .child(
            row().gap(8.0).wrap()
                .child_if(ready > 0, || primary_pill(ui, play, "play", if ready == total { "Play playlist" } else { "Play downloaded songs" }))
                .child_if(missing > 0, || button(ui, retry, "Retry missing songs"))
                .child(button(ui, ungroup, "Ungroup playlist"))
                .child(danger_button(ui, delete_id, if is_armed { "Confirm delete" } else { "Delete with songs" })),
        );

    if is_expanded {
        let mut track_list = col().w_full().gap(6.0).pad(6.0, 0.0, 0.0, 0.0);
        let ready_songs: Vec<SongItem> = playlist.songs.iter()
            .filter_map(|s| offline_song(tracks.get(s.id.as_str())?))
            .collect();
        let mut ordered_songs: Vec<&SongItem> = playlist.songs.iter().collect();
        ordered_songs.sort_by_key(|song| match tracks.get(song.id.as_str()).map(|e| &e.status) {
            Some(Status::Downloading { bytes, speed_bps, .. }) if *bytes > 0 || *speed_bps > 0.0 => 0u8,
            Some(Status::Downloading { .. }) => 1u8,
            Some(Status::Failed(_)) => 2u8,
            Some(Status::Ready { .. }) => 3u8,
            None if supported(song) => 4u8,
            None => 5u8,
        });
        for song in ordered_songs {
            let entry = tracks.get(song.id.as_str());
            let row_key = id(&format!("pl-track-{}-{}", playlist.id, song.id));
            let retry_one = id(&format!("pl-retry-{}-{}", playlist.id, song.id));
            let cancel_one = id(&format!("pl-cancel-{}-{}", playlist.id, song.id));
            let (status_label, progress_frac, fail_reason) = match entry.map(|e| &e.status) {
                Some(Status::Ready { bytes }) => (size(*bytes), None, None),
                Some(Status::Downloading { bytes, total, speed_bps }) if *bytes > 0 || *speed_bps > 0.0 => {
                    let speed_txt = if *speed_bps > 0.0 { format!(" · {}/s", size(*speed_bps as u64)) } else { String::new() };
                    if let Some(tot) = (*total).filter(|&t| t > 0) {
                        let frac = (*bytes as f32 / tot as f32).clamp(0.0, 1.0);
                        let lbl = format!("{} · {:.0}%{}{}", tr_str("Downloading"), frac * 100.0, if *bytes > 0 { format!(" · {}", size(*bytes)) } else { String::new() }, speed_txt);
                        (lbl, Some(frac), None)
                    } else {
                        (format!("{} · {}{}", tr_str("Downloading"), size(*bytes), speed_txt), Some(0.0), None)
                    }
                }
                Some(Status::Downloading { .. }) => (tr_str("Queued").into(), None, None),
                Some(Status::Failed(reason)) => (tr_str("Failed").into(), None, Some(reason.as_str())),
                None if supported(song) => (tr_str("Missing").into(), None, None),
                None => (tr_str("Not downloadable").into(), None, None),
            };
            let is_ready = matches!(entry.map(|e| &e.status), Some(Status::Ready { .. }));
            let is_downloading = matches!(entry.map(|e| &e.status), Some(Status::Downloading { .. }));
            let is_failed = matches!(entry.map(|e| &e.status), Some(Status::Failed(_)));
            let show_retry = !is_ready && !is_downloading && supported(song);
            let show_remove = is_downloading || is_failed;
            if ui.context_clicked(row_key) {
                action = Some(Action::Menu(song.clone()));
            } else if is_ready && ui.clicked(row_key) {
                if let Some(pos) = ready_songs.iter().position(|s| s.id == song.id) {
                    action = Some(Action::Play(ready_songs.clone(), pos));
                }
            }
            if show_remove && ui.clicked(cancel_one) {
                action = Some(Action::Remove { id: song.id.clone(), cancel: is_downloading });
            } else if show_retry && ui.clicked(retry_one) {
                action = Some(Action::Retry(song.clone()));
            }
            let cancel_lit = if show_remove { hover(ui, cancel_one) } else { 0.0 };
            let status_color = if is_downloading {
                *ACCENT
            } else if is_failed {
                Color::hex(0xff8a80)
            } else {
                *TEXT_SECONDARY
            };
            track_list = track_list.child(
                col()
                    .id(row_key)
                    .w_full()
                    .radius(8.0)
                    .clip()
                    .bg(Color::WHITE.with_alpha(if is_ready { 0.04 } else { 0.02 }))
                    .child(
                        row()
                            .w_full()
                            .align_center()
                            .gap(10.0)
                            .px(10.0)
                            .py(7.0)
                            .child(col().min_w(0.0).grow(1.0).gap(2.0)
                                .child(text(song.title.clone(), bold(13.0, if is_ready || is_downloading { *TEXT } else { *TEXT_SECONDARY }).lines(1)))
                                .child(text(song.artist_names(), font(11.5, *TEXT_TERTIARY).lines(1)))
                                .child_opt(fail_reason.filter(|r| !r.trim().is_empty()).map(|r| text(r.to_string(), font(11.0, Color::hex(0xff8a80)).lines(1)))))
                            .child(text(status_label, font(11.5, status_color)).no_shrink())
                            .child_if(show_retry, || button(ui, retry_one, "Retry"))
                            .child_if(show_remove, || {
                                row()
                                    .id(cancel_one)
                                    .size(26.0, 26.0)
                                    .no_shrink()
                                    .radius(13.0)
                                    .center()
                                    .bg(Color::WHITE.with_alpha(0.06 + 0.10 * cancel_lit))
                                    .child(icon("close", 11.0, TEXT_SECONDARY.lerp(Color::hex(0xff8a80), cancel_lit)))
                            }),
                    )
                    .child_opt(progress_frac.map(|frac| {
                        div()
                            .w_full()
                            .h(3.0)
                            .bg(Color::WHITE.with_alpha(0.10))
                            .child_if(frac > 0.005, || div().w_pct(frac).h_full().bg(*ACCENT))
                    })),
            );
        }
        card = card.child(track_list);
    }

    (card, action)
}

fn cover<'a>(covers: &mut super::Covers<'_>, file: Option<&str>, fallback: &'static str, size: f32) -> El<'a> {
    let art = file.and_then(|file| covers.get(file, size, size));
    div().size(size, size).no_shrink().radius(8.0).clip().center().bg(Color::WHITE.with_alpha(0.06))
        .child(match art {
            Some(art) => image(art).size(size, size),
            None => icon(fallback, 20.0, *TEXT_SECONDARY),
        })
}

pub(crate) fn primary_pill<'a>(ui: &mut Ui, key: Id, glyph: &'static str, label: &'static str) -> El<'a> {
    let glow = hover(ui, key);
    let press = bounce(ui, key, 1.0, 0.96);
    row().id(key).center().h(36.0).px(16.0).gap(7.0).radius(18.0).no_shrink()
        .bg(ACCENT.lerp(Color::WHITE, glow * 0.12))
        .scale(press)
        .child(icon(glyph, 12.0, *ACCENT_INK))
        .child(text(label, bold(12.5, *ACCENT_INK)))
}

pub(crate) fn button<'a>(ui: &mut Ui, key: Id, label: &'static str) -> El<'a> {
    let glow = hover(ui, key);
    row().id(key).center().h(36.0).px(13.0).radius(18.0).no_shrink()
        .bg(Color::WHITE.with_alpha(0.08 + 0.10 * glow))
        .child(text(label, bold(12.0, *TEXT)))
}

fn danger_button<'a>(ui: &mut Ui, key: Id, label: &'static str) -> El<'a> {
    let glow = hover(ui, key);
    row().id(key).center().h(36.0).px(13.0).radius(18.0).no_shrink()
        .bg(Color::hex(0x78282C).lerp(Color::hex(0xA53438), glow))
        .child(text(label, bold(12.0, *TEXT)))
}

fn icon_btn<'a>(ui: &mut Ui, key: Id, glyph: &'static str, _label: &'static str) -> El<'a> {
    let glow = hover(ui, key);
    div().id(key).center().size(34.0, 34.0).radius(17.0).no_shrink()
        .bg(Color::WHITE.with_alpha(0.06 + 0.10 * glow))
        .child(icon(glyph, 15.0, *TEXT_SECONDARY))
}

fn size(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}

fn format_duration(secs: f64) -> String {
    let total = secs.round() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

fn format_eta(secs: u64) -> String {
    if secs < 60 {
        tr(format!("{secs}s left").into()).into_owned()
    } else {
        tr(format!("{}m {}s left", secs / 60, secs % 60).into()).into_owned()
    }
}
