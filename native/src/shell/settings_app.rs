// the app itself, its language, the tray, updates, what it keeps on disk, and starting over

use super::settings::{action_pill, card_group, row_divider, section_title, toggle_row_note};
use super::settings_parts::{chip, flag_switch, group, head, line, pref_switch};
use super::settings_prefs::{set_pref, Category};
use super::Shell;
use crate::backend::format_bytes;
#[cfg(target_os = "linux")]
use crate::gfx::Color;
use crate::theme::{bold, font, SETTINGS_CARD, TEXT, TEXT_SECONDARY};
use crate::ui::{col, id, id_at, row, text, El, Ui};
use serde_json::json;

#[cfg(target_os = "linux")]
const GREEN: Color = Color::hex(0x4ade80);

pub(super) fn general<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let explicit = line("bh-exp", "close", "Hide explicit songs on Home", "They still show up in search and your library.");
    let rest = line("bh-bg-restrict", "clock", "Rest in the background", "Uses less memory and battery while Mochy is out of sight. Music keeps playing.");
    let language = language_row(shell, ui, dirty);
    let explicit = flag_switch(&mut shell.settings.hide_explicit, ui, dirty, &explicit);
    let (rest, _) = pref_switch(&mut shell.settings, ui, dirty, &rest, &["behavior", "backgroundRestriction"], true);
    let page = col().w_full().child(head(Category::Behavior)).child(card_group().child(language)).child(group(vec![explicit, rest]).margin(12.0, 0.0, 0.0, 0.0));
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let page = page.child(section_title("When the window is closed")).child(tray_rows(shell, ui, dirty));
    page.child(super::update::section(shell, ui, dirty))
}

// the computer's own language, or one of ours whatever the computer uses
fn language_row<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let opts = [
        ("system", "System"),
        ("en", "English"),
        ("ko", "한국어"),
        ("es", "Español"),
        ("fr", "Français"),
        ("pt-BR", "Português (BR)"),
    ];
    let current = super::settings_prefs::language(&shell.settings).to_string();

    let mut chips = row().w_full().wrap().gap(8.0);
    for (idx, (value, label)) in opts.into_iter().enumerate() {
        let me = id_at("bh-lang", idx);
        let on = value == current;
        if ui.clicked(me) && !on {
            set_pref(&mut shell.settings, &["behavior", "language"], json!(value));
            crate::i18n::set_choice(value);
            // korean lyrics drop their romanised line in korean, so the song playing now loads its lyrics again
            if let (Some(song), super::LyricsState::Found(_)) = (shell.current.clone(), &shell.lyrics) {
                let pick = shell.lyrics_source.map_or(crate::backend::LyricsPick::Usual, crate::backend::LyricsPick::Provider);
                shell.backend.lyrics(song, pick);
            }
            *dirty = true;
        }
        chips = chips.child(chip(ui, me, label, on));
    }

    col().id(id("bh-lang-row")).w_full().pad(12.0, 14.0, 14.0, 14.0).gap(12.0).child(text("Language", bold(14.0, *TEXT))).child(chips)
}

// keep playing in the tray, and the gnome top bar buttons when gnome is the desktop
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn tray_rows<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let group = card_group();
    #[cfg(target_os = "macos")]
    let group = {
        let enabled = super::settings_prefs::menu_bar_enabled(&shell.settings);
        let (menu, clicked) = toggle_row_note(ui, id("bh-menu-bar"), Some("play"), "Show Mochy in the menu bar", ("The song and its buttons, up next to the clock.", *TEXT_SECONDARY), enabled);
        if clicked {
            set_pref(&mut shell.settings, &["behavior", "menuBar"], json!(!enabled));
            *dirty = true;
        }
        let group = group.child(menu);
        if !enabled {
            return group;
        }
        group.child(row_divider())
    };
    let close_to_tray = crate::shell::settings_prefs::close_to_tray_enabled(&shell.settings);
    let (r_tray, f_tray) = toggle_row_note(ui, id("bh-tray"), Some("winMin"), "Keep playing in tray when closed", ("Closing the window leaves the music on.", *TEXT_SECONDARY), close_to_tray);
    if f_tray {
        set_pref(&mut shell.settings, &["behavior", "closeToTray"], json!(!close_to_tray));
        *dirty = true;
    }
    let group = group.child(r_tray);
    #[cfg(not(target_os = "linux"))]
    {
        return group;
    }
    #[cfg(target_os = "linux")]
    {
    if !crate::gnome_panel::is_gnome_session() {
        return group;
    }
    let top_bar = crate::shell::settings_prefs::top_bar_controls_enabled(&shell.settings);
    let note = if top_bar && shell.top_bar_extension_active() {
        ("Active in your GNOME top bar", GREEN)
    } else if top_bar {
        ("Installed. Log out and back in once so GNOME can load it.", Color::hex(0xfbbf24))
    } else {
        ("Shows Mochy, Previous, Play/Pause and Next in the top bar", *TEXT_SECONDARY)
    };
    let (r_bar, f_bar) = toggle_row_note(ui, id("bh-topbar"), Some("play"), "Show playback buttons in top bar (GNOME)", note, top_bar);
    if f_bar {
        let next = !top_bar;
        set_pref(&mut shell.settings, &["behavior", "topBarControls"], json!(next));
        shell.set_top_bar_controls(next);
        *dirty = true;
    }
    group.child(row_divider()).child(r_bar)
    }
}

pub(super) fn storage<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if ui.clicked(id("st-clear")) {
        shell.backend.clear_cache();
    }
    if ui.clicked(id("st-export")) {
        shell.backend.export_user_data();
    }
    if ui.clicked(id("st-import")) {
        shell.backend.import_user_data();
    }
    if ui.clicked(id("st-dl-open")) {
        shell.backend.open_downloads_folder(None);
    }
    if ui.clicked(id("st-dl-pick")) {
        shell.backend.pick_downloads_folder();
    }
    if ui.clicked(id("st-dl-reset")) {
        set_pref(&mut shell.settings, &["downloads", "folder"], json!(""));
        shell.backend.set_downloads_folder(None);
        *dirty = true;
    }
    let dl_include = super::settings_prefs::include_downloads_in_local(&shell.settings);
    let dl_lyrics = super::settings_prefs::downloads_save_lyrics(&shell.settings);
    let dl_covers = super::settings_prefs::downloads_save_covers(&shell.settings);
    let dl_video = super::settings_prefs::downloads_save_video(&shell.settings);
    let dl_vid_q = super::settings_prefs::downloads_video_quality(&shell.settings).to_string();
    let (r_inc, f_inc) = super::settings::toggle_row(ui, id("st-dl-include"), Some("music"), "Include downloads in Local music", dl_include);
    let (r_lyr, f_lyr) = super::settings::toggle_row(ui, id("st-dl-lyrics"), Some("lyrics"), "Save lyrics with downloads", dl_lyrics);
    let (r_cov, f_cov) = super::settings::toggle_row(ui, id("st-dl-covers"), Some("image"), "Save covers with downloads", dl_covers);
    let (r_vid, f_vid) = super::settings::toggle_row(ui, id("st-dl-video"), Some("play"), "Download video along with song", dl_video);
    if f_inc {
        set_pref(&mut shell.settings, &["downloads", "includeInLocal"], json!(!dl_include));
        *dirty = true;
    }
    if f_lyr {
        set_pref(&mut shell.settings, &["downloads", "saveLyrics"], json!(!dl_lyrics));
        *dirty = true;
    }
    if f_cov {
        set_pref(&mut shell.settings, &["downloads", "saveCovers"], json!(!dl_covers));
        *dirty = true;
    }
    if f_vid {
        set_pref(&mut shell.settings, &["downloads", "saveVideo"], json!(!dl_video));
        *dirty = true;
    }
    const VID_QUALITIES: [(&str, &str); 5] = [
        ("2160", "4K"),
        ("1440", "2K"),
        ("1080", "1080p"),
        ("720", "720p"),
        ("480", "480p"),
    ];
    let mut vid_q_row = row().w_full().wrap().gap(6.0);
    for (qi, (key, label)) in VID_QUALITIES.iter().enumerate() {
        let qid = id_at("st-dl-vid-q", qi);
        if ui.clicked(qid) {
            set_pref(&mut shell.settings, &["downloads", "videoQuality"], json!(*key));
            *dirty = true;
        }
        vid_q_row = vid_q_row.child(action_pill(ui, qid, *label, false, dl_vid_q == *key));
    }

    let dl_rows = shell.backend.downloads.rows();
    let dl_bytes: u64 = dl_rows.iter().map(crate::downloads::Download::file_bytes).sum();
    let custom_dir = super::settings_prefs::downloads_folder(&shell.settings);
    let dl_path = shell.backend.downloads.root().to_string_lossy().into_owned();

    let st = shell.storage;
    let stat_box = |label: &'static str, value: String| {
        col()
            .grow(1.0)
            .min_w(0.0)
            .p(16.0)
            .radius(22.0)
            .bg(*SETTINGS_CARD)
            .gap(4.0)
            .child(text(label, font(12.0, *TEXT_SECONDARY)))
            .child(text(value, bold(20.0, *TEXT)))
    };

    let stats_row = row()
        .w_full()
        .wrap()
        .gap(10.0)
        .child(stat_box("Library", format_bytes(st.library_bytes)))
        .child(stat_box("Music files", format_bytes(st.local_bytes)))
        .child(stat_box("Downloads", format_bytes(dl_bytes)))
        .child(stat_box("Playlist covers", format_bytes(st.covers_bytes)));

    let folder_card = card_group()
        .pad(16.0, 16.0, 16.0, 16.0)
        .gap(10.0)
        .child(
            col()
                .gap(3.0)
                .child(text("Downloads folder", bold(14.0, *TEXT)))
                .child(text(dl_path, font(12.0, *TEXT_SECONDARY).lines(2))),
        )
        .child(
            row()
                .w_full()
                .wrap()
                .gap(8.0)
                .child(action_pill(ui, id("st-dl-pick"), "Change folder", false, false))
                .child(action_pill(ui, id("st-dl-open"), "Open folder", false, false))
                .child_if(custom_dir.is_some(), || action_pill(ui, id("st-dl-reset"), "Reset default", false, false)),
        );

    let mut dl_toggles = card_group()
        .child(r_inc)
        .child(row_divider())
        .child(r_lyr)
        .child(row_divider())
        .child(r_cov)
        .child(row_divider())
        .child(r_vid);
    if dl_video {
        dl_toggles = dl_toggles
            .child(row_divider())
            .child(
                col()
                    .w_full()
                    .pad(12.0, 16.0, 14.0, 16.0)
                    .gap(8.0)
                    .child(text("Video download quality", bold(13.5, *TEXT)))
                    .child(text("Falls back to highest available quality if your selection isn't available.", font(11.5, *TEXT_SECONDARY)))
                    .child(vid_q_row),
            );
    }

    col()
        .w_full()
        .child(head(Category::Storage))
        .child(stats_row)
        .child(section_title("Downloads"))
        .child(folder_card)
        .child(crate::ui::div().h(8.0))
        .child(dl_toggles)
        .child(section_title("Make room"))
        .child(act_row(ui, "st-clear", "Clear the cache", "Covers and pages load again the next time you see them.", "Clear"))
        .child(section_title("Backup"))
        .child(
            card_group()
                .child(act_line(ui, "st-export", "Save a backup", "Your library, playlists and settings in one file.", "Save"))
                .child(row_divider())
                .child(act_line(ui, "st-import", "Bring one back", "Picks up a backup file you saved before.", "Open")),
        )
}

// what a button does on the left and the button on the right
fn act_line<'a>(ui: &mut Ui, me: &'static str, title: &'static str, note: &'static str, label: &'static str) -> El<'a> {
    row()
        .w_full()
        .px(14.0)
        .py(11.0)
        .gap(14.0)
        .align_center()
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(title, bold(14.0, *TEXT))).child(text(note, font(12.0, *TEXT_SECONDARY)).wrap()))
        .child(action_pill(ui, id(me), label, false, false))
}

fn act_row<'a>(ui: &mut Ui, me: &'static str, title: &'static str, note: &'static str, label: &'static str) -> El<'a> {
    card_group().child(act_line(ui, me, title, note, label))
}

pub(super) fn advanced<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    if ui.clicked(id("adv-reset")) {
        use super::alert::{Alert, AlertAction::*};
        shell.alert = Some(Alert::problem("Put every setting back?", "Everything on these pages goes back to how it was at the start. Your name, library, playlists and downloads stay.", vec![Cancel, ResetSettings]));
    }
    if ui.clicked(id("adv-reset-app")) {
        shell.settings_ui.confirm_reset_app = true;
    }
    if ui.clicked(id("adv-reset-app-cancel")) {
        shell.settings_ui.confirm_reset_app = false;
    }
    if ui.clicked(id("adv-reset-app-confirm")) {
        shell.settings_ui.confirm_reset_app = false;
        shell.toast("Resetting Mochy and restarting…".into());
        shell.backend.reset_app();
    }
    let danger = crate::gfx::Color::hex(0xFF6B6B);
    let reset_app_row = if shell.settings_ui.confirm_reset_app {
        col()
            .w_full()
            .p(14.0)
            .gap(10.0)
            .child(text(
                "This erases all profiles, library data, playlists, history, stats, settings, logins, and cached covers on this computer, then restarts Mochy. Your local music files and cloud accounts stay safe.",
                font(12.5, danger).line_height(1.4),
            ))
            .child(
                row()
                    .gap(8.0)
                    .child(action_pill(ui, id("adv-reset-app-confirm"), "Erase everything & restart", true, true))
                    .child(action_pill(ui, id("adv-reset-app-cancel"), "Cancel", false, false)),
            )
    } else {
        row()
            .w_full()
            .px(14.0)
            .py(11.0)
            .gap(14.0)
            .align_center()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text("Reset whole app", bold(14.0, danger)))
                    .child(text("Erase all local data and profiles, and start fresh.", font(12.0, *TEXT_SECONDARY))),
            )
            .child(action_pill(ui, id("adv-reset-app"), "Reset whole app", true, false))
    };
    let management = (!crate::system::MOBILE).then(|| management(shell, ui));
    col()
        .w_full()
        .child(head(Category::Advanced))
        .child(act_row(ui, "adv-reset", "Put every setting back", "Your library, playlists and downloads stay as they are.", "Reset"))
        .child(section_title("Factory reset"))
        .child(card_group().child(reset_app_row))
        .child_opt(management)
}

// every setting as it was on the first day, except who you are
pub(super) fn reset(shell: &mut Shell) {
    #[cfg(target_os = "linux")]
    let was_top_bar = super::settings_prefs::top_bar_controls_enabled(&shell.settings);
    let you = shell.settings.prefs.get("profile").cloned();
    shell.settings = mochy_core::library::AppSettings::default();
    if let Some(you) = you {
        set_pref(&mut shell.settings, &["profile"], you);
    }
    #[cfg(target_os = "linux")]
    if was_top_bar {
        shell.set_top_bar_controls(false);
    }
    shell.apply_settings();
    shell.backend.update_settings(shell.settings.clone());
    shell.toast("Every setting is back to how it started.".into());
}

fn management<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    use super::alert::{Alert, AlertAction::*};
    let onboard = id("adv-onboarding");
    let remove = id("adv-uninstall");
    if shell.settings_ui.removal.is_none() {
        if ui.clicked(onboard) {
            shell.alert = Some(Alert::problem("Return to onboarding?", "Mochy will restart at the welcome screen. Your profiles, settings, library and downloads will stay on this computer.", vec![Cancel, Onboarding]));
        } else if ui.clicked(remove) {
            let note = if cfg!(windows) {
                "Mochy will close and open its uninstaller. Your library and downloads will be kept."
            } else if cfg!(target_os = "macos") {
                "Move this copy of Mochy to the Trash and quit? Your library and downloads will be kept."
            } else {
                "Remove this installation and quit? System packages may require authorization. Your library and downloads will be kept."
            };
            shell.alert = Some(Alert::problem("Uninstall Mochy?", note, vec![Cancel, Uninstall]));
        }
    }
    let buttons = row().w_full().wrap().p(14.0).gap(8.0)
        .child(action_pill(ui, onboard, "See the welcome screen again", false, false))
        .child(action_pill(ui, remove, if shell.settings_ui.removal.is_some() { "Uninstalling…" } else { "Uninstall Mochy" }, true, false));
    col().w_full().child(section_title("Manage Mochy")).child(card_group().child(buttons))
}

// Package authorization can take a while. Keep the player and window responsive.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(super) fn start_removal(shell: &mut Shell) {
    if shell.settings_ui.removal.is_some() { return; }
    let (tx, rx) = std::sync::mpsc::channel();
    let wake = shell.wake.clone();
    match std::thread::Builder::new().name("mochy-remove".into()).spawn(move || {
        let _ = tx.send(crate::setup::remove_installed());
        wake();
    }) {
        Ok(_) => shell.settings_ui.removal = Some(rx),
        Err(e) => shell.toast(format!("Could not start uninstall ({e}).")),
    }
}

pub(super) fn poll_removal(shell: &mut Shell) {
    use super::alert::{Alert, AlertAction};
    let Some(rx) = &shell.settings_ui.removal else { return };
    match rx.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => return,
        Ok(Ok(())) => shell.window_request = Some(super::WindowRequest::Quit),
        result => {
            let reason = result.unwrap_or_else(|_| Err("The uninstaller stopped unexpectedly.".into())).unwrap_err();
            shell.alert = Some(Alert::problem("Could not uninstall Mochy", reason, vec![AlertAction::Dismiss]));
        }
    }
    shell.settings_ui.removal = None;
}
