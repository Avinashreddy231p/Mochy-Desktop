// the folders and single files on this computer that mochy plays from

use super::settings::{action_pill, card_group, light_badge, row_divider, section_title};
use super::settings_parts::head;
use super::settings_prefs::Category;
use super::Shell;
use crate::gfx::Color;
use crate::theme::{bold, font, BORDER_SUBTLE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, icon, id, id_at, row, text, El, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if ui.clicked(id("loc-add")) {
        shell.backend.pick_music_folder();
    }
    if ui.clicked(id("loc-files")) {
        shell.backend.pick_local_files();
    }
    if ui.clicked(id("loc-scan-os")) {
        shell.backend.scan_os_local();
    }
    if ui.clicked(id("loc-rescan")) {
        shell.backend.rescan_local();
    }
    let mut remove_folder = None;
    for (idx, folder) in shell.settings.shared_folders.iter().enumerate() {
        if ui.clicked(id_at("loc-rm", idx)) {
            remove_folder = Some(folder.clone());
        }
    }
    if let Some(folder) = remove_folder {
        shell.backend.remove_local_folder(folder);
    }
    let mut remove_file = None;
    for (idx, file) in shell.settings.local_files.iter().enumerate() {
        if ui.clicked(id_at("loc-file-rm", idx)) {
            remove_file = Some(file.clone());
        }
    }
    if let Some(file) = remove_file {
        shell.backend.remove_local_file(file);
    }

    let mut list = card_group();
    if shell.settings.shared_folders.is_empty() {
        list = list.child(text("No folders yet. Add one and its songs show up in your library, played right from where they are.", font(13.0, *TEXT_SECONDARY).line_height(1.4)).wrap().p(14.0));
    } else {
        for (idx, folder) in shell.settings.shared_folders.iter().enumerate() {
            if idx > 0 {
                list = list.child(row_divider());
            }
            list = list.child(
                row()
                    .w_full()
                    .px(14.0)
                    .py(10.0)
                    .gap(10.0)
                    .child(light_badge("folder"))
                    .child(text(folder.clone(), font(13.0, *TEXT).lines(1)).grow(1.0).min_w(0.0))
                    .child(action_pill(ui, id_at("loc-rm", idx), "Remove", true, false)),
            );
        }
    }

    let mut out = col()
        .w_full()
        .child(head(Category::Local))
        .child(
            row()
                .w_full()
                .wrap()
                .gap(10.0)
                .margin(0.0, 0.0, 14.0, 0.0)
                .child(action_pill(ui, id("loc-add"), "Add folder", false, true))
                .child(action_pill(ui, id("loc-files"), "Add songs", false, false))
                .child(action_pill(ui, id("loc-scan-os"), "Find music for me", false, false))
                .child(action_pill(ui, id("loc-rescan"), "Look again", false, false)),
        )
        .child(section_title("Folders Mochy looks in"))
        .child(list);

    if !shell.settings.local_files.is_empty() {
        let mut files = card_group();
        for (idx, file) in shell.settings.local_files.iter().enumerate() {
            if idx > 0 {
                files = files.child(row_divider());
            }
            let name = std::path::Path::new(file)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(file.as_str())
                .to_string();
            files = files.child(
                row()
                    .w_full()
                    .px(14.0)
                    .py(10.0)
                    .gap(10.0)
                    .child(light_badge("music"))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(name, font(13.0, *TEXT).lines(1)))
                            .child(text(file.clone(), font(11.0, *TEXT_SECONDARY).lines(1))),
                    )
                    .child(action_pill(ui, id_at("loc-file-rm", idx), "Remove", true, false)),
            );
        }
        out = out.child(section_title("Single songs")).child(files);
    }

    // artist separators editor for offline/downloaded multi-artist tags
    let mut seps = super::settings_prefs::artist_separators(&shell.settings);
    let mut seps_changed = false;
    let mut remove_sep = None;
    for (idx, _) in seps.iter().enumerate() {
        if ui.clicked(id_at("loc-sep-rm", idx)) {
            remove_sep = Some(idx);
        }
    }
    if let Some(idx) = remove_sep {
        if idx < seps.len() {
            seps.remove(idx);
            seps_changed = true;
        }
    }
    if ui.clicked(id("loc-sep-reset")) {
        seps = mochy_core::local::DEFAULT_ARTIST_SEPARATORS.iter().map(|s| s.to_string()).collect();
        seps_changed = true;
    }
    let (sep_input, _, sep_submitted) = text_field(
        ui,
        id("loc-sep-input"),
        &mut shell.settings_ui.new_separator,
        TextFieldOpts {
            placeholder: "Add separator (e.g. &, x, with)",
            max_len: 16,
            clearable: true,
            height: 36.0,
            radius: 18.0,
            font_size: 13.0,
            ..TextFieldOpts::default()
        },
    );
    if ui.clicked(id("loc-sep-add")) || sep_submitted {
        let candidate = shell.settings_ui.new_separator.trim().to_string();
        if !candidate.is_empty() && !seps.iter().any(|s| s.eq_ignore_ascii_case(&candidate)) {
            seps.push(candidate);
            seps_changed = true;
        }
        shell.settings_ui.new_separator.clear();
    }
    if seps_changed {
        super::settings_prefs::set_artist_separators(&mut shell.settings, seps.clone());
        *dirty = true;
    }

    let mut chips = row().w_full().wrap().gap(8.0);
    if seps.is_empty() {
        chips = chips.child(text("No separators active — artist tags stay combined as written.", font(12.0, *TEXT_SECONDARY)));
    } else {
        for (idx, sep) in seps.iter().enumerate() {
            let cid = id_at("loc-sep-rm", idx);
            let ch = hover(ui, cid);
            let cs = bounce(ui, cid, 1.0, 0.94);
            chips = chips.child(
                row()
                    .id(cid)
                    .h(30.0)
                    .px(12.0)
                    .gap(6.0)
                    .radius(15.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.08 + 0.08 * ch))
                    .stroke(1.0, *BORDER_SUBTLE)
                    .scale(cs)
                    .child(text(sep.clone(), bold(12.5, *TEXT)))
                    .child(icon("close", 10.5, TEXT_SECONDARY.lerp(*TEXT, ch))),
            );
        }
    }

    let sep_card = card_group().child(
        col()
            .w_full()
            .p(14.0)
            .gap(12.0)
            .child(text("Split multi-artist tags on offline & downloaded songs into separate clickable artists. Click a separator to remove it.", font(12.5, *TEXT_SECONDARY)))
            .child(chips)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .align_center()
                    .child(sep_input.grow(1.0).min_w(0.0))
                    .child(action_pill(ui, id("loc-sep-add"), "Add", false, true))
                    .child(action_pill(ui, id("loc-sep-reset"), "Reset defaults", false, false)),
            ),
    );
    out = out.child(section_title("Artist separators")).child(sep_card);
    out
}
