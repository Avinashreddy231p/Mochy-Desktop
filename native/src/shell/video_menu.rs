// the YouTube video options page in the song menu, mirroring Switch provider (toggle, source selector, quality pills, search, reload)

use super::settings_prefs::{canvas_high_quality, set_pref, yt_video_enabled};
use super::sheet::head;
use super::{Shell, Tab};
use crate::gfx::Color;
use crate::theme::{bold, font, MENU_LIT, MENU_TILE, TEXT};
use crate::ui::{col, icon, id, id_at, row, text, text_raw, El, Ui};
use crate::widgets::{bounce, hover};
use mochy_core::modules::built_in::FLOW_VIDEO;
use serde_json::json;

const MUTED: Color = Color::WHITE.with_alpha(0.56);
const QUALITIES: [(&str, &str); 6] = [
    ("2160", "4K"),
    ("1440", "2K"),
    ("1080", "1080p"),
    ("720", "720p"),
    ("480", "480p"),
    ("360", "360p"),
];

fn flow_module(shell: &Shell) -> Option<mochy_core::modules::Module> {
    shell.modules.list.iter().find(|m| m.id == FLOW_VIDEO).cloned()
}

fn flow_enabled(shell: &Shell) -> bool {
    flow_module(shell).map_or(true, |m| m.enabled)
}

fn flow_max_height(shell: &Shell) -> String {
    flow_module(shell)
        .and_then(|m| m.settings.iter().find(|s| s.key == "max_height").map(|s| m.value(s)))
        .unwrap_or_else(|| if canvas_high_quality(&shell.settings) { "720".into() } else { "480".into() })
}

fn refresh_current_video(shell: &mut Shell) {
    if !yt_video_enabled(&shell.settings) {
        return;
    }
    if let Some(song) = shell.current.clone() {
        let hq = flow_max_height(shell).parse::<u32>().unwrap_or(720) >= 720;
        shell.backend.video_stream(song, hq);
    }
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("sheet-back")) {
        shell.sheet.step_back();
        return;
    }
    if ui.clicked(id("vid-toggle")) {
        let was = yt_video_enabled(&shell.settings);
        set_pref(&mut shell.settings, &["nowPlaying", "ytVideoBackground"], json!(!was));
        shell.backend.update_settings(shell.settings.clone());
        if !was {
            refresh_current_video(shell);
        }
        return;
    }
    if ui.clicked(id("vid-src-flow")) {
        if let Some(mut m) = flow_module(shell) {
            if !m.enabled {
                m.enabled = true;
                shell.backend.module_save(m);
            }
        }
        refresh_current_video(shell);
        return;
    }
    if ui.clicked(id("vid-src-classic")) {
        if let Some(mut m) = flow_module(shell) {
            if m.enabled {
                m.enabled = false;
                shell.backend.module_save(m);
            }
        }
        refresh_current_video(shell);
        return;
    }
    for (i, &(val, _)) in QUALITIES.iter().enumerate() {
        if ui.clicked(id_at("vid-q", i)) {
            if let Some(mut m) = flow_module(shell) {
                m.values.insert("max_height".into(), val.into());
                m.enabled = true;
                shell.backend.module_save(m);
            }
            let hq = val.parse::<u32>().unwrap_or(720) >= 720;
            set_pref(&mut shell.settings, &["nowPlaying", "canvasHighQuality"], json!(hq));
            shell.backend.update_settings(shell.settings.clone());
            refresh_current_video(shell);
            return;
        }
    }
    if ui.clicked(id("vid-reload")) {
        refresh_current_video(shell);
        shell.toast("Reloading video stream…".into());
        return;
    }
    if ui.clicked(id("vid-search")) {
        if let Some(song) = shell.current.clone() {
            let query = format!("{} {} official video", song.title, song.artist_names());
            shell.sheet.close();
            shell.full_open = false;
            shell.tab = Tab::Search;
            shell.search.query = query.clone();
            shell.search.filter = 2; // Videos tab
            shell.backend.search(&query, Some("videos"), shell.settings.hide_explicit);
        }
    }
}

pub(super) fn build<'a>(shell: &Shell, ui: &mut Ui) -> (Vec<El<'a>>, f32) {
    let on = yt_video_enabled(&shell.settings);
    let use_flow = flow_enabled(shell);
    let max_h = flow_max_height(shell);

    let toggle_id = id("vid-toggle");
    let t_lit = hover(ui, toggle_id);
    let toggle_row = row()
        .id(toggle_id)
        .w_full()
        .h(46.0)
        .px(12.0)
        .radius(14.0)
        .align_center()
        .justify_between()
        .bg(MENU_TILE.lerp(*MENU_LIT, t_lit))
        .scale(bounce(ui, toggle_id, 1.0, 0.98))
        .child(
            row()
                .gap(10.0)
                .align_center()
                .child(icon("play", 15.0, *TEXT))
                .child(text("YouTube video", bold(13.5, *TEXT))),
        )
        .child(
            row()
                .h(24.0)
                .px(10.0)
                .radius(12.0)
                .center()
                .bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.14) })
                .child(text(if on { "On" } else { "Off" }, bold(11.5, if on { Color::BLACK } else { *TEXT }))),
        );

    let mut q_pills = row().gap(6.0).wrap();
    for (i, &(val, label)) in QUALITIES.iter().enumerate() {
        let me = id_at("vid-q", i);
        let active = max_h == val;
        let lit = hover(ui, me);
        q_pills = q_pills.child(
            row()
                .id(me)
                .h(28.0)
                .px(11.0)
                .radius(14.0)
                .center()
                .bg(if active { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit) })
                .scale(bounce(ui, me, 1.0, 0.95))
                .child(text(label, bold(12.0, if active { Color::BLACK } else { *TEXT }))),
        );
    }

    let flow_id = id("vid-src-flow");
    let f_lit = hover(ui, flow_id);
    let flow_card = col()
        .id(flow_id)
        .w_full()
        .p(12.0)
        .gap(10.0)
        .radius(14.0)
        .bg(MENU_TILE.lerp(*MENU_LIT, if use_flow { 0.35 } else { f_lit }))
        .stroke(1.0, if use_flow { Color::WHITE.with_alpha(0.18) } else { Color::TRANSPARENT })
        .child(
            row()
                .gap(10.0)
                .align_center()
                .child(row().size(38.0, 38.0).radius(10.0).center().bg(Color::hex(0x3b3556)).child(icon("sparkles", 17.0, Color::WHITE)))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text_raw("Flow Video Engine", bold(14.0, *TEXT).lines(1)))
                        .child(text(if use_flow { "Active · 7-client cached ladder" } else { "Tap to use Flow Video Engine" }, font(11.5, MUTED).lines(1))),
                ),
        )
        .child(q_pills);

    let classic_id = id("vid-src-classic");
    let c_lit = hover(ui, classic_id);
    let classic_card = row()
        .id(classic_id)
        .w_full()
        .p(12.0)
        .gap(10.0)
        .radius(14.0)
        .align_center()
        .bg(MENU_TILE.lerp(*MENU_LIT, if !use_flow { 0.35 } else { c_lit }))
        .stroke(1.0, if !use_flow { Color::WHITE.with_alpha(0.18) } else { Color::TRANSPARENT })
        .child(row().size(38.0, 38.0).radius(10.0).center().bg(Color::hex(0x2a2a30)).child(icon("play", 16.0, Color::WHITE)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text_raw("Classic", bold(14.0, *TEXT).lines(1)))
                .child(text(if !use_flow { "Active · visionOS & iOS fallback" } else { "Tap to switch to Classic" }, font(11.5, MUTED).lines(1))),
        );

    let action_row = |ui: &mut Ui, me: &'static str, glyph: &'static str, label: &'static str| -> El<'a> {
        let rid = id(me);
        let lit = hover(ui, rid);
        row()
            .id(rid)
            .w_full()
            .h(40.0)
            .px(12.0)
            .gap(10.0)
            .radius(12.0)
            .align_center()
            .bg(MENU_TILE.lerp(*MENU_LIT, lit))
            .scale(bounce(ui, rid, 1.0, 0.98))
            .child(icon(glyph, 14.0, *TEXT))
            .child(text(label, bold(13.0, *TEXT)))
    };

    let search_row = action_row(ui, "vid-search", "search", "Search through YouTube videos");
    let reload_row = action_row(ui, "vid-reload", "update", "Reload video stream");

    let body = vec![
        head(ui, "YouTube video"),
        text("Choose video source, quality, or search manually.", font(12.5, MUTED)).px(4.0),
        toggle_row,
        flow_card,
        classic_card,
        search_row,
        reload_row,
    ];
    (body, 430.0)
}
