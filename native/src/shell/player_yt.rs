// Exact YouTube desktop video player UI with Quality popup, Select video picker, subtitle box,
// and keyboard shortcuts. Activated automatically when the shareable `youtube-video` Look module is enabled.

use super::cover_fade;
use super::lyrics;
use super::player::clock;
use super::queue;
use super::settings_prefs::{animations_enabled, pref_str, set_pref};
use super::{LyricsState, Shell};
use crate::gfx::{Align, Color, Rect, Scene, TextSystem};
use crate::theme::{bold, font, BORDER_GLASS, SURFACE, TEXT, TEXT_SECONDARY};
use crate::transport::play_glyph;
use crate::ui::{col, div, icon, id, id_at, row, text, text_raw, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};
use serde_json::json;

const YT_RED: Color = Color::hex(0xFF0033);
const CONTROLS_IDLE_SECS: f32 = 3.5;
const EDGE_PAD: f32 = 18.0;
const BAR_H: f32 = 42.0;

const QUALITIES: [(&str, &str, u32); 7] = [
    ("auto", "Auto", 2160),
    ("2160", "2160p", 2160),
    ("1440", "1440p", 1440),
    ("1080", "1080p", 1080),
    ("720", "720p", 720),
    ("480", "480p", 480),
    ("360", "360p", 360),
];

fn live_quality_badge(res: Option<(u32, u32)>) -> Option<&'static str> {
    let (rw, rh) = res?;
    if rh >= 2160 || rw >= 3840 {
        Some("4K")
    } else if rh >= 1440 || rw >= 2560 {
        Some("2K")
    } else if rh >= 720 || rw >= 1280 {
        Some("HD")
    } else {
        None
    }
}

#[derive(Default)]
struct YtUiState {
    controls_shown: bool,
    last_touch: f32,
    last_pointer: Option<(f32, f32)>,
    cc_on: bool,
    cc_init: bool,
    cc_menu_open: bool,
    cc_style: u8, // 0 = Traditional, 1 = Kinetic (multi-size floating words)
    custom_font_family: Option<std::sync::Arc<str>>,
    custom_font_name: Option<String>,
    custom_font_init: bool,
    text_outline: bool,
    text_outline_init: bool,
    sub_size_pct: f32,
    sub_size_init: bool,
    whole_fit: bool,
    fit_init: bool,
    queue_open: bool,
    pre_mute_vol: f32,
    // double-click ±10s seek flash
    last_click_at: f32,
    last_click_right: bool,
    flash_fwd: bool,
    flash_secs: i32,
    flash_at: f32,
    // Select video picker state
    picker_query: String,
    picker_last_edit: f32,
    picker_dirty: bool,
    picker_choice: i32, // -1 = Automatic, -2 = None, >= 0 = index in shell.yt_choices
    loading_since: Option<f32>,
    loading_base_pct: u64,
    // True vertical scroll position (0 = full video, >0 = video scrolls up revealing watch page below)
    page_scroll: f32,
    right_tab: u8, // 0 = Queue, 1 = Lyrics
    last_right_tab: u8,
    last_lyric_idx: Option<usize>,
    last_q_idx: Option<usize>,
    about_fetched_for: String,
    about_source_idx: u8, // 0 = Genius, 1 = Wikipedia, 2 = Musixmatch
}

fn current_quality_key(shell: &Shell) -> &str {
    pref_str(&shell.settings, &["nowPlaying", "videoQuality"], "auto")
}

fn current_quality_max_h(shell: &Shell) -> u32 {
    let key = current_quality_key(shell);
    QUALITIES.iter().find(|(k, _, _)| *k == key).map(|(_, _, h)| *h).unwrap_or(1080)
}

fn saved_link(shell: &Shell, song_id: &str) -> Option<String> {
    shell
        .settings
        .prefs
        .pointer(&format!("/nowPlaying/videoLinks/{song_id}"))
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn save_link(shell: &mut Shell, song_id: &str, value: Option<&str>) {
    if !shell.settings.prefs.is_object() {
        shell.settings.prefs = json!({});
    }
    if !shell.settings.prefs.get("nowPlaying").is_some_and(|v| v.is_object()) {
        shell.settings.prefs["nowPlaying"] = json!({});
    }
    if !shell.settings.prefs["nowPlaying"].get("videoLinks").is_some_and(|v| v.is_object()) {
        shell.settings.prefs["nowPlaying"]["videoLinks"] = json!({});
    }
    if let Some(map) = shell.settings.prefs["nowPlaying"]["videoLinks"].as_object_mut() {
        match value {
            Some(v) => { map.insert(song_id.to_string(), json!(v)); }
            None => { map.remove(song_id); }
        }
    }
    shell.backend.update_settings(shell.settings.clone());
}

pub(super) fn draw(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    w: f32,
    h: f32,
    time: f32,
) {
    let s = scene.scale();
    let full = Rect::new(0.0, 0.0, w, h);
    let anim = animations_enabled(&shell.settings);

    // Read live settings from the active youtube-video Look module
    let sub_bg_alpha = shell
        .theme
        .setting("subtitleBg")
        .and_then(|v| v.parse::<f32>().ok())
        .map(|p| (p / 100.0).clamp(0.0, 1.0))
        .unwrap_or(0.78);
    // Load persisted custom subtitle font & outline preference once on startup
    {
        let (need_font_init, need_outline_init) = {
            let st = ui.memory::<YtUiState>(id("yt-state"));
            (!st.custom_font_init, !st.text_outline_init)
        };
        if need_outline_init {
            let saved_outline = super::settings_prefs::pref_bool(&shell.settings, &["nowPlaying", "subtitleOutline"], false);
            let st = ui.memory::<YtUiState>(id("yt-state"));
            st.text_outline_init = true;
            st.text_outline = saved_outline;
        }
        if need_font_init {
            ui.memory::<YtUiState>(id("yt-state")).custom_font_init = true;
            let saved = pref_str(&shell.settings, &["nowPlaying", "subtitleFontPath"], "").to_string();
            if !saved.is_empty() {
                let path = std::path::PathBuf::from(&saved);
                if let Some(fam) = text_system.load_custom_font(&path) {
                    let st = ui.memory::<YtUiState>(id("yt-state"));
                    st.custom_font_family = Some(std::sync::Arc::from(fam.as_str()));
                    st.custom_font_name = Some(fam);
                }
            }
        }
    }
    // Load newly picked custom font file from the CC menu file picker
    if let Some(path) = shell.yt_pending_font.take() {
        if let Some(fam) = text_system.load_custom_font(&path) {
            let st = ui.memory::<YtUiState>(id("yt-state"));
            st.custom_font_family = Some(std::sync::Arc::from(fam.as_str()));
            st.custom_font_name = Some(fam.clone());
            set_pref(
                &mut shell.settings,
                &["nowPlaying", "subtitleFontPath"],
                serde_json::json!(path.to_string_lossy().to_string()),
            );
            shell.backend.update_settings(shell.settings.clone());
            shell.toast(format!("Loaded font: {fam}"));
        } else {
            shell.toast("Couldn't load font file.".to_string());
        }
    }
    let sub_size_mod = shell
        .theme
        .setting("subtitleSize")
        .and_then(|v| v.parse::<f32>().ok())
        .map(|p| p.clamp(50.0, 500.0))
        .unwrap_or(100.0);
    let sub_size_scale = {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        if !st.sub_size_init {
            st.sub_size_init = true;
            st.sub_size_pct = sub_size_mod;
        }
        (st.sub_size_pct / 100.0).clamp(0.5, 5.0)
    };
    let mod_fit_default = shell.theme.setting("videoFit").map(|v| v != "fill").unwrap_or(true);
    let accent = shell.theme.accent(YT_RED);

    // Handle one-frame actions
    if ui.clicked(id("yt-play")) {
        shell.toggle_play();
    }
    if ui.clicked(id("yt-mute")) {
        let cur = shell.player.volume();
        let next = if cur > 0.001 {
            ui.memory::<YtUiState>(id("yt-state")).pre_mute_vol = cur;
            0.0
        } else {
            let saved = ui.memory::<YtUiState>(id("yt-state")).pre_mute_vol;
            if saved > 0.01 { saved } else { 0.7 }
        };
        shell.player.set_volume(next);
        shell.save_volume();
    }
    if ui.clicked(id("yt-cc")) {
        let open = {
            let st = ui.memory::<YtUiState>(id("yt-state"));
            st.cc_menu_open = !st.cc_menu_open;
            st.cc_menu_open
        };
        if open {
            shell.yt_quality_open = false;
            shell.yt_picker_open = false;
        }
    }
    if ui.clicked(id("yt-cc-toggle")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        st.cc_on = !st.cc_on;
    }
    if ui.clicked(id("yt-cc-style-0")) {
        ui.memory::<YtUiState>(id("yt-state")).cc_style = 0;
    }
    if ui.clicked(id("yt-cc-style-1")) {
        ui.memory::<YtUiState>(id("yt-state")).cc_style = 1;
    }
    if ui.clicked(id("yt-cc-minus")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        let step = if st.sub_size_pct > 200.0 { 25.0 } else { 10.0 };
        st.sub_size_pct = (st.sub_size_pct - step).clamp(50.0, 500.0);
    }
    if ui.clicked(id("yt-cc-plus")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        let step = if st.sub_size_pct >= 200.0 { 25.0 } else { 10.0 };
        st.sub_size_pct = (st.sub_size_pct + step).clamp(50.0, 500.0);
    }
    for (pi, pct) in [50.0_f32, 100.0, 150.0, 200.0, 300.0, 500.0].into_iter().enumerate() {
        if ui.clicked(id_at("yt-cc-preset", pi)) {
            ui.memory::<YtUiState>(id("yt-state")).sub_size_pct = pct;
        }
    }
    if ui.clicked(id("yt-cc-lyrics-menu")) {
        ui.memory::<YtUiState>(id("yt-state")).cc_menu_open = false;
        super::lyrics_menu::open(shell, id("yt-cc"));
    }
    if ui.clicked(id("yt-cc-add-font")) {
        shell.backend.pick_font();
    }
    if ui.clicked(id("yt-cc-reset-font")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        st.custom_font_family = None;
        st.custom_font_name = None;
        set_pref(&mut shell.settings, &["nowPlaying", "subtitleFontPath"], serde_json::json!(""));
        shell.backend.update_settings(shell.settings.clone());
        shell.toast("Reset subtitle font to default.".to_string());
    }
    if ui.clicked(id("yt-cc-outline")) {
        let next = {
            let st = ui.memory::<YtUiState>(id("yt-state"));
            st.text_outline = !st.text_outline;
            st.text_outline
        };
        set_pref(&mut shell.settings, &["nowPlaying", "subtitleOutline"], serde_json::json!(next));
        shell.backend.update_settings(shell.settings.clone());
    }
    if ui.clicked(id("yt-fit")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        st.whole_fit = !st.whole_fit;
    }
    if ui.clicked(id("yt-queue")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        st.queue_open = !st.queue_open;
        if st.queue_open {
            st.right_tab = 0;
            st.cc_menu_open = false;
            st.page_scroll = 0.0;
        }
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if ui.clicked(id("yt-mini")) {
        shell.window_request = Some(super::WindowRequest::ToggleMiniPlayer);
    }
    if ui.clicked(id("yt-settings")) {
        shell.yt_quality_open = !shell.yt_quality_open;
        if shell.yt_quality_open {
            shell.yt_picker_open = false;
            ui.memory::<YtUiState>(id("yt-state")).cc_menu_open = false;
        }
    }
    if ui.clicked(id("yt-scrim")) {
        shell.yt_quality_open = false;
        shell.yt_picker_open = false;
        ui.memory::<YtUiState>(id("yt-state")).cc_menu_open = false;
        ui.blur();
    }
    if ui.clicked(id("yt-find")) {
        shell.yt_quality_open = false;
        shell.yt_picker_open = true;
        ui.focus(id("yt-picker-search"));
        if let Some(song) = shell.current.clone() {
            let q = format!("{} {}", song.title, song.artist_names()).trim().to_string();
            let choice = match saved_link(shell, &song.id).as_deref() {
                Some("none") => -2,
                Some(_) => 0,
                None => -1,
            };
            let st = ui.memory::<YtUiState>(id("yt-state"));
            st.picker_query = q.clone();
            st.picker_dirty = false;
            st.picker_choice = choice;
            shell.yt_choices.clear();
            shell.yt_choices_loading = true;
            shell.backend.search_videos(song.id, q);
        }
    }
    if ui.clicked(id("yt-picker-close")) {
        shell.yt_picker_open = false;
        ui.blur();
    }
    if ui.clicked(id("yt-pick-auto")) {
        ui.memory::<YtUiState>(id("yt-state")).picker_choice = -1;
    }
    if ui.clicked(id("yt-pick-none")) {
        ui.memory::<YtUiState>(id("yt-state")).picker_choice = -2;
    }
    if ui.clicked(id("yt-pick-local")) {
        if let Some(song) = shell.current.clone() {
            let max_h = current_quality_max_h(shell);
            save_link(shell, &song.id, None);
            shell.request_yt_video(song, max_h);
        }
        shell.yt_picker_open = false;
        ui.blur();
    }
    if ui.clicked(id("yt-pick-folder")) {
        if let Some(song) = shell.current.clone() {
            shell.backend.pick_local_video(song.id);
        }
        shell.yt_picker_open = false;
        ui.blur();
    }
    if ui.clicked(id("yt-pick-save")) {
        let choice = ui.memory::<YtUiState>(id("yt-state")).picker_choice;
        if let Some(song) = shell.current.clone() {
            let max_h = current_quality_max_h(shell);
            match choice {
                -1 => {
                    save_link(shell, &song.id, None);
                    ui.memory::<YtUiState>(id("yt-state")).loading_since = Some(time);
                    ui.memory::<YtUiState>(id("yt-state")).loading_base_pct = 10;
                    shell.request_yt_video(song, max_h);
                }
                -2 => {
                    save_link(shell, &song.id, Some("none"));
                    ui.memory::<YtUiState>(id("yt-state")).loading_since = None;
                    shell.yt_video_image = None;
                }
                idx if idx >= 0 => {
                    if let Some(chosen) = shell.yt_choices.get(idx as usize).cloned() {
                        save_link(shell, &song.id, Some(&chosen.id));
                        ui.memory::<YtUiState>(id("yt-state")).loading_since = Some(time);
                        ui.memory::<YtUiState>(id("yt-state")).loading_base_pct = 10;
                        shell.request_yt_video(song, max_h);
                    }
                }
                _ => {}
            }
        }
        shell.yt_picker_open = false;
        ui.blur();
    }
    for i in 0..shell.yt_choices.len().min(12) {
        if ui.clicked(id_at("yt-pick-item", i)) {
            ui.memory::<YtUiState>(id("yt-state")).picker_choice = i as i32;
        }
    }
    for (i, (key, _, max_h)) in QUALITIES.into_iter().enumerate() {
        if ui.clicked(id_at("yt-q", i)) {
            shell.yt_quality_open = false;
            set_pref(&mut shell.settings, &["nowPlaying", "videoQuality"], json!(key));
            shell.backend.update_settings(shell.settings.clone());
            if let Some(song) = shell.current.clone() {
                ui.memory::<YtUiState>(id("yt-state")).loading_since = Some(time);
                ui.memory::<YtUiState>(id("yt-state")).loading_base_pct = 10;
                shell.request_yt_video(song, max_h);
            }
        }
    }
    if ui.clicked(id("yt-more-close")) {
        ui.memory::<YtUiState>(id("yt-state")).page_scroll = 0.0;
    }
    if ui.clicked(id("yt-rtab-lyrics")) {
        ui.memory::<YtUiState>(id("yt-state")).right_tab = 1;
    }
    if ui.clicked(id("yt-rtab-queue")) {
        ui.memory::<YtUiState>(id("yt-state")).right_tab = 0;
    }
    if ui.clicked(id("yt-about-src")) {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        st.about_source_idx = (st.about_source_idx + 1) % 3;
    }
    if ui.clicked(id("yt-watch-like")) {
        shell.toggle_like();
    }
    if ui.clicked(id("yt-watch-play")) {
        shell.toggle_play();
    }
    if ui.clicked(id("yt-watch-find")) {
        shell.yt_quality_open = false;
        shell.yt_picker_open = true;
        ui.focus(id("yt-picker-search"));
        if let Some(song) = shell.current.clone() {
            let q = format!("{} {}", song.title, song.artist_names()).trim().to_string();
            let choice = match saved_link(shell, &song.id).as_deref() {
                Some("none") => -2,
                Some(_) => 0,
                None => -1,
            };
            let st = ui.memory::<YtUiState>(id("yt-state"));
            st.picker_query = q.clone();
            st.picker_dirty = false;
            st.picker_choice = choice;
            shell.yt_choices.clear();
            shell.yt_choices_loading = true;
            shell.backend.search_videos(song.id, q);
        }
    }
    if ui.clicked(id("yt-watch-quality")) {
        shell.yt_quality_open = !shell.yt_quality_open;
        if shell.yt_quality_open {
            shell.yt_picker_open = false;
        }
    }
    if ui.clicked(id("yt-watch-dl")) {
        if let Some(song) = shell.current.clone() {
            let dl_state = shell.backend.downloads.rows().into_iter().find(|d| d.song.id == song.id);
            match dl_state.as_ref().map(|d| (&d.status, &d.video_status)) {
                Some((crate::downloads::Status::Ready { .. }, crate::downloads::VideoStatus::None | crate::downloads::VideoStatus::Failed(_))) => {
                    shell.backend.download_video_only(song);
                    shell.toast("Downloading video...".to_string());
                }
                Some((crate::downloads::Status::Ready { .. }, _))
                | Some((crate::downloads::Status::Downloading { .. }, _)) => {
                    shell.full_open = false;
                    shell.show_downloads();
                }
                _ => {
                    shell.backend.download_song(song, true);
                    shell.toast("Downloading song...".to_string());
                }
            }
        }
    }
    if ui.clicked(id("yt-close-bottom")) {
        shell.full_open = false;
    }
    if ui.clicked(id("yt-fs")) {
        shell.window_request = Some(super::WindowRequest::ToggleFullscreen);
    }
    if ui.released_from(id("yt-seek")) {
        if let Some(at) = ui.scrub_fraction(id("yt-seek")) {
            shell.seek(f64::from(at) * shell.duration().max(0.0));
        }
    }

    // True website-style scroll: scrolling down slides the video upward and reveals the watch page below it
    let scroll_dy = ui.input.wheel + ui.input.scroll_direct;
    let right_scroll_pos = ui.scroll_offset(id("yt-watch-right-scroll"));
    let q_scroll_pos = ui.scroll_offset(id("fpq-list"));
    let about_scroll_pos = ui.scroll_offset(id("yt-about-scroll"));
    // Handle horizontal volume slider drag/release in bottom bar
    if let Some(frac) = ui.scrub_fraction(id("yt-vol-slider")) {
        shell.player.set_volume(frac.clamp(0.0, 1.0));
    }
    if ui.released_from(id("yt-vol-slider")) {
        shell.save_volume();
    }

    let cc_menu_open = ui.memory::<YtUiState>(id("yt-state")).cc_menu_open;
    let can_scroll_page = !shell.yt_picker_open && !shell.yt_quality_open && !cc_menu_open;

    let pointer = ui.input.pointer;
    let is_down = ui.input.down;
    let right_w_est = if w >= 860.0 { (w * 0.39).clamp(340.0, 440.0) } else { 0.0 };
    let over_right_col = pointer.is_some_and(|(px, py)| {
        right_w_est > 0.0 && px >= (w - 24.0 - right_w_est) && py >= (h - 460.0).max(40.0)
    });
    let over_details_card = pointer.is_some_and(|(px, py)| {
        ui.rect(id("yt-details-card"))
            .is_some_and(|r| px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h)
    });
    let (cc_on, whole_fit, queue_open, page_scroll, right_tab, controls_wanted, flash) = {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        if !st.cc_init {
            st.cc_init = true;
            st.cc_on = true;
        }
        if !st.fit_init {
            st.fit_init = true;
            st.whole_fit = mod_fit_default;
        }
        if can_scroll_page && !st.queue_open {
            let base_max_s = (h * 0.92).max(460.0);
            let col_h_est = 472.0_f32;
            let content_bottom_at_base = (h - base_max_s).max(0.0) + 50.0 + col_h_est + 12.0 + 200.0 + 16.0;
            let max_extra = (content_bottom_at_base - h).max(0.0);
            let max_s = base_max_s + max_extra;
            if scroll_dy > 0.0 && st.page_scroll < max_s && !over_right_col && !over_details_card {
                st.page_scroll = (st.page_scroll + scroll_dy).min(max_s);
            } else if scroll_dy > 0.0 && st.page_scroll <= 1.0 {
                st.page_scroll = (st.page_scroll + scroll_dy).min(max_s);
            } else if scroll_dy < 0.0 && st.page_scroll > 0.0 {
                let can_scroll_up = if over_details_card {
                    about_scroll_pos <= 1.0
                } else if !over_right_col {
                    true
                } else if st.right_tab == 0 {
                    q_scroll_pos <= 1.0
                } else {
                    right_scroll_pos <= 1.0
                };
                if can_scroll_up {
                    st.page_scroll = (st.page_scroll + scroll_dy).max(0.0);
                }
            }
        }
        if pointer != st.last_pointer && pointer.is_some() {
            st.last_pointer = pointer;
            st.controls_shown = true;
            st.last_touch = time;
        }
        if is_down || !shell.playing() || st.queue_open || st.cc_menu_open || st.page_scroll > 1.0 || shell.yt_quality_open || shell.yt_picker_open {
            st.controls_shown = true;
            st.last_touch = time;
        } else if st.controls_shown && (time - st.last_touch) > CONTROLS_IDLE_SECS {
            st.controls_shown = false;
        }
        let flash = if st.flash_secs > 0 && (time - st.flash_at) < 0.75 {
            Some((st.flash_fwd, st.flash_secs, 1.0 - ((time - st.flash_at) / 0.75).clamp(0.0, 1.0)))
        } else {
            None
        };
        (st.cc_on, st.whole_fit, st.queue_open, st.page_scroll, st.right_tab, st.controls_shown, flash)
    };
    let vy = -page_scroll;
    let watch_top = (h - page_scroll).max(0.0);
    let scrolled_down = page_scroll > 2.0;

    // Auto-fetch SongAbout metadata once per song when user scrolls into the watch page
    if scrolled_down {
        if let Some(song) = shell.current.clone() {
            let need_about = {
                let st = ui.memory::<YtUiState>(id("yt-state"));
                if st.about_fetched_for != song.id {
                    st.about_fetched_for = song.id.clone();
                    true
                } else {
                    false
                }
            };
            if need_about {
                shell.song_about.prepare(&song);
                shell.backend.song_about(song);
                ui.scroll_to(id("yt-about-scroll"), 0.0);
            }
        }
    }

    // Double-click left/right video surface to seek ±10s, single-click toggles controls
    let hit_id = id("yt-surface");
    if ui.clicked(hit_id) {
        let on_right = pointer.is_some_and(|(x, _)| x > w * 0.5);
        let jump = {
            let st = ui.memory::<YtUiState>(id("yt-state"));
            let dbl = (time - st.last_click_at) < 0.34 && st.last_click_right == on_right;
            st.last_click_at = time;
            st.last_click_right = on_right;
            if dbl {
                let chained = st.flash_fwd == on_right && (time - st.flash_at) < 0.90;
                st.flash_fwd = on_right;
                st.flash_secs = if chained { st.flash_secs + 10 } else { 10 };
                st.flash_at = time;
                Some(on_right)
            } else {
                st.controls_shown = !st.controls_shown;
                st.last_touch = time;
                None
            }
        };
        if let Some(fwd) = jump {
            let next = if fwd {
                (shell.position() + 10.0).min(shell.duration().max(0.0))
            } else {
                (shell.position() - 10.0).max(0.0)
            };
            shell.seek(next);
        }
    }

    let controls_t = ui.anim(
        id("yt-controls-t"),
        if controls_wanted { 1.0 } else { 0.0 },
        if !anim { 0.0 } else { 0.22 },
        Curve::FastOutSlowIn,
    );

    // 1. Pitch-black cinema background
    scene.fill(full, 0.0, Color::BLACK);

    // Clip the entire video stage (media + header + subtitles + seekbar + controls) so it NEVER overlaps the watch page below
    let video_clip = Rect::new(0.0, 0.0, w, watch_top);
    if watch_top > 1.0 {
        scene.push_clip(video_clip, 0.0);
    }

    // 2. Centered video (dynamic aspect ratio from stream metadata) / canvas / cover art
    let url = shell.current.as_ref().map(|song| shell.backend.downloads.song_cover(song)).unwrap_or_default();
    let live_img = shell.yt_video_image.or(shell.canvas_image);
    let aspect = match shell.yt_res_label {
        Some((rw, rh)) if rw > 0 && rh > 0 => (rw as f32 / rh as f32).clamp(0.4, 3.5),
        _ => 16.0 / 9.0,
    };
    let media_rect = if whole_fit {
        let fh = h.min(w / aspect);
        let fw = fh * aspect;
        Rect::new((w - fw) * 0.5, vy + (h - fh) * 0.5, fw, fh)
    } else {
        Rect::new(0.0, vy, w, h)
    };
    match live_img {
        Some(img) => scene.image(img, media_rect, 0.0, 1.0),
        None => {
            let still = cover_fade::cover(ui, id("fp-cover"), &url, anim, |u| shell.images.get(&shell.backend, u, media_rect.w, media_rect.h, s));
            still.draw(scene, media_rect, 0.0, 1.0);
        }
    }

    // Transparent click surface behind HUD (only covers the visible video region)
    if watch_top > 0.0 {
        ui.render(scene, text_system, div().id(hit_id).w_full().h_full(), Rect::new(0.0, 0.0, w, watch_top));
    }

    // Live loading / buffering pill with percentage right after selecting a video or changing quality
    let real_pct = shell.yt_video.as_ref().map(|v| v.progress_pct());
    let loading_pct = {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        if let Some(since) = st.loading_since {
            let elapsed = (time - since).max(0.0);
            if elapsed > 10.0 || (elapsed > 0.35 && real_pct == Some(100)) {
                st.loading_since = None;
                None
            } else {
                let live = real_pct.unwrap_or(st.loading_base_pct);
                Some(live.clamp(5, 99))
            }
        } else {
            real_pct.filter(|&p| p < 100)
        }
    };
    if let Some(pct) = loading_pct {
        let stage = match pct {
            0..=19 => "Resolving video…",
            20..=44 => "Fetching metadata…",
            45..=74 => "Buffering video…",
            _ => "Decoding first frame…",
        };
        let bar_w = 180.0_f32;
        let fill_w = (bar_w * (pct as f32 / 100.0)).max(8.0);
        let pill = col()
            .px(18.0)
            .py(12.0)
            .gap(8.0)
            .radius(16.0)
            .center()
            .bg(Color::BLACK.with_alpha(0.76))
            .stroke(1.0, Color::WHITE.with_alpha(0.14))
            .child(text(format!("{stage} {pct}%"), bold(13.0, Color::WHITE)))
            .child(
                div()
                    .w(bar_w)
                    .h(4.0)
                    .radius(2.0)
                    .bg(Color::WHITE.with_alpha(0.18))
                    .clip()
                    .child(div().w(fill_w).h(4.0).radius(2.0).bg(Color::hex(0xFF0033))),
            );
        ui.render(scene, text_system, pill, Rect::new((w - 220.0) * 0.5, (h - 68.0) * 0.5, 220.0, 68.0));
        ui.keep_moving();
    }

    // Double-click ±10s flash badge
    if let Some((fwd, secs, alpha)) = flash {
        let fx = if fwd { w * 0.72 } else { w * 0.28 };
        let lbl = if fwd { format!("+{secs}s") } else { format!("-{secs}s") };
        let pill = row()
            .px(18.0)
            .h(40.0)
            .radius(20.0)
            .center()
            .bg(Color::BLACK.with_alpha(0.62 * alpha))
            .opacity(alpha)
            .child(text(lbl, bold(15.0, Color::WHITE)));
        ui.render(scene, text_system, pill, Rect::new(fx - 48.0, h * 0.5 - 20.0, 96.0, 40.0));
    }

    // 3. Minimalist top-left header: circular dark back-chevron button + plain white title
    if controls_t > 0.01 && vy > -56.0 {
        let title = match &shell.current {
            Some(song) => song.title.clone(),
            None => "Nothing playing".to_string(),
        };
        let back_id = id("fp-close");
        let back_h = hover(ui, back_id);
        let back_btn = row()
            .id(back_id)
            .size(38.0, 38.0)
            .radius(19.0)
            .no_shrink()
            .center()
            .bg(Color::hex(0x1C1C1E).with_alpha(0.78 + 0.16 * back_h))
            .stroke(1.0, Color::WHITE.with_alpha(0.24 + 0.18 * back_h))
            .scale(bounce(ui, back_id, 1.05, 0.92))
            .child(icon("chevronLeft", 16.0, Color::WHITE));
        let header_row = row()
            .h(40.0)
            .gap(16.0)
            .align_center()
            .opacity(controls_t)
            .child(back_btn)
            .child(
                text_raw(title, font(21.0, Color::WHITE).lines(1))
                    .min_w(0.0),
            );
        let max_hw = (w - 140.0).clamp(240.0, 920.0);
        ui.render(scene, text_system, header_row, Rect::new(20.0, vy + 18.0, max_hw, 40.0));
    }

    // Compute floating Queue overlay geometry first so subtitles reserve its space & never overlap it
    let q_t = ui.flag(id("yt-queue-t"), queue_open, if anim { 0.28 } else { 0.0 });
    let qw = (w * 0.34).clamp(320.0, 420.0);
    let qh = (h - 134.0).clamp(260.0, 620.0);
    let qx = w - qw - 18.0;
    let target_qy = (h - 70.0 - qh).max(58.0);
    let qy = target_qy + (1.0 - q_t) * (h - target_qy + 24.0);
    let q_rect = Rect::new(qx, qy, qw, qh);
    let sub_right_edge = (w - EDGE_PAD - q_t * (qw + 20.0)).max(220.0);

    // 4. Subtitle overlay right above the seek bar (Traditional box or Kinetic multi-size floating words)
    // Drawn BEFORE the floating Queue card and strictly clipped/wrapped to the free space on the left.
    let (cc_style, custom_font_fam, text_outline) = {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        (st.cc_style, st.custom_font_family.clone(), st.text_outline)
    };
    if cc_on {
        let now = shell.lyrics_clock();
        let sung = lyrics::sung_line(shell.shown_lyrics(), now);
        if let Some(idx) = sung {
            if let LyricsState::Found(l) = shell.shown_lyrics() {
                if let Some(line) = l.lines.get(idx) {
                    let lift = if controls_t > 0.01 { 72.0 } else { 28.0 };
                    let top_pad = 64.0;
                    let sub_avail_h = (h - lift - top_pad).max(110.0);
                    let sub_clip = Rect::new(0.0, vy + top_pad - 6.0, sub_right_edge + 6.0, sub_avail_h + 12.0);
                    scene.push_clip(sub_clip, 0.0);

                    if cc_style == 1 {
                        // Kinetic editorial style: no box, floating lower-left, lively spring pop-in animation,
                        // auto-wrapped & auto-fitted so the FULL active lyric is ALWAYS visible on screen.
                        if shell.playing() {
                            ui.keep_moving();
                        }
                        let left_x = 32.0;
                        let max_w = (sub_right_edge - left_x).max(180.0);
                        let line_end = l
                            .lines
                            .get(idx + 1)
                            .map(|n| n.time)
                            .unwrap_or(line.time + 4.0)
                            .max(line.time + 0.4);
                        // Smooth line entrance (slides up 14px & fades in over first 0.24s)
                        let line_in = ((now - line.time) / 0.24).clamp(0.0, 1.0) as f32;
                        let line_ease = 1.0 - (1.0 - line_in).powi(3);
                        let line_dy = (1.0 - line_ease) * 14.0;

                        let (words_data, word_elapsed): (Vec<(String, usize)>, f32) = if !line.words.is_empty() {
                            let active_wi = line
                                .words
                                .iter()
                                .rposition(|wd| now >= wd.start - 0.06)
                                .unwrap_or(0);
                            let w_start = line.words.get(active_wi).map(|wd| wd.start).unwrap_or(line.time);
                            let list = line
                                .words
                                .iter()
                                .enumerate()
                                .map(|(wi, wd)| {
                                    let state = if wi < active_wi { 0 } else if wi == active_wi { 1 } else { 2 };
                                    (wd.text.trim().to_string(), state)
                                })
                                .filter(|(t, _)| !t.is_empty())
                                .collect();
                            (list, (now - w_start).max(0.0) as f32)
                        } else {
                            let parts: Vec<&str> = line.text.split_whitespace().collect();
                            let dur = (line_end - line.time).max(0.4);
                            let frac = ((now - line.time) / dur).clamp(0.0, 0.999);
                            let active_wi = if parts.is_empty() { 0 } else { (frac * parts.len() as f64) as usize };
                            let w_start = if parts.is_empty() {
                                line.time
                            } else {
                                line.time + (active_wi as f64 / parts.len() as f64) * dur
                            };
                            let list = parts
                                .into_iter()
                                .enumerate()
                                .map(|(wi, p)| {
                                    let state = if wi < active_wi { 0 } else if wi == active_wi { 1 } else { 2 };
                                    (p.to_string(), state)
                                })
                                .collect();
                            (list, (now - w_start).max(0.0) as f32)
                        };
                        // Snappy overshoot spring pop for the active word
                        let wt_p = (word_elapsed / 0.28).clamp(0.0, 1.0);
                        let pop_scale = 1.0 + 0.14 * (1.0 - wt_p).powi(2) * (wt_p * std::f32::consts::PI).sin() * 2.2;
                        let lift_wave = -7.0 * (1.0 - (1.0 - (word_elapsed / 0.18).clamp(0.0, 1.0)).powi(3));

                        let prev_text = idx
                            .checked_sub(1)
                            .and_then(|pi| l.lines.get(pi))
                            .map(|pl| pl.text.trim().to_string())
                            .filter(|t| !t.is_empty());

                        // Auto-fit font size so every word + wrapped rows fit cleanly inside (max_w, sub_avail_h)
                        let mut base_sz = (24.0 * sub_size_scale).clamp(14.0, 96.0);
                        let mut wrapped_rows: Vec<Vec<(String, usize, f32)>> = Vec::new();
                        let mut row_gap = (base_sz * 0.34).clamp(6.0, 24.0);
                        let mut line_gap = (base_sz * 0.14).clamp(2.0, 12.0);
                        let mut total_h = 0.0_f32;

                        for _pass in 0..4 {
                            let focal_sz = (base_sz * 1.48).clamp(18.0, 128.0);
                            row_gap = (base_sz * 0.32).clamp(5.0, 22.0);
                            line_gap = (base_sz * 0.14).clamp(2.0, 10.0);

                            let prev_h = if let Some(ref pt) = prev_text {
                                let mut pst = bold((base_sz * 0.86).clamp(13.0, 72.0), Color::WHITE.with_alpha(0.84))
                                    .wrap(max_w)
                                    .lines(2)
                                    .tracking(-0.02);
                                if let Some(ref fam) = custom_font_fam {
                                    pst = pst.family(fam.clone());
                                }
                                text_system.measure(pt, &pst).1 + line_gap
                            } else {
                                0.0
                            };

                            wrapped_rows.clear();
                            let mut cur_row: Vec<(String, usize, f32)> = Vec::new();
                            let mut cur_w = 0.0_f32;
                            let mut cur_h = 0.0_f32;
                            let mut widest_word = 0.0_f32;
                            total_h = prev_h;

                            for &(ref wt, state) in &words_data {
                                let fsz = if state == 1 { focal_sz } else { base_sz };
                                let mut wst = bold(fsz, Color::WHITE).tracking(-0.025);
                                if let Some(ref fam) = custom_font_fam {
                                    wst = wst.family(fam.clone());
                                }
                                let (ww, wh) = text_system.measure(wt, &wst);
                                widest_word = widest_word.max(ww);
                                let needed = if cur_row.is_empty() { ww } else { row_gap + ww };
                                if !cur_row.is_empty() && cur_w + needed > max_w {
                                    total_h += cur_h + line_gap;
                                    wrapped_rows.push(std::mem::take(&mut cur_row));
                                    cur_w = ww;
                                    cur_h = wh;
                                } else {
                                    cur_w += needed;
                                    cur_h = cur_h.max(wh);
                                }
                                cur_row.push((wt.clone(), state, fsz));
                            }
                            if !cur_row.is_empty() {
                                total_h += cur_h;
                                wrapped_rows.push(cur_row);
                            }

                            let w_ratio = if widest_word > max_w { max_w / widest_word } else { 1.0 };
                            let h_ratio = if total_h > sub_avail_h { sub_avail_h / total_h } else { 1.0 };
                            let fit = w_ratio.min(h_ratio);
                            if fit >= 0.96 || base_sz <= 14.5 {
                                break;
                            }
                            base_sz = (base_sz * fit * 0.94).max(14.0);
                        }

                        let mut kinetic = col()
                            .w_full()
                            .h_full()
                            .justify_end()
                            .align_start()
                            .gap(line_gap)
                            .opacity(line_ease)
                            .offset(0.0, line_dy);
                        if let Some(pt) = prev_text {
                            let mut pst = bold((base_sz * 0.86).clamp(13.0, 72.0), Color::WHITE.with_alpha(0.76))
                                .lines(2)
                                .tracking(-0.02);
                            if let Some(ref fam) = custom_font_fam {
                                pst = pst.family(fam.clone());
                            }
                            kinetic = kinetic.child(lyric_text(pt, pst, text_outline));
                        }
                        for rwords in wrapped_rows {
                            let mut wrow = row().gap(row_gap).align_end();
                            for (wt, state, fsz) in rwords {
                                let alpha = match state {
                                    1 => 1.0,
                                    0 => 0.90,
                                    _ => 0.38,
                                };
                                let mut wst = bold(fsz, Color::WHITE.with_alpha(alpha)).tracking(-0.025);
                                if let Some(ref fam) = custom_font_fam {
                                    wst = wst.family(fam.clone());
                                }
                                let mut word_el = lyric_text(wt, wst, text_outline);
                                if state == 1 {
                                    word_el = word_el.scale(pop_scale).offset(0.0, lift_wave);
                                }
                                wrow = wrow.child(word_el);
                            }
                            kinetic = kinetic.child(wrow);
                        }

                        let box_h = (total_h + 12.0).max(60.0).min(sub_avail_h);
                        let y = vy + (h - box_h - lift).max(top_pad);
                        ui.render(scene, text_system, kinetic, Rect::new(left_x, y, max_w, box_h));
                    } else {
                        let font_sz = (21.0 * sub_size_scale).clamp(14.0, 96.0);
                        let max_box_h = sub_avail_h.min((h * 0.50).max(72.0));
                        let box_h = (font_sz * 2.8 + 20.0).clamp(42.0, max_box_h);
                        let t_lift = if controls_t > 0.01 { 62.0 } else { 20.0 };
                        let line_w = (sub_right_edge - EDGE_PAD).max(200.0);
                        let y = vy + (h - box_h - t_lift).max(top_pad);
                        let pad_x = (font_sz * 0.52).clamp(10.0, 28.0);
                        let pad_y = (font_sz * 0.20).clamp(4.0, 14.0);
                        let mut tst = bold(font_sz, Color::WHITE)
                            .align(Align::Center)
                            .lines(4)
                            .tracking(-0.01);
                        if let Some(ref fam) = custom_font_fam {
                            tst = tst.family(fam.clone());
                        }
                        let sub_wrap = col()
                            .w_full()
                            .h_full()
                            .justify_end()
                            .align_center()
                            .child(
                                div()
                                    .max_w(line_w)
                                    .pad(pad_y, pad_x, pad_y, pad_x)
                                    .radius(6.0)
                                    .bg(Color::BLACK.with_alpha(sub_bg_alpha))
                                    .child(lyric_text(line.text.clone(), tst, text_outline)),
                            );
                        ui.render(scene, text_system, sub_wrap, Rect::new(EDGE_PAD, y, line_w, box_h));
                    }
                    scene.pop_clip();
                }
            }
        }
    }

    // 5. Floating rounded [ Lyrics | Queue ] overlay card drawn ON TOP of video & subtitles
    if q_t > 0.004 {
        draw_right_panel_card(shell, ui, scene, text_system, q_rect, s, right_tab, q_t);
    }

    // 6. Full-width YouTube seek bar + single bottom control row (scrolls smoothly with the video)
    if controls_t > 0.01 && watch_top > 40.0 {
        let (pos, dur) = (shell.position(), shell.duration());
        let seek_id = id("yt-seek");
        let prog = ui.scrub_fraction(seek_id).unwrap_or_else(|| if dur > 0.0 { (pos / dur) as f32 } else { 0.0 }).clamp(0.0, 1.0);
        let seek_hover = hover(ui, seek_id);
        let bar_y = vy + h - BAR_H - 18.0;
        let bar_w = (w - EDGE_PAD * 2.0).max(1.0);
        let track_h = 3.5 + 2.5 * seek_hover;
        let track_y = bar_y + (14.0 - track_h) * 0.5;
        let thumb_x = EDGE_PAD + bar_w * prog;
        let thumb_r = 6.0 + 2.0 * seek_hover;

        scene.fill(Rect::new(EDGE_PAD, track_y, bar_w, track_h), track_h * 0.5, Color::WHITE.with_alpha(0.30 * controls_t));
        scene.fill(Rect::new(EDGE_PAD, track_y, bar_w * prog, track_h), track_h * 0.5, accent.with_alpha(controls_t));
        scene.fill(
            Rect::new(thumb_x - thumb_r, bar_y + 7.0 - thumb_r, thumb_r * 2.0, thumb_r * 2.0),
            thumb_r,
            accent.with_alpha(controls_t),
        );
        ui.render(scene, text_system, div().id(seek_id).w_full().h_full(), Rect::new(EDGE_PAD, bar_y - 4.0, bar_w, 22.0));

        // Hover timestamp tooltip
        if let Some((px, py)) = ui.input.pointer {
            if py >= bar_y - 8.0 && py <= bar_y + 18.0 && px >= EDGE_PAD && px <= w - EDGE_PAD && dur > 0.0 {
                let frac = ((px - EDGE_PAD) / bar_w).clamp(0.0, 1.0);
                let tip_t = clock(dur * frac as f64);
                let tx = (px - 26.0).clamp(EDGE_PAD, (w - EDGE_PAD - 52.0).max(EDGE_PAD));
                let tip = row()
                    .h(22.0)
                    .radius(6.0)
                    .center()
                    .bg(Color::BLACK.with_alpha(0.84))
                    .child(text(tip_t, bold(11.0, Color::WHITE)));
                ui.render(scene, text_system, tip, Rect::new(tx, bar_y - 26.0, 52.0, 22.0));
            }
        }

        let vol = shell.player.volume().clamp(0.0, 1.0);
        let vol_icon = if vol <= 0.001 { "mute" } else { "volume" };
        let vol_pct_txt = format!("{}%", (vol * 100.0).round() as u32);
        let vol_hover = hover(ui, id("yt-vol-slider"));
        let vol_slider = row()
            .gap(8.0)
            .align_center()
            .child(
                div()
                    .id(id("yt-vol-slider"))
                    .w(88.0)
                    .h(18.0)
                    .center()
                    .child(
                        div()
                            .w(88.0)
                            .h(10.0)
                            .radius(5.0)
                            .bg(Color::WHITE.with_alpha(0.22 + 0.08 * vol_hover))
                            .clip()
                            .child(
                                div()
                                    .w((88.0 * vol).max(if vol > 0.0 { 6.0 } else { 0.0 }))
                                    .h(10.0)
                                    .radius(5.0)
                                    .bg(Color::WHITE.with_alpha(0.92)),
                            ),
                    ),
            )
            .child_if(vol_hover > 0.05 || ui.scrub_fraction(id("yt-vol-slider")).is_some(), || {
                text(vol_pct_txt, bold(11.0, Color::WHITE.with_alpha(0.88)))
            });

        let mute_h = hover(ui, id("yt-mute"));
        let mute_btn = row()
            .id(id("yt-mute"))
            .size(28.0, 32.0)
            .radius(14.0)
            .center()
            .bg(Color::WHITE.with_alpha(0.08 * mute_h))
            .scale(bounce(ui, id("yt-mute"), 1.05, 0.90))
            .child(icon(vol_icon, 16.0, *TEXT));
        let vol_group = row()
            .gap(0.0)
            .align_center()
            .child(mute_btn)
            .child(vol_slider);

        let time_str = format!("{} / {}", clock(pos), clock(dur));
        let left = row()
            .gap(10.0)
            .align_center()
            .child(
                row()
                    .id(id("yt-play"))
                    .size(34.0, 34.0)
                    .radius(17.0)
                    .center()
                    .bg(Color::WHITE.with_alpha(0.08 * hover(ui, id("yt-play"))))
                    .scale(bounce(ui, id("yt-play"), 1.05, 0.90))
                    .child(play_glyph(ui, id("yt-play"), shell.playing(), (14.0, 16.0), Color::WHITE)),
            )
            .child(vol_group)
            .child(text(time_str, font(12.5, Color::WHITE.with_alpha(0.92))));

        let has_video = shell.yt_video_image.is_some();
        let cc_btn = row()
            .id(id("yt-cc"))
            .h(22.0)
            .px(6.0)
            .radius(4.0)
            .center()
            .bg(if cc_on { Color::WHITE } else { Color::WHITE.with_alpha(0.16) })
            .scale(bounce(ui, id("yt-cc"), 1.05, 0.92))
            .child(text("CC", bold(10.5, if cc_on { Color::BLACK } else { Color::WHITE })));

        let q_badge = live_quality_badge(shell.yt_res_label);
        let settings_hd = div()
            .id(id("yt-settings"))
            .size(32.0, 32.0)
            .center()
            .radius(16.0)
            .bg(Color::WHITE.with_alpha(if shell.yt_quality_open { 0.22 } else { 0.08 * hover(ui, id("yt-settings")) }))
            .child(icon("settings", 16.0, Color::WHITE))
            .child_opt(q_badge.map(|b| {
                div()
                    .absolute(Some(2.0), Some(0.0), None, None)
                    .px(3.0)
                    .h(11.0)
                    .radius(3.0)
                    .center()
                    .bg(accent)
                    .child(text(b, bold(7.5, Color::WHITE)))
            }));

        let right = row()
            .gap(8.0)
            .align_center()
            .child_if(shell.yt_video_offline && shell.yt_video_image.is_some(), || {
                row()
                    .h(20.0)
                    .px(7.0)
                    .radius(10.0)
                    .center()
                    .bg(Color::hex(0x1DB954).with_alpha(0.20))
                    .stroke(1.0, Color::hex(0x1DB954).with_alpha(0.45))
                    .child(text("OFFLINE", bold(9.0, Color::hex(0x7CFFB2)).tracking(0.06)))
            })
            .child(yt_pill(ui, id("yt-find"), if has_video { "Wrong?" } else { "Find" }, shell.yt_picker_open))
            .child(yt_pill(ui, id("yt-fit"), if whole_fit { "Fit" } else { "Fill" }, whole_fit))
            .child(cc_btn)
            .child(settings_hd)
            .child(yt_icon_btn(ui, id("yt-queue"), "queue", queue_open))
            .child(yt_icon_btn(ui, id("yt-mini"), "pip", false))
            .child(yt_icon_btn(ui, id("yt-fs"), "expand", shell.fullscreen))
            .child(yt_icon_btn(ui, id("yt-close-bottom"), "close", false));

        let bottom_row = row()
            .w_full()
            .h(BAR_H)
            .justify_between()
            .align_center()
            .opacity(controls_t)
            .child(left)
            .child(right);
        ui.render(scene, text_system, bottom_row, Rect::new(EDGE_PAD, vy + h - BAR_H - 2.0, (w - EDGE_PAD * 2.0).max(1.0), BAR_H));
    }

    if watch_top > 1.0 {
        scene.pop_clip();
    }

    // 7. Website-style Watch Page directly underneath the scrolled video (strictly clipped, zero overlap)
    if scrolled_down {
        let base_max_s = (h * 0.92).max(460.0);
        let col_h_est = 472.0_f32;
        let content_bottom_at_base = (h - base_max_s).max(0.0) + 50.0 + col_h_est + 12.0 + 200.0 + 16.0;
        let max_extra = (content_bottom_at_base - h).max(0.0);
        let extra_scroll = (page_scroll - base_max_s).clamp(0.0, max_extra);
        draw_watch_section(shell, ui, scene, text_system, w, h, watch_top, extra_scroll, s, right_tab, accent);
    }

    // 8. CC & Subtitles popup (50%-500% size + Lyrics sources & timing menu)
    if cc_menu_open {
        draw_cc_popup(shell, ui, scene, text_system, w, h, cc_on, accent);
    }

    // 9. Quality popup anchored above the Settings/HD gear
    if shell.yt_quality_open {
        draw_quality_popup(shell, ui, scene, text_system, w, h, accent);
    }

    // 10. Select video search picker modal
    if shell.yt_picker_open {
        draw_video_picker(shell, ui, scene, text_system, w, h, s, time);
    }
}

fn draw_cc_popup(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    w: f32,
    h: f32,
    cc_on: bool,
    accent: Color,
) {
    let full = Rect::new(0.0, 0.0, w, h);
    ui.render(scene, text_system, div().id(id("yt-scrim")).w_full().h_full(), full);

    let (cur_pct, cur_style, cur_font_name, cur_outline) = {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        (
            st.sub_size_pct.round().clamp(50.0, 500.0) as u32,
            st.cc_style,
            st.custom_font_name.clone(),
            st.text_outline,
        )
    };
    let pw = 296.0;
    let ph = 418.0;
    let px = (w - EDGE_PAD - pw - 118.0).clamp(16.0, (w - pw - 16.0).max(16.0));
    let py = (h - BAR_H - 24.0 - ph).max(16.0);
    let rect = Rect::new(px, py, pw, ph);

    let style_row = row()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .id(id("yt-cc-style-0"))
                .grow(1.0)
                .h(30.0)
                .radius(9.0)
                .center()
                .bg(if cur_style == 0 { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.08 * hover(ui, id("yt-cc-style-0"))) })
                .scale(bounce(ui, id("yt-cc-style-0"), 1.02, 0.96))
                .child(text("Traditional", bold(11.5, if cur_style == 0 { Color::BLACK } else { Color::WHITE }))),
        )
        .child(
            row()
                .id(id("yt-cc-style-1"))
                .grow(1.0)
                .h(30.0)
                .radius(9.0)
                .center()
                .bg(if cur_style == 1 { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.08 * hover(ui, id("yt-cc-style-1"))) })
                .scale(bounce(ui, id("yt-cc-style-1"), 1.02, 0.96))
                .child(text("Kinetic", bold(11.5, if cur_style == 1 { Color::BLACK } else { Color::WHITE }))),
        );

    let presets: [(&str, f32); 6] = [
        ("50%", 50.0),
        ("100%", 100.0),
        ("150%", 150.0),
        ("200%", 200.0),
        ("300%", 300.0),
        ("500%", 500.0),
    ];
    let mut preset_row = row().w_full().gap(5.0);
    for (pi, (lbl, val)) in presets.into_iter().enumerate() {
        let pid = id_at("yt-cc-preset", pi);
        let active = cur_pct == val as u32;
        let lit = hover(ui, pid);
        preset_row = preset_row.child(
            row()
                .id(pid)
                .grow(1.0)
                .h(26.0)
                .radius(8.0)
                .center()
                .bg(if active { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.08 * lit) })
                .scale(bounce(ui, pid, 1.03, 0.95))
                .child(text(lbl, bold(10.0, if active { Color::BLACK } else { Color::WHITE }))),
        );
    }

    let toggle_h = hover(ui, id("yt-cc-toggle"));
    let lyr_h = hover(ui, id("yt-cc-lyrics-menu"));

    let card = col()
        .id(id("yt-cc-card"))
        .w_full()
        .h_full()
        .p(14.0)
        .gap(12.0)
        .radius(16.0)
        .clip()
        .bg(Color::rgba(0.08, 0.08, 0.10, 0.97))
        .stroke(1.0, *BORDER_GLASS)
        .shadow(18.0, 48.0, Color::BLACK.with_alpha(0.62))
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(
                    col()
                        .gap(1.0)
                        .child(text("Subtitles & CC", bold(15.0, *TEXT)))
                        .child(text(if cc_on { "Showing above seek bar" } else { "Hidden" }, font(11.0, *TEXT_SECONDARY))),
                )
                .child(
                    row()
                        .id(id("yt-cc-toggle"))
                        .h(28.0)
                        .px(12.0)
                        .radius(14.0)
                        .center()
                        .bg(if cc_on { accent } else { Color::WHITE.with_alpha(0.12 + 0.08 * toggle_h) })
                        .scale(bounce(ui, id("yt-cc-toggle"), 1.04, 0.95))
                        .child(text(if cc_on { "On" } else { "Off" }, bold(11.5, Color::WHITE))),
                ),
        )
        .child(div().w_full().h(1.0).bg(Color::WHITE.with_alpha(0.08)).no_shrink())
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(text("Style", bold(13.0, *TEXT)))
                .child(style_row),
        )
        .child(div().w_full().h(1.0).bg(Color::WHITE.with_alpha(0.08)).no_shrink())
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .align_center()
                        .child(text("Size", bold(13.0, *TEXT)))
                        .child(
                            row()
                                .gap(6.0)
                                .align_center()
                                .child(
                                    row()
                                        .id(id("yt-cc-minus"))
                                        .size(26.0, 26.0)
                                        .radius(13.0)
                                        .center()
                                        .bg(Color::WHITE.with_alpha(0.10 + 0.08 * hover(ui, id("yt-cc-minus"))))
                                        .child(text("−", bold(14.0, Color::WHITE))),
                                )
                                .child(text(format!("{cur_pct}%"), bold(12.5, Color::WHITE)))
                                .child(
                                    row()
                                        .id(id("yt-cc-plus"))
                                        .size(26.0, 26.0)
                                        .radius(13.0)
                                        .center()
                                        .bg(Color::WHITE.with_alpha(0.10 + 0.08 * hover(ui, id("yt-cc-plus"))))
                                        .child(text("+", bold(14.0, Color::WHITE))),
                                ),
                        ),
                )
                .child(preset_row),
        )
        .child(div().w_full().h(1.0).bg(Color::WHITE.with_alpha(0.08)).no_shrink())
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .align_center()
                        .child(text("Font", bold(13.0, *TEXT)))
                        .child(
                            text_raw(
                                cur_font_name.clone().unwrap_or_else(|| "Inter (Default)".to_string()),
                                font(11.0, *TEXT_SECONDARY).lines(1),
                            ),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .child(
                            row()
                                .id(id("yt-cc-add-font"))
                                .grow(1.0)
                                .h(30.0)
                                .radius(9.0)
                                .center()
                                .bg(Color::WHITE.with_alpha(0.10 + 0.08 * hover(ui, id("yt-cc-add-font"))))
                                .stroke(1.0, Color::WHITE.with_alpha(0.10))
                                .scale(bounce(ui, id("yt-cc-add-font"), 1.02, 0.96))
                                .child(text("Add font (.ttf/.otf)…", bold(11.5, Color::WHITE))),
                        )
                        .child_if(cur_font_name.is_some(), || {
                            row()
                                .id(id("yt-cc-reset-font"))
                                .h(30.0)
                                .px(12.0)
                                .radius(9.0)
                                .center()
                                .bg(Color::WHITE.with_alpha(0.08 + 0.08 * hover(ui, id("yt-cc-reset-font"))))
                                .scale(bounce(ui, id("yt-cc-reset-font"), 1.02, 0.96))
                                .child(text("Reset", bold(11.5, Color::WHITE.with_alpha(0.85))))
                        }),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .align_center()
                        .child(text("Black border", bold(12.0, *TEXT)))
                        .child(
                            row()
                                .id(id("yt-cc-outline"))
                                .h(24.0)
                                .px(12.0)
                                .radius(12.0)
                                .center()
                                .bg(if cur_outline { accent } else { Color::WHITE.with_alpha(0.10 + 0.08 * hover(ui, id("yt-cc-outline"))) })
                                .scale(bounce(ui, id("yt-cc-outline"), 1.04, 0.95))
                                .child(text(if cur_outline { "On" } else { "Off" }, bold(11.0, Color::WHITE))),
                        ),
                ),
        )
        .child(div().w_full().h(1.0).bg(Color::WHITE.with_alpha(0.08)).no_shrink())
        .child(
            row()
                .id(id("yt-cc-lyrics-menu"))
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .justify_between()
                .align_center()
                .bg(Color::WHITE.with_alpha(0.08 + 0.08 * lyr_h))
                .stroke(1.0, Color::WHITE.with_alpha(0.10))
                .scale(bounce(ui, id("yt-cc-lyrics-menu"), 1.01, 0.98))
                .child(
                    row()
                        .gap(8.0)
                        .align_center()
                        .child(icon("lyrics", 14.0, Color::WHITE))
                        .child(text("Lyrics sources & timing", bold(12.5, Color::WHITE))),
                )
                .child(icon("chevron", 13.0, Color::WHITE.with_alpha(0.7))),
        );

    let _ = shell;
    ui.render(scene, text_system, card, rect);
}

fn draw_right_panel_card(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    rect: Rect,
    s: f32,
    right_tab: u8,
    alpha: f32,
) {
    scene.fill(rect, 16.0, Color::hex(0x111113).with_alpha(0.96 * alpha));
    scene.stroke(rect, 16.0, 1.0, Color::WHITE.with_alpha(0.12 * alpha));

    let header_h = 52.0;
    let header_rect = Rect::new(rect.x, rect.y, rect.w, header_h);
    let seg_switcher = row()
        .p(3.0)
        .gap(2.0)
        .radius(18.0)
        .bg(Color::WHITE.with_alpha(0.08))
        .child(yt_seg_tab(ui, id("yt-rtab-lyrics"), "lyrics", "Lyrics", right_tab == 1))
        .child(yt_seg_tab(ui, id("yt-rtab-queue"), "queue", "Queue", right_tab == 0));
    let q_count = format!("{} songs", shell.queue.len());
    let right_header = row()
        .w_full()
        .h(header_h)
        .pad(0.0, 14.0, 0.0, 12.0)
        .justify_between()
        .align_center()
        .opacity(alpha)
        .child(seg_switcher)
        .child(text(q_count, font(12.5, Color::WHITE.with_alpha(0.62))));
    ui.render(scene, text_system, right_header, header_rect);
    scene.fill(Rect::new(rect.x + 12.0, rect.y + header_h - 1.0, rect.w - 24.0, 1.0), 0.0, Color::WHITE.with_alpha(0.08 * alpha));

    let rbody_rect = Rect::new(rect.x, rect.y + header_h, rect.w, (rect.h - header_h).max(1.0));
    scene.push_clip(rbody_rect, 0.0);
    if right_tab == 0 {
        let q_view = queue::view(shell, ui, s, 0.0, 24.0);
        ui.render(scene, text_system, col().w_full().h_full().opacity(alpha).pad(0.0, 4.0, 0.0, 14.0).child(q_view), rbody_rect);
    } else {
        let mut lyr_col = col().w_full().gap(6.0).pad(20.0, 16.0, 140.0, 16.0);
        let mut active_lyric_idx: Option<usize> = None;
        match shell.shown_lyrics() {
            LyricsState::Found(l) if !l.lines.is_empty() => {
                let now = shell.lyrics_clock();
                active_lyric_idx = lyrics::sung_line(shell.shown_lyrics(), now);
                for (li, line) in l.lines.iter().take(120).enumerate() {
                    if line.text.trim().is_empty() {
                        continue;
                    }
                    let is_active = active_lyric_idx == Some(li);
                    let dist = active_lyric_idx.map(|a| li as i32 - a as i32).unwrap_or(1);
                    let base_alpha = if is_active { 1.0 } else if dist < 0 { 0.24 } else if dist == 1 { 0.44 } else if dist == 2 { 0.34 } else { 0.22 };
                    let me = id_at("yt-wlyr-line", li);
                    let h_lit = hover(ui, me);
                    lyr_col = lyr_col.child(
                        div()
                            .id(me)
                            .w_full()
                            .pad(6.0, 8.0, 6.0, 8.0)
                            .radius(10.0)
                            .bg(Color::WHITE.with_alpha(0.06 * h_lit))
                            .child(text_raw(
                                line.text.clone(),
                                bold(if is_active { 22.0 } else { 19.0 }, Color::WHITE.with_alpha((base_alpha + 0.35 * h_lit).min(1.0))).tracking(-0.02),
                            )),
                    );
                }
            }
            LyricsState::Finding => lyr_col = lyr_col.child(text("Finding lyrics...", font(14.5, *TEXT_SECONDARY))),
            _ => lyr_col = lyr_col.child(text("No lyrics available for this song.", font(14.5, *TEXT_SECONDARY))),
        }
        ui.render(scene, text_system, col().w_full().h_full().opacity(alpha).scroll_y(id("yt-watch-right-scroll")).clip().child(lyr_col), rbody_rect);
    }
    scene.pop_clip();
}

fn draw_watch_section(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    w: f32,
    h: f32,
    watch_top: f32,
    extra_scroll: f32,
    s: f32,
    right_tab: u8,
    accent: Color,
) {
    let sec_h = (h - watch_top).max(0.0);
    if sec_h <= 1.0 {
        return;
    }
    let section_rect = Rect::new(0.0, watch_top, w, sec_h);
    // Solid pitch-black YouTube website watch page directly underneath the scrolling video
    scene.fill(section_rect, 0.0, Color::BLACK);
    scene.fill(Rect::new(0.0, watch_top, w, 1.0), 0.0, Color::WHITE.with_alpha(0.12));

    let cur_song = shell.current.clone();
    let (title_str, artist_str, album_str, cover_url, dur_secs) = match &cur_song {
        Some(song) => (
            song.title.clone(),
            song.artist_names(),
            song.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            shell.backend.downloads.song_cover(song),
            song.duration.unwrap_or(0),
        ),
        None => ("Nothing playing".to_string(), "Mochy Music".to_string(), String::new(), String::new(), 0),
    };
    let about = cur_song.as_ref().map(|song| shell.song_about.get(song)).unwrap_or_default();
    let about_src_idx = ui.memory::<YtUiState>(id("yt-state")).about_source_idx;

    // Interactive click handlers: Album card, Album bullet, Artist cards, Lyrics lines
    if let Some(song) = cur_song.clone() {
        if ui.clicked(id("yt-album-hero")) || ui.clicked(id("yt-album-link")) {
            if let Some(album) = song.album.clone() {
                shell.full_open = false;
                let aid = if album.id.trim().is_empty() {
                    let lead = song.artists.first().map(|a| a.name.clone()).unwrap_or_default();
                    format!("lookup:{}|{lead}|{}", album.name.trim(), song.title.trim())
                } else {
                    album.id
                };
                shell.open(
                    crate::pages::Opened {
                        id: crate::backend::CollectionId::Album(aid),
                        title: album.name,
                        cover: Some(song.thumbnail.clone()),
                    },
                    ui.clicked_rect(),
                );
                return;
            }
        }
        let artist_count = about.artists.len().max(song.artists.len()).min(8);
        for ai in 0..artist_count {
            if ui.clicked(id_at("yt-artist-card", ai)) {
                let (name, maybe_id) = if let Some(a) = about.artists.get(ai) {
                    (a.name.clone(), a.id.clone().unwrap_or_default())
                } else if let Some(a) = song.artists.get(ai) {
                    (a.name.clone(), a.id.clone().unwrap_or_default())
                } else {
                    continue;
                };
                shell.full_open = false;
                shell.open_artist(maybe_id, name, ui.clicked_rect());
                return;
            }
        }
    }

    // Handle lyric line click-to-seek when Lyrics tab is active
    if right_tab == 1 {
        if let LyricsState::Found(l) = shell.shown_lyrics() {
            let line_count = l.lines.len().min(120);
            for li in 0..line_count {
                if ui.clicked(id_at("yt-wlyr-line", li)) {
                    if let Some(line) = l.lines.get(li) {
                        shell.seek(line.time.max(0.0));
                    }
                    break;
                }
            }
        }
    }

    // Strictly clip all watch-page drawing to [watch_top, h]
    scene.push_clip(section_rect, 0.0);

    // ─── Dedicated Top Bar (36px) with centered Back to video pill — NEVER overlaps content ───
    let top_bar_h = 36.0;
    let up_id = id("yt-more-close");
    let up_h = hover(ui, up_id);
    let top_bar = row()
        .w_full()
        .h(top_bar_h)
        .align_center()
        .justify_center()
        .child(
            row()
                .id(up_id)
                .h(24.0)
                .px(12.0)
                .gap(6.0)
                .radius(12.0)
                .center()
                .bg(Color::WHITE.with_alpha(0.08 + 0.12 * up_h))
                .stroke(1.0, Color::WHITE.with_alpha(0.14))
                .scale(bounce(ui, up_id, 1.04, 0.95))
                .child(icon("chevronUp", 12.0, Color::WHITE))
                .child(text("Back to video", font(11.0, Color::WHITE.with_alpha(0.86)))),
        );
    ui.render(scene, text_system, top_bar, Rect::new(0.0, watch_top + 4.0, w, top_bar_h));

    // Explicit non-overlapping column geometry: left column decides the height for BOTH columns
    let pad_x = 24.0;
    let col_gap = 24.0;
    let body_y = watch_top + top_bar_h + 10.0 - extra_scroll;
    let _body_h = (h - (watch_top + top_bar_h + 10.0) - 16.0).max(1.0);
    let measured_left_h = ui.rect(id("yt-left-natural")).map(|r| r.h).filter(|&lh| lh > 120.0);
    let col_h = measured_left_h.unwrap_or(472.0).clamp(400.0, 560.0);
    let mlt_gap = 12.0;
    let mlt_h = 200.0;
    let mlt_y = body_y + col_h + mlt_gap;
    let right_w = if w >= 860.0 { (w * 0.39).clamp(340.0, 440.0) } else { 0.0 };
    let two_col = right_w > 0.0;

    let left_w = if two_col { (w - pad_x * 2.0 - col_gap - right_w).max(260.0) } else { (w - pad_x * 2.0).max(200.0) };
    let left_rect = Rect::new(pad_x, body_y, left_w, col_h);

    // ─── LEFT COLUMN: Vinyl Hero + Song Pulse + Details/About/Services (zero outer scroll) ───
    let liked = shell.current_liked();
    let album_label = about.album.as_deref().filter(|v| !v.trim().is_empty()).unwrap_or(&album_str);
    let album_display = if !album_label.trim().is_empty() { album_label.to_string() } else { title_str.clone() };

    let song_stat = cur_song
        .as_ref()
        .and_then(|song| shell.library.snapshot().and_then(|sn| sn.song_stats.get(&song.id)))
        .cloned();
    let album_stat = cur_song.as_ref().and_then(|song| {
        let alb = song.album.as_ref()?;
        let sn = shell.library.snapshot()?;
        sn.album_stats
            .get(alb.id.trim())
            .or_else(|| sn.album_stats.get(&alb.name.trim().to_lowercase()))
            .cloned()
    });

    let mut seen_artists = std::collections::HashSet::new();
    let mut artist_entries: Vec<(String, String)> = Vec::new();
    for a in &about.artists {
        let key = a.name.trim().to_lowercase();
        if !key.is_empty() && seen_artists.insert(key) {
            artist_entries.push((a.name.clone(), a.image_url.clone().unwrap_or_default()));
        }
    }
    if artist_entries.is_empty() {
        if let Some(song) = &cur_song {
            for a in &song.artists {
                let key = a.name.trim().to_lowercase();
                if !key.is_empty() && seen_artists.insert(key) {
                    artist_entries.push((a.name.clone(), cover_url.clone()));
                }
            }
        }
    }
    let mut artist_chips = row().gap(6.0).align_center();
    for (ai, (name, _)) in artist_entries.iter().take(3).enumerate() {
        let me = id_at("yt-artist-card", ai);
        let h_lit = hover(ui, me);
        let chip = row()
            .id(me)
            .h(26.0)
            .px(11.0)
            .gap(5.0)
            .radius(13.0)
            .center()
            .no_shrink()
            .bg(Color::WHITE.with_alpha(0.08 + 0.10 * h_lit))
            .stroke(1.0, Color::WHITE.with_alpha(0.14 + 0.14 * h_lit))
            .scale(bounce(ui, me, 1.03, 0.96))
            .child_if(ai == 0, || div().size(4.5, 4.5).radius(2.25).bg(Color::WHITE.with_alpha(0.85)))
            .child(text_raw(name.clone(), bold(11.5, Color::WHITE).lines(1)));
        artist_chips = artist_chips.child(chip);
    }
    if artist_entries.len() > 3 {
        artist_chips = artist_chips.child(
            row()
                .h(26.0)
                .px(10.0)
                .radius(13.0)
                .center()
                .no_shrink()
                .bg(Color::WHITE.with_alpha(0.06))
                .stroke(1.0, Color::WHITE.with_alpha(0.10))
                .child(text(format!("+{} more", artist_entries.len() - 3), font(11.0, Color::WHITE.with_alpha(0.70)))),
        );
    }

    let hero_meta_parts: Vec<String> = [
        about.released.clone().filter(|v| !v.trim().is_empty()),
        about.genre.clone().filter(|v| !v.trim().is_empty()),
        if dur_secs > 0 { Some(clock(dur_secs as f64)) } else { None },
    ]
    .into_iter()
    .flatten()
    .collect();
    let hero_meta = if hero_meta_parts.is_empty() {
        album_display.clone()
    } else {
        hero_meta_parts.join("  •  ")
    };

    let play_btn_h = hover(ui, id("yt-watch-play"));
    let play_pill = row()
        .id(id("yt-watch-play"))
        .h(38.0)
        .px(20.0)
        .gap(8.0)
        .radius(19.0)
        .center()
        .no_shrink()
        .bg(Color::WHITE.with_alpha(0.94 + 0.06 * play_btn_h))
        .scale(bounce(ui, id("yt-watch-play"), 1.03, 0.95))
        .child(icon(if shell.playing() { "pause" } else { "play" }, 14.0, Color::BLACK))
        .child(text(if shell.playing() { "Pause" } else { "Play" }, bold(13.5, Color::BLACK)));

    let dl_row = cur_song.as_ref().and_then(|song| {
        shell.backend.downloads.rows().into_iter().find(|d| d.song.id == song.id)
    });
    let dl_id = id("yt-watch-dl");
    let dl_lit = hover(ui, dl_id);
    let (dl_active, dl_done, dl_needs_video, dl_label) = match dl_row.as_ref().map(|d| (&d.status, &d.video_status)) {
        Some((crate::downloads::Status::Ready { .. }, crate::downloads::VideoStatus::Ready { .. })) => (false, true, false, String::new()),
        Some((crate::downloads::Status::Ready { .. }, crate::downloads::VideoStatus::Downloading { bytes, total, .. })) => {
            let lbl = match total {
                Some(t) if *t > 0 => format!("{}%", ((*bytes as f64 / *t as f64) * 100.0).round().clamp(0.0, 99.0) as u32),
                _ => "…".to_string(),
            };
            (true, false, false, lbl)
        }
        Some((crate::downloads::Status::Ready { .. }, _)) => (false, false, true, String::new()),
        Some((crate::downloads::Status::Downloading { bytes, total, .. }, _)) => {
            let lbl = match total {
                Some(t) if *t > 0 => format!("{}%", ((*bytes as f64 / *t as f64) * 100.0).round().clamp(0.0, 99.0) as u32),
                _ => "…".to_string(),
            };
            (true, false, false, lbl)
        }
        _ => (false, false, false, String::new()),
    };
    let dl_circle_btn = row()
        .id(dl_id)
        .size(38.0, 38.0)
        .no_shrink()
        .radius(19.0)
        .center()
        .bg(if dl_active || dl_done || dl_needs_video {
            accent.with_alpha(0.14 + 0.08 * dl_lit)
        } else {
            Color::WHITE.with_alpha(0.08 + 0.08 * dl_lit)
        })
        .stroke(
            1.0,
            if dl_active || dl_done || dl_needs_video {
                accent.with_alpha(0.38)
            } else {
                Color::WHITE.with_alpha(0.10)
            },
        )
        .scale(bounce(ui, dl_id, 1.05, 0.93))
        .child(if dl_active {
            text(dl_label, bold(9.5, accent))
        } else if dl_done {
            icon("check", 15.0, accent)
        } else if dl_needs_video {
            text("+VID", bold(8.5, accent))
        } else {
            icon("download", 15.0, Color::WHITE)
        });

    let hero_actions = row()
        .gap(8.0)
        .align_center()
        .child(play_pill)
        .child(yt_watch_circle_btn(ui, id("yt-watch-like"), if liked { "heartFilled" } else { "heart" }, liked, accent))
        .child(yt_watch_circle_btn(ui, id("yt-watch-find"), "search", false, Color::WHITE))
        .child(yt_watch_circle_btn(ui, id("yt-watch-quality"), "settings", false, Color::WHITE))
        .child(dl_circle_btn);

    let cover_sz = 112.0;
    let album_art = shell.images.get(&shell.backend, &cover_url, cover_sz, cover_sz, s);
    let album_h = hover(ui, id("yt-album-hero"));
    let vinyl_art = div()
        .id(id("yt-album-hero"))
        .w(cover_sz + 44.0)
        .h(cover_sz)
        .no_shrink()
        .scale(bounce(ui, id("yt-album-hero"), 1.015, 0.985))
        .child(
            div()
                .absolute(Some(4.0), Some(0.0), None, None)
                .size(cover_sz - 8.0, cover_sz - 8.0)
                .radius((cover_sz - 8.0) * 0.5)
                .bg(Color::hex(0x0E0E10))
                .stroke(1.5, Color::WHITE.with_alpha(0.14))
                .center()
                .child(
                    div()
                        .size(cover_sz - 28.0, cover_sz - 28.0)
                        .radius((cover_sz - 28.0) * 0.5)
                        .stroke(1.0, Color::WHITE.with_alpha(0.08))
                        .center()
                        .child(
                            div()
                                .size(34.0, 34.0)
                                .radius(17.0)
                                .bg(Color::hex(0x232327))
                                .stroke(1.0, Color::WHITE.with_alpha(0.18))
                                .center()
                                .child(div().size(7.0, 7.0).radius(3.5).bg(Color::BLACK)),
                        ),
                ),
        )
        .child(match album_art {
            Some(img) => crate::ui::image(img)
                .size(cover_sz, cover_sz)
                .radius(14.0)
                .no_shrink(),
            None => div()
                .size(cover_sz, cover_sz)
                .radius(14.0)
                .bg(Color::hex(0x26262A))
                .center()
                .no_shrink()
                .child(icon("album", 32.0, Color::WHITE.with_alpha(0.45))),
        });

    let hero_card = row()
        .w_full()
        .no_shrink()
        .p(16.0)
        .gap(20.0)
        .radius(18.0)
        .align_center()
        .bg(Color::hex(0x131316))
        .stroke(1.0, Color::WHITE.with_alpha(0.08 + 0.12 * album_h))
        .child(vinyl_art)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .child(
                    col()
                        .gap(2.0)
                        .child(text_raw(title_str.clone(), bold(20.0, Color::WHITE).lines(1)))
                        .child(text_raw(album_display.clone(), font(12.5, Color::WHITE.with_alpha(0.60)).lines(1))),
                )
                .child(artist_chips)
                .child(text_raw(hero_meta, font(11.5, Color::WHITE.with_alpha(0.55)).lines(1)))
                .child(hero_actions),
        );

    let (plays_val, time_val, rank_tier_val) = match &song_stat {
        Some(st) => {
            let mins = st.play_time_ms / 60_000;
            let time_str = if mins >= 60 {
                format!("{}h {}m", mins / 60, mins % 60)
            } else if mins > 0 {
                format!("{mins}m")
            } else if st.play_time_ms > 0 {
                format!("{}s", st.play_time_ms / 1000)
            } else {
                "—".to_string()
            };
            let rt = match (st.rank > 0, !st.tier.trim().is_empty()) {
                (true, true) => format!("#{} · {}", st.rank, st.tier),
                (true, false) => format!("#{}", st.rank),
                (false, true) => st.tier.clone(),
                _ => "—".to_string(),
            };
            (st.plays.to_string(), time_str, rt)
        }
        None => ("0".to_string(), "—".to_string(), "—".to_string()),
    };
    let quality_base = match shell.yt_res_label {
        Some((_, rh)) if shell.stream_meta.as_ref().is_some_and(|m| !m.codec.trim().is_empty()) => {
            let codec = shell.stream_meta.as_ref().map(|m| m.codec.as_str()).unwrap_or("");
            format!("{rh}p · {codec}")
        }
        Some((rw, rh)) => format!("{rw}×{rh}"),
        None => shell
            .stream_meta
            .as_ref()
            .map(|m| m.codec.clone())
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "Audio".to_string()),
    };
    let quality_val = if shell.yt_video_offline && shell.yt_video_image.is_some() {
        format!("{quality_base} · LOCAL")
    } else {
        quality_base
    };
    let album_plays_line = album_stat
        .as_ref()
        .filter(|st| st.plays > 0)
        .map(|st| format!("{} album plays", st.plays))
        .unwrap_or_else(|| "Library track".to_string());
    let stream_sub = shell
        .stream_meta
        .as_ref()
        .map(|m| {
            let sr = m.sample_rate.filter(|&r| r > 0).map(|r| format!("{:.1} kHz", r as f64 / 1000.0)).unwrap_or_default();
            if sr.is_empty() { m.provider.clone() } else { format!("{} · {sr}", m.provider) }
        })
        .unwrap_or_else(|| "Playing on Mochy".to_string());

    // Explicit balanced widths inside bottom_bento so long About text NEVER crushes Song pulse
    let bento_gap = 12.0;
    let pulse_w = ((left_w - bento_gap) * 0.46).clamp(240.0, 380.0);
    let details_w = (left_w - bento_gap - pulse_w).max(220.0);

    let pulse_card = col()
        .w(pulse_w)
        .no_shrink()
        .h_full()
        .p(14.0)
        .radius(18.0)
        .bg(Color::hex(0x131316))
        .stroke(1.0, Color::WHITE.with_alpha(0.08))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(10.0)
                .pad(0.0, 0.0, 4.0, 0.0)
                .scroll_y(id("yt-pulse-scroll"))
                .clip()
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .align_center()
                        .no_shrink()
                        .child(text("Song pulse", bold(15.0, Color::WHITE)))
                        .child(text(album_plays_line, font(11.0, Color::WHITE.with_alpha(0.48)))),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .no_shrink()
                        .child(pulse_tile("chart", "RANK", rank_tier_val))
                        .child(pulse_tile("play", "PLAYS", plays_val)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .no_shrink()
                        .child(pulse_tile("clock", "TIME", time_val))
                        .child(pulse_tile("graphicEq", "QUALITY", quality_val)),
                )
                .child(
                    row()
                        .w_full()
                        .no_shrink()
                        .p(10.0)
                        .gap(10.0)
                        .radius(12.0)
                        .align_center()
                        .bg(Color::WHITE.with_alpha(0.04))
                        .stroke(1.0, Color::WHITE.with_alpha(0.06))
                        .child(match shell.images.get(&shell.backend, &cover_url, 38.0, 38.0, s) {
                            Some(img) => crate::ui::image(img).size(38.0, 38.0).radius(8.0).no_shrink(),
                            None => div().size(38.0, 38.0).radius(8.0).bg(Color::hex(0x26262A)).no_shrink(),
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(text("NOW STREAMING", bold(9.0, Color::WHITE.with_alpha(0.46)).tracking(0.10)))
                                .child(text_raw(title_str.clone(), bold(12.5, Color::WHITE).lines(1)))
                                .child(text_raw(stream_sub, font(10.5, Color::WHITE.with_alpha(0.55)).lines(1))),
                        ),
                ),
        );

    let mut info_rows = col().w_full().gap(6.0);
    if let Some(g) = about.genre.as_deref().filter(|v| !v.trim().is_empty()) {
        info_rows = info_rows.child(detail_bullet("Genre", g.to_string()));
    }
    if let Some(r) = about.released.as_deref().filter(|v| !v.trim().is_empty()) {
        info_rows = info_rows.child(detail_bullet("Released", r.to_string()));
    }
    if !album_label.trim().is_empty() {
        let al_h = hover(ui, id("yt-album-link"));
        info_rows = info_rows.child(
            row()
                .id(id("yt-album-link"))
                .w_full()
                .gap(8.0)
                .align_center()
                .child(div().size(4.5, 4.5).radius(2.25).bg(Color::WHITE.with_alpha(0.42)).no_shrink())
                .child(text("Album", font(12.0, Color::WHITE.with_alpha(0.56))).no_shrink())
                .child(text_raw(album_label.to_string(), bold(12.0, Color::WHITE.with_alpha(0.88 + 0.12 * al_h)).lines(1)).grow(1.0).min_w(0.0))
                .child(icon("chevron", 11.0, Color::WHITE.with_alpha(0.30 + 0.50 * al_h))),
        );
    }
    let artist_val = about.artist.as_deref().filter(|v| !v.trim().is_empty()).unwrap_or(&artist_str);
    if !artist_val.trim().is_empty() {
        info_rows = info_rows.child(detail_bullet("Artist", artist_val.to_string()));
    }
    let len_secs = about.length_secs.unwrap_or(dur_secs);
    if len_secs > 0 {
        info_rows = info_rows.child(detail_bullet("Length", clock(len_secs as f64)));
    }
    if let Some(wb) = about.written_by.as_deref().filter(|v| !v.trim().is_empty()) {
        info_rows = info_rows.child(detail_bullet("Written", wb.to_string()));
    }
    if let Some(pb) = about.produced_by.as_deref().filter(|v| !v.trim().is_empty()) {
        info_rows = info_rows.child(detail_bullet("Produced", pb.to_string()));
    }

    let sources = [
        ("Genius", about.genius_about.as_deref()),
        ("Wikipedia", about.wiki_about.as_deref()),
        ("Musixmatch", about.musixmatch_about.as_deref()),
    ];
    let (about_source, about_body) = {
        let (name, text_opt) = sources[about_src_idx as usize % 3];
        if let Some(t) = text_opt.filter(|v| !v.trim().is_empty()) {
            (name, t.to_string())
        } else {
            (name, format!("{name} doesn't have anything about this song yet."))
        }
    };
    let src_h = hover(ui, id("yt-about-src"));

    // Wire clickable "Also available on" badges to real about.links URLs
    use mochy_core::song_about::StoreKind;
    let store_defs: [(StoreKind, &'static str, &'static str, Color, Color); 4] = [
        (StoreKind::Spotify, "S", "Spotify", Color::hex(0x1DB954), Color::BLACK),
        (StoreKind::YouTubeMusic, "YT", "YouTube", Color::hex(0xFF0033), Color::WHITE),
        (StoreKind::AppleMusic, "AM", "Apple", Color::hex(0xFA233B), Color::WHITE),
        (StoreKind::Tidal, "TD", "TIDAL", Color::hex(0x1E1E22), Color::WHITE),
    ];
    let q_enc = format!("{title_str} {artist_str}").replace(' ', "+");
    let mut services_row = row().w_full().gap(8.0);
    for (si, (kind, code, name, bg, fg)) in store_defs.into_iter().enumerate() {
        let sid = id_at("yt-store-link", si);
        let url = about
            .links
            .iter()
            .find(|l| l.kind == kind)
            .map(|l| l.url.clone())
            .unwrap_or_else(|| match kind {
                StoreKind::Spotify => format!("https://open.spotify.com/search/{q_enc}"),
                StoreKind::YouTubeMusic => format!("https://music.youtube.com/search?q={q_enc}"),
                StoreKind::AppleMusic => format!("https://music.apple.com/search?term={q_enc}"),
                StoreKind::Tidal => format!("https://listen.tidal.com/search?q={q_enc}"),
            });
        if ui.clicked(sid) {
            let _ = mochy_core::integrations::open_in_browser(&url);
        }
        services_row = services_row.child(service_badge(ui, sid, code, name, bg, fg));
    }

    let details_right = col()
        .id(id("yt-details-card"))
        .w(details_w)
        .no_shrink()
        .h_full()
        .p(14.0)
        .gap(12.0)
        .radius(18.0)
        .bg(Color::hex(0x131316))
        .stroke(1.0, Color::WHITE.with_alpha(0.08))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(12.0)
                .pad(2.0, 8.0, 12.0, 0.0)
                .scroll_y(id("yt-about-scroll"))
                .clip()
                .child(
                    col()
                        .w_full()
                        .no_shrink()
                        .gap(8.0)
                        .child(text("General Information", bold(14.0, Color::WHITE)))
                        .child(info_rows),
                )
                .child(div().w_full().h(1.0).bg(Color::WHITE.with_alpha(0.07)).no_shrink())
                .child(
                    col()
                        .w_full()
                        .no_shrink()
                        .gap(6.0)
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .align_center()
                                .child(text("About", bold(14.0, Color::WHITE)))
                                .child(
                                    row()
                                        .id(id("yt-about-src"))
                                        .h(22.0)
                                        .px(9.0)
                                        .gap(4.0)
                                        .radius(11.0)
                                        .center()
                                        .bg(Color::WHITE.with_alpha(0.10 + 0.08 * src_h))
                                        .scale(bounce(ui, id("yt-about-src"), 1.04, 0.94))
                                        .child(text(about_source, bold(10.5, Color::WHITE)))
                                        .child(icon("swap", 10.0, Color::WHITE.with_alpha(0.75))),
                                ),
                        )
                        .child(text_raw(about_body, font(12.0, Color::WHITE.with_alpha(0.72)))),
                )
                .child(div().w_full().h(1.0).bg(Color::WHITE.with_alpha(0.07)).no_shrink())
                .child(
                    col()
                        .w_full()
                        .no_shrink()
                        .gap(8.0)
                        .child(text("Also available on", bold(13.0, Color::WHITE)))
                        .child(services_row),
                ),
        );

    // General Information on LEFT, Song pulse on RIGHT
    let bottom_bento = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(details_right)
        .child(pulse_card);

    let left_col = col()
        .id(id("yt-left-natural"))
        .w_full()
        .h_full()
        .gap(12.0)
        .child(hero_card)
        .child(bottom_bento);

    if two_col {
        scene.push_clip(left_rect, 0.0);
        ui.render(scene, text_system, left_col, left_rect);
        scene.pop_clip();

        // Right column card matches the left column's exact height (`col_h`)
        let right_x = pad_x + left_w + col_gap;
        let right_card_rect = Rect::new(right_x, body_y, right_w, col_h);
        scene.fill(right_card_rect, 16.0, Color::hex(0x111113));

        let header_h = 52.0;
        let header_rect = Rect::new(right_x, body_y, right_w, header_h);
        let seg_switcher = row()
            .p(3.0)
            .gap(2.0)
            .radius(18.0)
            .bg(Color::WHITE.with_alpha(0.08))
            .child(yt_seg_tab(ui, id("yt-rtab-lyrics"), "lyrics", "Lyrics", right_tab == 1))
            .child(yt_seg_tab(ui, id("yt-rtab-queue"), "queue", "Queue", right_tab == 0));
        let q_count = format!("{} songs", shell.queue.len());
        let right_header = row()
            .w_full()
            .h(header_h)
            .pad(0.0, 14.0, 0.0, 12.0)
            .justify_between()
            .align_center()
            .child(seg_switcher)
            .child(text(q_count, font(12.5, Color::WHITE.with_alpha(0.62))));
        ui.render(scene, text_system, right_header, header_rect);
        scene.fill(Rect::new(right_x + 12.0, body_y + header_h - 1.0, right_w - 24.0, 1.0), 0.0, Color::WHITE.with_alpha(0.08));

        let rbody_rect = Rect::new(right_x + 1.0, body_y + header_h, (right_w - 2.0).max(1.0), (col_h - header_h - 2.0).max(1.0));
        scene.push_clip(rbody_rect, 14.0);
        if right_tab == 0 {
            // Drag-and-reorderable native queue view (auto-scrolls Now playing / Playing next to top!)
            let q_view = queue::view(shell, ui, s, 0.0, 24.0);
            ui.render(
                scene,
                text_system,
                col().w_full().h_full().pad(0.0, 4.0, 0.0, 14.0).child(q_view),
                rbody_rect,
            );
            let need_q_top = {
                let st = ui.memory::<YtUiState>(id("yt-state"));
                let tab_changed = st.last_right_tab != 0;
                st.last_right_tab = 0;
                let idx_changed = st.last_q_idx != Some(shell.index);
                tab_changed || idx_changed
            };
            if need_q_top {
                let list_id = id("fpq-list");
                let now_row_id = id_at("fpq-row", shell.index);
                if let (Some(view), Some(at)) = (ui.rect(list_id), ui.rect(now_row_id)) {
                    let offset = ui.scroll_offset(list_id);
                    // Put Now playing right at the top (with Playing next immediately visible below)
                    ui.scroll_to(list_id, (at.y - view.y + offset - 8.0).max(0.0));
                    ui.memory::<YtUiState>(id("yt-state")).last_q_idx = Some(shell.index);
                }
            }
        } else {
            // Apple Music-style expressive Lyrics UI (large bold type, soft depth fade, no heavy boxes)
            let mut lyr_col = col().w_full().gap(6.0).pad(22.0, 18.0, 160.0, 18.0);
            let mut active_lyric_idx: Option<usize> = None;
            match shell.shown_lyrics() {
                LyricsState::Found(l) if !l.lines.is_empty() => {
                    let now = shell.lyrics_clock();
                    active_lyric_idx = lyrics::sung_line(shell.shown_lyrics(), now);
                    for (li, line) in l.lines.iter().take(120).enumerate() {
                        if line.text.trim().is_empty() {
                            continue;
                        }
                        let is_active = active_lyric_idx == Some(li);
                        let dist = active_lyric_idx.map(|a| li as i32 - a as i32).unwrap_or(1);
                        let base_alpha = if is_active {
                            1.0
                        } else if dist < 0 {
                            0.24
                        } else if dist == 1 {
                            0.44
                        } else if dist == 2 {
                            0.34
                        } else {
                            0.22
                        };
                        let me = id_at("yt-wlyr-line", li);
                        let h_lit = hover(ui, me);
                        let line_el = div()
                            .id(me)
                            .w_full()
                            .pad(7.0, 8.0, 7.0, 8.0)
                            .radius(10.0)
                            .bg(Color::WHITE.with_alpha(0.06 * h_lit))
                            .scale(bounce(ui, me, 1.01, 0.99))
                            .child(text_raw(
                                line.text.clone(),
                                bold(
                                    if is_active { 23.0 } else { 20.0 },
                                    Color::WHITE.with_alpha((base_alpha + 0.35 * h_lit).min(1.0)),
                                )
                                .tracking(-0.02),
                            ));
                        lyr_col = lyr_col.child(line_el);
                    }
                }
                LyricsState::Finding => {
                    lyr_col = lyr_col.child(text("Finding lyrics...", font(15.0, *TEXT_SECONDARY)));
                }
                _ => {
                    lyr_col = lyr_col.child(text("No lyrics available for this song.", font(15.0, *TEXT_SECONDARY)));
                }
            }
            let rscroll_id = id("yt-watch-right-scroll");
            ui.render(
                scene,
                text_system,
                col()
                    .w_full()
                    .h_full()
                    .scroll_y(rscroll_id)
                    .clip()
                    .child(lyr_col),
                rbody_rect,
            );
            // Smoothly keep the active lyric near the upper third (Apple Music positioning)
            let need_l_top = {
                let st = ui.memory::<YtUiState>(id("yt-state"));
                let tab_changed = st.last_right_tab != 1;
                st.last_right_tab = 1;
                let line_changed = st.last_lyric_idx != active_lyric_idx;
                tab_changed || line_changed
            };
            if need_l_top {
                if let Some(ai) = active_lyric_idx {
                    if let (Some(view), Some(at)) = (ui.rect(rscroll_id), ui.rect(id_at("yt-wlyr-line", ai))) {
                        let offset = ui.scroll_offset(rscroll_id);
                        ui.scroll_to(rscroll_id, (at.y - view.y + offset - 46.0).max(0.0));
                        ui.memory::<YtUiState>(id("yt-state")).last_lyric_idx = Some(ai);
                    }
                }
            }
        }
        scene.pop_clip();
        scene.stroke(right_card_rect, 16.0, 1.0, Color::WHITE.with_alpha(0.10));
    } else {
        // Narrow single-column fallback
        scene.push_clip(left_rect, 0.0);
        ui.render(
            scene,
            text_system,
            col()
                .w_full()
                .h_full()
                .scroll_y(id("yt-watch-left-scroll"))
                .clip()
                .child(left_col),
            left_rect,
        );
        scene.pop_clip();
    }

    // Render "More like this" tracks shelf whenever it enters the visible viewport (zero blank black gap)
    if mlt_y < h {
        let mlt_rect = Rect::new(pad_x, mlt_y, (w - pad_x * 2.0).max(1.0), mlt_h);
        draw_yt_more_like_this(shell, ui, scene, text_system, mlt_rect, s, accent, &cur_song);
    }

    scene.pop_clip();
}

fn draw_yt_more_like_this(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    rect: Rect,
    s: f32,
    accent: Color,
    cur_song: &Option<mochy_core::youtube::models::SongItem>,
) {
    struct Rec {
        song: mochy_core::youtube::models::SongItem,
        title: String,
        meta: String,
        cover: Option<String>,
        score: i32,
        same_artist: bool,
        rank: Option<usize>,
    }

    let lead = cur_song
        .as_ref()
        .and_then(|song| song.artists.first().map(|a| a.name.clone()))
        .unwrap_or_default();
    let cur_id = cur_song.as_ref().map(|song| song.id.as_str()).unwrap_or("");
    let artist_set: std::collections::HashSet<String> = cur_song
        .as_ref()
        .map(|song| {
            song.artists
                .iter()
                .map(|a| a.name.trim().to_lowercase())
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut recs: Vec<Rec> = Vec::new();
    if let Some(sn) = shell.library.snapshot() {
        let mut seen_ids = std::collections::HashSet::new();
        for song in sn
            .liked_songs
            .iter()
            .chain(sn.recent_songs.iter())
            .chain(sn.forgotten_favorites.iter())
            .chain(sn.gacha_pool.iter())
        {
            if song.id.is_empty() || song.id == cur_id || !seen_ids.insert(song.id.clone()) {
                continue;
            }
            let same = song
                .artists
                .iter()
                .any(|a| artist_set.contains(&a.name.trim().to_lowercase()));
            let stat = sn.song_stats.get(&song.id);
            let plays = stat.map_or(0, |st| st.plays);
            let score = (if same { 220 } else { 0 }) + plays.min(40) as i32;
            let cov = shell.backend.downloads.song_cover(song);
            recs.push(Rec {
                song: song.clone(),
                title: song.title.clone(),
                meta: song.artist_names(),
                cover: (!cov.is_empty()).then_some(cov),
                score,
                same_artist: same,
                rank: stat.filter(|r| r.rank > 0).map(|r| r.rank),
            });
        }
    }
    recs.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    recs.truncate(16);

    // Handle click on any track disc card before borrowing images
    for i in 0..recs.len() {
        if ui.clicked(id_at("yt-mlt-card", i)) {
            let list: Vec<mochy_core::youtube::models::SongItem> = recs.iter().map(|r| r.song.clone()).collect();
            shell.play_list(list, i);
            ui.memory::<YtUiState>(id("yt-state")).page_scroll = 0.0;
            return;
        }
    }

    let same_count = recs.iter().filter(|r| r.same_artist).count();
    let tag_lbl = if same_count > 0 && !lead.is_empty() {
        format!("{same_count} by {lead}")
    } else {
        "From your library".to_string()
    };

    let body = if recs.is_empty() {
        row()
            .w_full()
            .h(124.0)
            .radius(12.0)
            .center()
            .bg(Color::WHITE.with_alpha(0.03))
            .stroke(1.0, Color::WHITE.with_alpha(0.06))
            .child(text("Listen to more tracks to populate recommendations.", font(12.5, *TEXT_SECONDARY)))
    } else {
        let mut shelf = row()
            .scroll_x(id("yt-mlt-scroll"))
            .w_full()
            .min_w(0.0)
            .gap(12.0)
            .pad(2.0, 4.0, 2.0, 4.0)
            .align_start();
        let disc_sz = 82.0;
        for (i, r) in recs.iter().enumerate() {
            let cid = id_at("yt-mlt-card", i);
            let lit = hover(ui, cid);
            let inner = match r.cover.as_deref().and_then(|u| shell.images.get(&shell.backend, u, disc_sz, disc_sz, s)) {
                Some(img) => crate::ui::image(img).size(disc_sz, disc_sz),
                None => row()
                    .size(disc_sz, disc_sz)
                    .center()
                    .bg(Color::WHITE.with_alpha(0.05))
                    .child(icon("music", 22.0, Color::WHITE.with_alpha(0.35))),
            };
            shelf = shelf.child(
                col()
                    .id(cid)
                    .w(134.0)
                    .no_shrink()
                    .pad(10.0, 10.0, 10.0, 10.0)
                    .gap(6.0)
                    .radius(14.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.035 + 0.055 * lit))
                    .stroke(
                        1.0,
                        if lit > 0.05 {
                            accent.with_alpha(0.38 * lit)
                        } else if r.same_artist {
                            accent.with_alpha(0.20)
                        } else {
                            Color::WHITE.with_alpha(0.07)
                        },
                    )
                    .scale(bounce(ui, cid, 1.0, 0.97))
                    .child(
                        div()
                            .size(disc_sz, disc_sz)
                            .no_shrink()
                            .child(crate::pages::playlist::build_cd_thumb(disc_sz, inner))
                            .child_opt(r.rank.map(|rk| {
                                row()
                                    .absolute(Some(-2.0), Some(-8.0), None, None)
                                    .h(17.0)
                                    .px(6.0)
                                    .radius(8.5)
                                    .center()
                                    .bg(Color::BLACK.with_alpha(0.84))
                                    .stroke(1.0, Color::WHITE.with_alpha(0.16))
                                    .child(text(format!("#{rk}"), bold(9.5, Color::WHITE)))
                            }))
                            .child_if(lit > 0.08, || {
                                row()
                                    .absolute(Some((disc_sz - 28.0) * 0.5), None, None, Some((disc_sz - 28.0) * 0.5))
                                    .size(28.0, 28.0)
                                    .radius(14.0)
                                    .center()
                                    .bg(accent.with_alpha(lit.clamp(0.0, 1.0)))
                                    .child(icon("play", 11.0, Color::WHITE))
                            }),
                    )
                    .child(text_raw(r.title.clone(), bold(12.0, Color::WHITE).lines(1)).align_center())
                    .child(text_raw(r.meta.clone(), font(10.5, Color::WHITE.with_alpha(0.55)).lines(1)).align_center()),
            );
        }
        shelf
    };

    let card = col()
        .w_full()
        .h_full()
        .pad(12.0, 16.0, 10.0, 16.0)
        .gap(10.0)
        .radius(18.0)
        .bg(Color::hex(0x111113))
        .stroke(1.0, Color::WHITE.with_alpha(0.08))
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .gap(8.0)
                        .align_center()
                        .child(text("More like this", bold(15.0, Color::WHITE)))
                        .child(
                            row()
                                .h(22.0)
                                .px(9.0)
                                .radius(11.0)
                                .align_center()
                                .bg(Color::WHITE.with_alpha(0.08))
                                .child(text_raw(tag_lbl, font(10.5, Color::WHITE.with_alpha(0.72)))),
                        ),
                )
                .child(text_raw(
                    if recs.is_empty() { String::new() } else { format!("{} tracks", recs.len()) },
                    font(11.5, Color::WHITE.with_alpha(0.50)),
                )),
        )
        .child(body);

    scene.push_clip(rect, 18.0);
    ui.render(scene, text_system, card, rect);
    scene.pop_clip();
}

fn yt_watch_circle_btn<'a>(ui: &mut Ui, me: Id, glyph: &'static str, active: bool, tint: Color) -> El<'a> {
    let h = hover(ui, me);
    row()
        .id(me)
        .size(38.0, 38.0)
        .radius(19.0)
        .center()
        .no_shrink()
        .bg(Color::WHITE.with_alpha(if active { 0.16 } else { 0.08 + 0.08 * h }))
        .stroke(1.0, Color::WHITE.with_alpha(if active { 0.24 } else { 0.10 }))
        .scale(bounce(ui, me, 1.05, 0.93))
        .child(icon(glyph, 15.0, if active { tint } else { Color::WHITE }))
}

fn pulse_tile<'a>(glyph: &'static str, label: &'static str, value: String) -> El<'a> {
    row()
        .grow(1.0)
        .min_w(0.0)
        .p(10.0)
        .gap(10.0)
        .radius(12.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.04))
        .stroke(1.0, Color::WHITE.with_alpha(0.07))
        .child(
            div()
                .size(32.0, 32.0)
                .radius(8.0)
                .no_shrink()
                .center()
                .bg(Color::WHITE.with_alpha(0.07))
                .child(icon(glyph, 14.0, Color::WHITE.with_alpha(0.75))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(label, bold(9.0, Color::WHITE.with_alpha(0.46)).tracking(0.10)))
                .child(text_raw(value, bold(15.0, Color::WHITE).lines(1))),
        )
}

fn service_badge<'a>(ui: &mut Ui, me: Id, code: &'static str, name: &'static str, bg: Color, fg: Color) -> El<'a> {
    let h = hover(ui, me);
    col()
        .id(me)
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .align_center()
        .scale(bounce(ui, me, 1.04, 0.94))
        .child(
            div()
                .w_full()
                .h(34.0)
                .radius(9.0)
                .center()
                .bg(bg.with_alpha(0.90 + 0.10 * h))
                .stroke(1.0, Color::WHITE.with_alpha(0.08 + 0.20 * h))
                .child(text(code, bold(12.5, fg))),
        )
        .child(text(name, font(10.0, Color::WHITE.with_alpha(0.58 + 0.24 * h)).lines(1)))
}

fn detail_bullet<'a>(label: &'static str, value: String) -> El<'a> {
    row()
        .w_full()
        .gap(10.0)
        .align_center()
        .child(div().size(5.0, 5.0).radius(2.5).bg(Color::WHITE.with_alpha(0.42)).no_shrink())
        .child(text(label, font(13.5, Color::WHITE.with_alpha(0.58))).no_shrink())
        .child(text_raw(value, bold(13.5, Color::WHITE).lines(2)).grow(1.0).min_w(0.0))
}

fn yt_seg_tab<'a>(ui: &mut Ui, me: Id, glyph: &'static str, label: &'static str, active: bool) -> El<'a> {
    let h = hover(ui, me);
    row()
        .id(me)
        .h(30.0)
        .px(13.0)
        .gap(6.0)
        .radius(15.0)
        .center()
        .no_shrink()
        .bg(Color::WHITE.with_alpha(if active { 0.18 } else { 0.06 * h }))
        .scale(bounce(ui, me, 1.03, 0.96))
        .child(icon(glyph, 13.5, if active { Color::WHITE } else { Color::WHITE.with_alpha(0.68) }))
        .child(text(label, bold(12.5, if active { Color::WHITE } else { Color::WHITE.with_alpha(0.72) })))
}

fn draw_quality_popup(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, accent: Color) {
    let full = Rect::new(0.0, 0.0, w, h);
    ui.render(scene, text_system, div().id(id("yt-scrim")).w_full().h_full(), full);

    let cur_key = current_quality_key(shell);
    let pw = 240.0;
    let ph = 340.0;
    let px = (w - EDGE_PAD - pw - 86.0).clamp(16.0, (w - pw - 16.0).max(16.0));
    let py = (h - BAR_H - 24.0 - ph).max(16.0);
    let rect = Rect::new(px, py, pw, ph);

    let sub_lbl = match shell.yt_res_label {
        Some((rw, rh)) => match live_quality_badge(Some((rw, rh))) {
            Some(b) => format!("Playing {rw}×{rh} · {b}"),
            None => format!("Playing {rw}×{rh}"),
        },
        None => "Select video quality".to_string(),
    };

    let mut list = col().w_full().gap(4.0);
    for (i, (key, label, _)) in QUALITIES.into_iter().enumerate() {
        let me = id_at("yt-q", i);
        let active = cur_key == key;
        let h_lit = hover(ui, me);
        let mut left = row().gap(6.0).align_center().child(text(label, bold(13.5, *TEXT)));
        let badge = match key {
            "2160" => Some("4K"),
            "1440" => Some("2K"),
            "1080" | "720" => Some("HD"),
            "auto" if shell.yt_res_label.is_some() => live_quality_badge(shell.yt_res_label),
            _ => None,
        };
        if let Some(b) = badge {
            left = left.child(text(b, bold(9.5, accent)));
        }
        let item = row()
            .id(me)
            .w_full()
            .h(34.0)
            .no_shrink()
            .px(12.0)
            .radius(10.0)
            .align_center()
            .justify_between()
            .bg(Color::WHITE.with_alpha(if active { 0.14 } else { 0.04 + 0.08 * h_lit }))
            .scale(bounce(ui, me, 1.01, 0.98))
            .child(left)
            .child_if(active, || icon("check", 14.0, Color::WHITE));
        list = list.child(item);
    }

    let card = col()
        .id(id("yt-q-card"))
        .w_full()
        .h_full()
        .p(14.0)
        .gap(10.0)
        .radius(16.0)
        .clip()
        .bg(Color::rgba(0.08, 0.08, 0.10, 0.96))
        .stroke(1.0, *BORDER_GLASS)
        .shadow(18.0, 48.0, Color::BLACK.with_alpha(0.60))
        .child(
            col()
                .no_shrink()
                .gap(2.0)
                .px(4.0)
                .child(text("Quality", bold(15.0, *TEXT)))
                .child(text(sub_lbl, font(11.5, *TEXT_SECONDARY))),
        )
        .child(list);

    ui.render(scene, text_system, card, rect);
}

fn draw_video_picker(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    w: f32,
    h: f32,
    s: f32,
    time: f32,
) {
    let full = Rect::new(0.0, 0.0, w, h);
    scene.fill(full, 0.0, Color::BLACK.with_alpha(0.55));
    ui.render(scene, text_system, div().id(id("yt-scrim")).w_full().h_full(), full);

    let cw = 540.0_f32.min(w - 32.0);
    let ch = 640.0_f32.min(h - 48.0);
    let rect = Rect::new((w - cw) * 0.5, (h - ch) * 0.5, cw, ch);

    let prev_query = ui.memory::<YtUiState>(id("yt-state")).picker_query.clone();
    let mut query = prev_query.clone();
    let (search_el, edited, submitted) = text_field(
        ui,
        id("yt-picker-search"),
        &mut query,
        TextFieldOpts {
            placeholder: "Search YouTube videos",
            max_len: 120,
            digits_only: false,
            font_size: 14.0,
            height: 44.0,
            radius: 12.0,
            px: 14.0,
            icon_size: 16.0,
            border: true,
            tracking: 0.0,
            clearable: true,
            ..Default::default()
        },
    );
    let changed = edited || query != prev_query;
    let (trigger_search, cur_choice) = {
        let st = ui.memory::<YtUiState>(id("yt-state"));
        if changed {
            st.picker_query = query.clone();
            st.picker_last_edit = time;
            st.picker_dirty = true;
            st.picker_choice = -1;
        }
        let fire = (submitted && !query.trim().is_empty()) || (st.picker_dirty && (time - st.picker_last_edit) >= 0.40);
        if fire {
            st.picker_dirty = false;
        }
        (fire, st.picker_choice)
    };
    if trigger_search {
        if let Some(song) = shell.current.clone() {
            let trimmed = query.trim().to_string();
            if trimmed.is_empty() {
                shell.yt_choices.clear();
                shell.yt_choices_loading = false;
            } else {
                shell.yt_choices_loading = true;
                shell.backend.search_videos(song.id, trimmed);
            }
        }
    }

    let local_saved = shell
        .current
        .as_ref()
        .and_then(|song| shell.backend.downloads.saved_video_stream(&song.id));

    let mut list = col()
        .w_full()
        .gap(8.0)
        .pad(0.0, 10.0, 4.0, 0.0);

    if let Some(ref local) = local_saved {
        let sz = local
            .content_length
            .map(crate::backend::format_bytes)
            .unwrap_or_else(|| "Saved".to_string());
        let res = if local.height >= 2160 {
            "4K".to_string()
        } else if local.height >= 1440 {
            "2K".to_string()
        } else if local.height > 0 {
            format!("{}p", local.height)
        } else {
            "Local".to_string()
        };
        let is_local_playing = shell.yt_video_offline && shell.yt_video_image.is_some();
        let lh = hover(ui, id("yt-pick-local"));
        let local_row = row()
            .id(id("yt-pick-local"))
            .w_full()
            .no_shrink()
            .p(12.0)
            .gap(10.0)
            .radius(12.0)
            .align_center()
            .justify_between()
            .bg(Color::hex(0x1DB954).with_alpha(if is_local_playing { 0.18 } else { 0.10 + 0.06 * lh }))
            .stroke(1.0, Color::hex(0x1DB954).with_alpha(if is_local_playing { 0.65 } else { 0.30 }))
            .scale(bounce(ui, id("yt-pick-local"), 1.01, 0.98))
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(
                        row()
                            .gap(8.0)
                            .align_center()
                            .child(text("Local video (Downloaded)", bold(13.5, *TEXT)))
                            .child(
                                row()
                                    .h(18.0)
                                    .px(6.0)
                                    .radius(9.0)
                                    .center()
                                    .bg(Color::hex(0x1DB954).with_alpha(0.28))
                                    .child(text("LOCAL", bold(9.0, Color::hex(0x7CFFB2)))),
                            ),
                    )
                    .child(text(format!("{res} · {sz} · Plays from disk"), font(11.5, *TEXT_SECONDARY))),
            )
            .child_if(is_local_playing, || icon("check", 16.0, Color::hex(0x7CFFB2)));
        list = list.child(local_row);
    }

    let fh = hover(ui, id("yt-pick-folder"));
    let folder_row = row()
        .id(id("yt-pick-folder"))
        .w_full()
        .no_shrink()
        .p(12.0)
        .gap(10.0)
        .radius(12.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.06 + 0.08 * fh))
        .stroke(1.0, Color::WHITE.with_alpha(0.10 + 0.14 * fh))
        .scale(bounce(ui, id("yt-pick-folder"), 1.01, 0.98))
        .child(icon("folder", 18.0, *TEXT))
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(text("From folder...", bold(13.5, *TEXT)))
                .child(text("Choose an MP4 video file from your computer", font(11.5, *TEXT_SECONDARY))),
        );

    list = list
        .child(folder_row)
        .child(choice_row(ui, id("yt-pick-auto"), "Automatic", "Find the matching music video automatically", cur_choice == -1))
        .child(choice_row(ui, id("yt-pick-none"), "None", "Don't show a video for this song", cur_choice == -2));

    if shell.yt_choices_loading && shell.yt_choices.is_empty() {
        list = list.child(div().p(16.0).child(text("Searching YouTube videos...", font(13.5, *TEXT_SECONDARY))));
    } else if shell.yt_choices.is_empty() {
        list = list.child(div().p(16.0).child(text("No videos found. Try another search.", font(13.5, *TEXT_SECONDARY))));
    } else {
        for (i, v) in shell.yt_choices.iter().take(12).enumerate() {
            let me = id_at("yt-pick-item", i);
            let h_lit = hover(ui, me);
            let picked = cur_choice == i as i32;
            let thumb = shell.images.get(&shell.backend, &v.thumbnail, 96.0, 54.0, s);
            let row_el = row()
                .id(me)
                .w_full()
                .no_shrink()
                .p(8.0)
                .gap(12.0)
                .radius(12.0)
                .align_center()
                .bg(Color::WHITE.with_alpha(if picked { 0.14 } else { 0.05 + 0.08 * h_lit }))
                .stroke(1.0, if picked { Color::WHITE.with_alpha(0.55) } else { Color::TRANSPARENT })
                .scale(bounce(ui, me, 1.01, 0.98))
                .child(match thumb {
                    Some(img) => crate::ui::image(img).size(96.0, 54.0).radius(8.0).no_shrink(),
                    None => div().size(96.0, 54.0).radius(8.0).bg(*SURFACE).no_shrink(),
                })
                .child(
                    col()
                        .grow(1.0)
                        .gap(3.0)
                        .min_w(0.0)
                        .child(text_raw(v.title.clone(), bold(13.5, *TEXT).lines(1)))
                        .child(text_raw(v.artist_names(), font(12.0, *TEXT_SECONDARY).lines(1))),
                )
                .child_if(picked, || icon("check", 16.0, Color::WHITE));
            list = list.child(row_el);
        }
    }

    let scroll_list = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_y(id("yt-picker-scroll"))
        .clip()
        .child(list);

    let save_btn = row()
        .id(id("yt-pick-save"))
        .w_full()
        .h(44.0)
        .no_shrink()
        .radius(22.0)
        .center()
        .bg(Color::WHITE)
        .scale(bounce(ui, id("yt-pick-save"), 1.01, 0.97))
        .child(text("Save", bold(14.5, Color::hex(0x111113))));

    let header_row = row()
        .w_full()
        .no_shrink()
        .justify_between()
        .align_center()
        .child(
            row()
                .gap(12.0)
                .align_center()
                .child(
                    div()
                        .size(40.0, 40.0)
                        .radius(20.0)
                        .no_shrink()
                        .center()
                        .bg(Color::WHITE)
                        .child(icon("play", 16.0, YT_RED)),
                )
                .child(
                    col()
                        .gap(2.0)
                        .child(text("Select video", bold(19.0, *TEXT)))
                        .child(text("Choose the YouTube video for this song", font(12.5, *TEXT_SECONDARY))),
                ),
        )
        .child(yt_icon_btn(ui, id("yt-picker-close"), "close", false));

    let card = col()
        .id(id("yt-picker-card"))
        .w_full()
        .h_full()
        .p(22.0)
        .gap(14.0)
        .radius(22.0)
        .clip()
        .bg(Color::rgba(0.08, 0.08, 0.10, 0.96))
        .stroke(1.0, *BORDER_GLASS)
        .shadow(24.0, 64.0, Color::BLACK.with_alpha(0.62))
        .child(header_row)
        .child(div().w_full().no_shrink().child(search_el))
        .child(scroll_list)
        .child(save_btn);

    ui.render(scene, text_system, card, rect);
}

fn choice_row<'a>(ui: &mut Ui, me: Id, title: &'static str, detail: &'static str, picked: bool) -> El<'a> {
    let h = hover(ui, me);
    row()
        .id(me)
        .w_full()
        .no_shrink()
        .p(12.0)
        .gap(10.0)
        .radius(12.0)
        .align_center()
        .justify_between()
        .bg(Color::WHITE.with_alpha(if picked { 0.14 } else { 0.05 + 0.08 * h }))
        .stroke(1.0, if picked { Color::WHITE.with_alpha(0.55) } else { Color::TRANSPARENT })
        .scale(bounce(ui, me, 1.01, 0.98))
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(text(title, bold(13.5, *TEXT)))
                .child(text(detail, font(11.5, *TEXT_SECONDARY))),
        )
        .child_if(picked, || icon("check", 16.0, Color::WHITE))
}

fn lyric_text<'a>(s: String, style: crate::gfx::TextStyle, outline: bool) -> El<'a> {
    if !outline {
        return text_raw(s, style);
    }
    let s_draw = s.clone();
    crate::ui::text_paint(s, style, move |p, rect, styled| {
        let d = (styled.size * 0.055).clamp(1.2, 3.6);
        let alpha = (styled.color.a * 0.96).clamp(0.0, 1.0);
        let border = styled.clone().color(Color::BLACK.with_alpha(alpha));
        for &(dx, dy) in &[
            (-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d),
            (-d * 0.72, -d * 0.72), (d * 0.72, -d * 0.72),
            (-d * 0.72, d * 0.72), (d * 0.72, d * 0.72),
        ] {
            p.scene.text(p.text, &s_draw, rect.x + dx, rect.y + dy, &border);
        }
        p.scene.text(p.text, &s_draw, rect.x, rect.y, styled);
    })
}

fn yt_icon_btn<'a>(ui: &mut Ui, me: Id, glyph: &'static str, active: bool) -> El<'a> {
    let h = hover(ui, me);
    row()
        .id(me)
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .bg(Color::WHITE.with_alpha(if active { 0.22 } else { 0.08 * h }))
        .scale(bounce(ui, me, 1.05, 0.90))
        .child(icon(glyph, 16.0, *TEXT))
}

fn yt_pill<'a>(ui: &mut Ui, me: Id, label: &'static str, active: bool) -> El<'a> {
    let h = hover(ui, me);
    row()
        .id(me)
        .h(22.0)
        .px(8.0)
        .radius(11.0)
        .center()
        .bg(if active { Color::WHITE } else { Color::WHITE.with_alpha(0.14 + 0.08 * h) })
        .scale(bounce(ui, me, 1.04, 0.92))
        .child(text(label, bold(10.5, if active { Color::BLACK } else { Color::WHITE })))
}
