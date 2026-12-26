// add a module by link or archive, switch it on or off, configure or remove it

use super::settings::{action_pill, card_group, page_title, row_divider, section_title};
use super::Shell;
use crate::gfx::Color;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, id_pair, row, text, text_raw, El, Ui};
use crate::widgets::{hover, text_field, toggle_switch, TextFieldOpts};
use mochy_core::modules::{CatalogEntry, Module};
use mochy_core::monochrome;

#[derive(Default)]
pub(crate) struct ModulesUi {
    pub list: Vec<Module>,
    pub asked: bool,
    link: String,
    pub adding: bool,
    catalog_open: bool,
    catalog_loading: bool,
    catalog: Option<Result<Vec<CatalogEntry>, String>>,
    // built-in monochrome lossless flac module state
    monochrome: Option<monochrome::StatusSnapshot>,
    mono_asked: bool,
    mono_open: bool,
    mono_busy: bool,
    mono_link: String,
    // the module whose page is open in the list, and the text fields' values while they're typed
    open: Option<String>,
    drafts: std::collections::HashMap<(String, String), String>,
    pub(super) theme_page: Option<(String, String)>,
    pub(super) editor: Option<super::module_editor::Editor>,
}

impl ModulesUi {
    pub fn accept_catalog(&mut self, result: Result<Vec<CatalogEntry>, String>) {
        self.catalog_loading = false;
        self.catalog = Some(result);
    }

    pub fn accept_monochrome(&mut self, status: monochrome::StatusSnapshot) {
        self.mono_busy = false;
        self.monochrome = Some(status);
    }

    pub fn mono_enabled(&self) -> bool {
        self.monochrome.as_ref().map_or(true, |s| s.enabled)
    }

    pub fn mono_stream_quality(&self) -> monochrome::Quality {
        self.monochrome.as_ref().map_or(monochrome::Quality::Lossless, |s| s.stream_quality)
    }
}

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    if let Some((module_id, page_id)) = shell.modules.theme_page.clone() {
        if let Some(module) = shell.modules.list.iter().find(|module| module.id == module_id && module.enabled).cloned() {
            if page_id == super::module_editor::PAGE {
                let back = id("module-page-back");
                if !ui.clicked(back) {
                    return col().w_full().gap(12.0)
                        .child(row().child(action_pill(ui, back, "Modules", false, false)))
                        .child(super::module_editor::render(shell, ui, &module));
                }
                shell.modules.editor = None;
            }
            if let Some(page) = module.theme.as_ref().and_then(|theme| theme["pages"].as_array())
                .and_then(|pages| pages.iter().find(|page| page["id"] == page_id)) {
                let back = id("module-page-back");
                if !ui.clicked(back) {
                    return col().w_full().gap(12.0)
                        .child(row().child(action_pill(ui, back, "Modules", false, false)))
                        .child(super::module_pages::settings(shell, ui, &module, page));
                }
            }
        }
        shell.modules.theme_page = None;
    }
    if !shell.modules.asked {
        shell.modules.asked = true;
        shell.backend.modules();
    }
    if !shell.modules.mono_asked {
        shell.modules.mono_asked = true;
        shell.backend.monochrome_status();
    }
    let add = id("mod-add");
    let zip_btn = id("mod-zip");
    let (field, _, submitted) = text_field(ui, id("mod-link"), &mut shell.modules.link, TextFieldOpts { placeholder: "Paste a module URL or .zip link", max_len: 300, icon: Some("link"), ..TextFieldOpts::default() });
    let ready = !shell.modules.link.trim().is_empty() && !shell.modules.adding;
    if (ui.clicked(add) || submitted) && ready {
        shell.modules.adding = true;
        shell.backend.module_add(shell.modules.link.trim().to_string());
        shell.modules.link.clear();
    }
    if ui.clicked(zip_btn) && !shell.modules.adding {
        shell.modules.adding = true;
        shell.backend.module_pick_file();
    }
    let label = if shell.modules.adding { "Adding..." } else { "Add" };
    let adder = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0).child(
        row()
            .gap(10.0)
            .child(div().grow(1.0).min_w(0.0).child(field))
            .child(action_pill(ui, add, label, false, ready))
            .child(action_pill(ui, zip_btn, "Import .zip", false, false).no_shrink()),
    );

    let mut page = col().w_full().child(page_title("Modules"))
        .child(section_title("Built-in"))
        .child(monochrome_card(shell, ui))
        .child(section_title("Custom modules"))
        .child(adder)
        .child(catalog(shell, ui));
    let modules = shell.modules.list.clone();
    if modules.is_empty() {
        return page.child(text("beta unstable", font(12.5, TEXT_TERTIARY).line_height(1.4)).margin(12.0, 0.0, 0.0, 8.0));
    }
    page = page.child(section_title("Added"));
    let mut group = card_group();
    for (i, m) in modules.iter().enumerate() {
        if i > 0 {
            group = group.child(row_divider());
        }
        group = group.child(module_row(shell, ui, m, i));
    }
    page.child(group)
}

fn catalog<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let open = id("module-catalog-open");
    let refresh = id("module-catalog-refresh");
    let state = &mut shell.modules;
    if ui.clicked(open) {
        state.catalog_open = !state.catalog_open;
    }
    if state.catalog_open && !state.catalog_loading && (state.catalog.is_none() || ui.clicked(refresh)) {
        state.catalog_loading = true;
        shell.backend.module_catalog();
    }
    let mut group = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0)
        .child(row().gap(8.0).wrap()
            .child(action_pill(ui, open, if state.catalog_open { "Close catalog" } else { "Browse catalog" }, false, true))
            .child_if(state.catalog_open && !state.catalog_loading, || action_pill(ui, refresh, "Refresh", false, false)));
    if state.catalog_open {
        group = group.child(text("Public module catalog", bold(15.0, TEXT)));
        if state.catalog_loading {
            group = group.child(text("Loading module catalog…", font(13.0, TEXT_SECONDARY)));
        } else {
            match state.catalog.as_ref() {
                Some(Ok(entries)) if !entries.is_empty() => {
                    for (index, entry) in entries.iter().enumerate() {
                        let add = id_at("module-catalog-add", index);
                        if !state.adding && ui.clicked(add) {
                            state.adding = true;
                            shell.backend.module_add(entry.url.clone());
                        }
                        let mut details = col().min_w(0.0).grow(1.0).gap(4.0)
                            .child(text_raw(entry.name.clone(), bold(14.0, TEXT)));
                        if let Some(author) = entry.author.as_ref().filter(|name| !name.is_empty()) {
                            details = details.child(text_raw(author.clone(), font(12.0, TEXT_TERTIARY)));
                        }
                        if !entry.description.is_empty() {
                            details = details.child(text_raw(entry.description.clone(), font(13.0, TEXT_SECONDARY)));
                        }
                        group = group.child(row_divider()).child(row().w_full().gap(10.0).align_center()
                            .child(details).child(action_pill(ui, add, if state.adding { "Adding..." } else { "Add" }, false, !state.adding)));
                    }
                }
                Some(Ok(_)) => group = group.child(text("The public catalog has no modules right now.", font(13.0, TEXT_SECONDARY))),
                Some(Err(error)) => group = group.child(text(crate::i18n::tr((error.clone()).into()), font(13.0, TEXT_SECONDARY))),
                None => {}
            }
        }
    }
    col().w_full().margin(12.0, 0.0, 0.0, 0.0).child(group)
}

fn module_row<'a>(shell: &mut Shell, ui: &mut Ui, m: &Module, i: usize) -> El<'a> {
    let me = id_at("mod-row", i);
    let toggle = id_at("mod-on", i);
    if ui.clicked(toggle) {
        let mut next = m.clone();
        next.enabled = !next.enabled;
        shell.backend.module_save(next);
    } else if ui.clicked(me) {
        shell.modules.open = if shell.modules.open.as_deref() == Some(m.id.as_str()) { None } else { Some(m.id.clone()) };
    }
    let lit = hover(ui, me);
    let letter: String = m.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let badge = row().size(40.0, 40.0).radius(12.0).center().no_shrink().bg(Color::WHITE).child(text(letter, bold(17.0, Color::BLACK)));
    let mut chips = row().gap(6.0);
    for (on, label) in [(m.plays_songs(), "Songs"), (m.has_lyrics(), "Lyrics"), (m.resources.iter().any(|r| r == "metadata"), "Song info"), (m.has_shader(), "Shader"), (m.theme.is_some(), "Theme")] {
        if on {
            chips = chips.child(row().px(8.0).py(2.0).radius(999.0).bg(Color::WHITE.with_alpha(0.1)).child(text(label, bold(11.0, TEXT_SECONDARY))));
        }
    }
    let head = row()
        .id(me)
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(14.0)
        .radius(20.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.04 * lit))
        .child(badge)
        .child(col().grow(1.0).min_w(0.0).gap(5.0).child(row().gap(8.0).align_center().child(text(m.name.clone(), bold(14.5, TEXT).lines(1))).child(text(format!("v{}", m.version), font(12.0, TEXT_TERTIARY)))).child(chips))
        .child(div().id(toggle).child(toggle_switch(ui, toggle, m.enabled)));
    let open = shell.modules.open.as_deref() == Some(m.id.as_str());
    if !open {
        return head;
    }
    let remove = id_at("mod-remove", i);
    if ui.clicked(remove) {
        shell.backend.module_remove(m.id.clone());
        shell.modules.open = None;
    }
    let mut details = col().w_full().gap(10.0).pad(0.0, 16.0, 14.0, 68.0);
    if !m.description.is_empty() {
        details = details.child(text(m.description.clone(), font(13.0, TEXT_SECONDARY).line_height(1.4)));
    }
    let who = m.author.clone().map(|a| format!("By {a} · {}", m.base)).unwrap_or_else(|| m.base.clone());
    details = details.child(text(crate::i18n::tr((who).into()), font(12.0, TEXT_TERTIARY).lines(1)));
    if m.enabled {
        if m.theme.is_some() {
            let edit = id_at("mod-layout-editor", i);
            if ui.clicked(edit) {
                shell.modules.editor = Some(super::module_editor::Editor::new(m));
                shell.modules.theme_page = Some((m.id.clone(), super::module_editor::PAGE.to_owned()));
            }
            details = details.child(row().child(action_pill(ui, edit, "Edit player layout", false, false)));
        }
        let pages = m.theme.as_ref().and_then(|theme| theme["pages"].as_array());
        for (index, page) in pages.into_iter().flatten().enumerate().filter(|(_, page)| page["inSettings"] == true) {
            let (Some(page_id), Some(title)) = (page["id"].as_str(), page["title"].as_str()) else { continue };
            let open_page = id_pair("mod-theme-page", i, index);
            if ui.clicked(open_page) {
                shell.modules.theme_page = Some((m.id.clone(), page_id.to_owned()));
            }
            details = details.child(row().child(action_pill(ui, open_page, title.to_owned(), false, false)));
        }
    }
    for (k, setting) in m.settings.iter().enumerate() {
        details = details.child(setting_row(shell, ui, m, setting, i, k));
    }
    details = details.child(row().child(action_pill(ui, remove, "Remove", true, false)));
    col().w_full().child(head).child(details)
}

// one of a module's options, a row of choices, a switch or a line to type in
pub(super) fn setting_row<'a>(shell: &mut Shell, ui: &mut Ui, m: &Module, s: &mochy_core::modules::Setting, i: usize, k: usize) -> El<'a> {
    let value = m.values.get(&s.key).cloned().unwrap_or_else(|| s.default.clone());
    let save = |shell: &mut Shell, v: String| {
        let mut next = m.clone();
        next.values.insert(s.key.clone(), v);
        shell.backend.module_save(next);
    };
    let title = text(s.label.clone(), bold(13.0, TEXT));
    match s.kind.as_str() {
        "select" => {
            let mut chips = row().gap(6.0).wrap();
            for (o, option) in s.options.iter().enumerate() {
                let me = id_pair("mod-opt", i * 64 + k, o);
                if ui.clicked(me) && *option != value {
                    save(shell, option.clone());
                }
                let on = *option == value;
                let lit = hover(ui, me);
                chips = chips.child(row().id(me).px(12.0).py(6.0).radius(999.0).bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit) }).child(text(option.clone(), bold(12.0, if on { Color::BLACK } else { TEXT }))));
            }
            col().gap(6.0).child(title).child(chips)
        }
        "toggle" => {
            let me = id_pair("mod-flag", i, k);
            let on = value == "true";
            if ui.clicked(me) {
                save(shell, (!on).to_string());
            }
            row().id(me).w_full().align_center().justify_between().child(title).child(toggle_switch(ui, me, on))
        }
        _ => {
            let key = (m.id.clone(), s.key.clone());
            let draft = shell.modules.drafts.entry(key.clone()).or_insert_with(|| value.clone());
            let (field, _, submitted) = text_field(ui, id_pair("mod-text", i, k), draft, TextFieldOpts { placeholder: "", max_len: 200, ..TextFieldOpts::default() });
            if submitted {
                let v = draft.clone();
                save(shell, v);
            }
            col().gap(6.0).child(title).child(field).child(row().gap(4.0).child(icon("check", 11.0, TEXT_TERTIARY)).child(text("Press return to save", font(11.5, TEXT_TERTIARY))))
        }
    }
}

fn monochrome_card<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let status = shell.modules.monochrome.clone();
    let enabled = status.as_ref().map_or(true, |s| s.enabled);
    let has_session = status.as_ref().is_some_and(|s| s.has_live_session);
    let has_custom_healthy = status.as_ref().is_some_and(|s| {
        s.servers.iter().any(|srv| !srv.built_in && srv.down_reason.is_none() && srv.rate_limit_remaining_s == 0)
    });
    let active_green = Color::rgba(0.20, 0.83, 0.60, 1.0);
    let warn_amber = Color::rgba(0.98, 0.75, 0.14, 1.0);
    let down_red = Color::rgba(0.97, 0.44, 0.44, 1.0);
    let muted_gray = Color::WHITE.with_alpha(0.35);

    let (indicator_color, indicator_label) = if !enabled {
        (muted_gray, "Off")
    } else if has_session || has_custom_healthy {
        (active_green, "Active")
    } else {
        (warn_amber, "Check needed")
    };

    let me = id("mono-row");
    let toggle = id("mono-on");
    if ui.clicked(toggle) {
        shell.backend.monochrome_set_enabled(!enabled);
    } else if ui.clicked(me) {
        shell.modules.mono_open = !shell.modules.mono_open;
    }
    let lit = hover(ui, me);
    let badge = row().size(40.0, 40.0).radius(12.0).center().no_shrink().bg(Color::WHITE).child(text("M", bold(17.0, Color::BLACK)));
    let active_pill = row().px(8.0).py(2.0).gap(5.0).radius(999.0).align_center()
        .bg(indicator_color.with_alpha(0.14))
        .child(div().size(6.0, 6.0).radius(999.0).no_shrink().bg(indicator_color))
        .child(text(indicator_label, bold(11.0, indicator_color)));
    let stream_q = status.as_ref().map(|s| s.stream_quality).unwrap_or_default();
    let dl_q = status.as_ref().map(|s| s.download_quality).unwrap_or_default();
    let q_chip = if stream_q == monochrome::Quality::Lossless { "FLAC" } else { stream_q.label() };
    let chips = row().gap(6.0).align_center()
        .child(active_pill)
        .child(row().px(8.0).py(2.0).radius(999.0).bg(Color::WHITE.with_alpha(0.1)).child(text(q_chip, bold(11.0, TEXT_SECONDARY))))
        .child(row().px(8.0).py(2.0).radius(999.0).bg(Color::WHITE.with_alpha(0.1)).child(text("Built-in", bold(11.0, TEXT_SECONDARY))));
    let head = row()
        .id(me)
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(14.0)
        .radius(20.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.04 * lit))
        .child(badge)
        .child(col().grow(1.0).min_w(0.0).gap(5.0)
            .child(row().gap(8.0).align_center()
                .child(text("Monochrome", bold(14.5, TEXT).lines(1)))
                .child(text("v3.0", font(12.0, TEXT_TERTIARY))))
            .child(chips))
        .child(div().id(toggle).child(toggle_switch(ui, toggle, enabled)));
    let mut group = card_group().child(head);
    if !shell.modules.mono_open {
        return group;
    }
    let mut details = col().w_full().gap(10.0).pad(0.0, 16.0, 14.0, 68.0)
        .child(text("Audio streaming and downloads, tried before YouTube Music. No account needed.", font(13.0, TEXT_SECONDARY).line_height(1.4)));
    let mut stream_chips = row().gap(6.0).wrap();
    for (idx, q) in monochrome::Quality::ALL.iter().enumerate() {
        let chip = id_at("mono-sq", idx);
        let on = *q == stream_q;
        if ui.clicked(chip) && !on {
            shell.backend.monochrome_set_stream_quality(*q);
        }
        let lit_q = hover(ui, chip);
        stream_chips = stream_chips.child(
            row().id(chip).px(12.0).py(6.0).radius(999.0)
                .bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit_q) })
                .child(text(q.label(), bold(12.0, if on { Color::BLACK } else { TEXT }))),
        );
    }
    let mut dl_chips = row().gap(6.0).wrap();
    for (idx, q) in monochrome::Quality::ALL.iter().enumerate() {
        let chip = id_at("mono-dq", idx);
        let on = *q == dl_q;
        if ui.clicked(chip) && !on {
            shell.backend.monochrome_set_download_quality(*q);
        }
        let lit_q = hover(ui, chip);
        dl_chips = dl_chips.child(
            row().id(chip).px(12.0).py(6.0).radius(999.0)
                .bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit_q) })
                .child(text(q.label(), bold(12.0, if on { Color::BLACK } else { TEXT }))),
        );
    }
    let stream_att = status.as_ref().map_or(monochrome::DEFAULT_STREAM_ATTEMPTS, |s| s.stream_attempts);
    let dl_att = status.as_ref().map_or(monochrome::DEFAULT_DOWNLOAD_ATTEMPTS, |s| s.download_attempts);
    let mut stream_att_chips = row().gap(6.0).wrap();
    for (idx, &n) in monochrome::ATTEMPT_PRESETS.iter().enumerate() {
        let chip = id_at("mono-sa", idx);
        let on = n == stream_att;
        if ui.clicked(chip) && !on {
            shell.backend.monochrome_set_stream_attempts(n);
        }
        let lit_q = hover(ui, chip);
        stream_att_chips = stream_att_chips.child(
            row().id(chip).px(11.0).py(5.0).radius(999.0)
                .bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit_q) })
                .child(text(format!("{n}"), bold(12.0, if on { Color::BLACK } else { TEXT }))),
        );
    }
    let mut dl_att_chips = row().gap(6.0).wrap();
    for (idx, &n) in monochrome::ATTEMPT_PRESETS.iter().enumerate() {
        let chip = id_at("mono-da", idx);
        let on = n == dl_att;
        if ui.clicked(chip) && !on {
            shell.backend.monochrome_set_download_attempts(n);
        }
        let lit_q = hover(ui, chip);
        dl_att_chips = dl_att_chips.child(
            row().id(chip).px(11.0).py(5.0).radius(999.0)
                .bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit_q) })
                .child(text(format!("{n}"), bold(12.0, if on { Color::BLACK } else { TEXT }))),
        );
    }
    details = details
        .child(col().gap(6.0).child(text("Streaming quality", bold(12.5, TEXT_SECONDARY))).child(stream_chips))
        .child(col().gap(6.0).child(text("Download quality", bold(12.5, TEXT_SECONDARY))).child(dl_chips))
        .child(col().gap(6.0).child(text("Streaming timeouts before fallback", bold(12.5, TEXT_SECONDARY))).child(stream_att_chips))
        .child(col().gap(6.0).child(text("Download timeouts before fallback", bold(12.5, TEXT_SECONDARY))).child(dl_att_chips));
    let servers = status.as_ref().map(|s| s.servers.clone()).unwrap_or_default();
    for (i, srv) in servers.iter().enumerate() {
        let kind = match srv.server.kind {
            monochrome::Kind::Conductor => "Conductor",
            monochrome::Kind::Streamer => "Streamer",
            monochrome::Kind::Relay => "Relay",
        };
        let (srv_dot, state_note) = if srv.rate_limit_remaining_s > 0 {
            (warn_amber, Some(format!("Busy · retry in {}s", srv.rate_limit_remaining_s)))
        } else if let Some(reason) = srv.down_reason.clone() {
            (down_red, Some(reason))
        } else if srv.built_in && !has_session {
            (warn_amber, None)
        } else {
            (active_green, None)
        };
        let mut info = col().grow(1.0).min_w(0.0).gap(2.0)
            .child(row().gap(6.0).align_center()
                .child(div().size(6.0, 6.0).radius(999.0).no_shrink().bg(srv_dot))
                .child(text_raw(srv.server.name.clone(), bold(13.0, TEXT).lines(1)))
                .child(text(kind, font(11.0, TEXT_TERTIARY))));
        if let Some(note) = state_note {
            info = info.child(text_raw(note, font(11.5, TEXT_TERTIARY).lines(1)));
        }
        let mut line = row().w_full().gap(8.0).align_center().child(info);
        if srv.built_in {
            line = line.child(text("Default", font(11.5, TEXT_TERTIARY)));
        } else {
            let rm = id_at("mono-rm", i);
            if ui.clicked(rm) {
                shell.backend.monochrome_remove_server(srv.server.url.clone());
            }
            line = line.child(action_pill(ui, rm, "Remove", false, false));
        }
        details = details.child(line);
    }
    let add = id("mono-add");
    let test = id("mono-test");
    let check = id("mono-check");
    let (field, _, submitted) = text_field(ui, id("mono-link"), &mut shell.modules.mono_link, TextFieldOpts { placeholder: "Add a Monochrome server or site URL", max_len: 300, icon: Some("link"), ..TextFieldOpts::default() });
    let ready = !shell.modules.mono_link.trim().is_empty() && !shell.modules.mono_busy;
    if (ui.clicked(add) || submitted) && ready {
        shell.modules.mono_busy = true;
        shell.backend.monochrome_add_server(shell.modules.mono_link.trim().to_string());
        shell.modules.mono_link.clear();
    }
    if ui.clicked(test) && !shell.modules.mono_busy {
        shell.modules.mono_busy = true;
        shell.backend.monochrome_test();
    }
    if ui.clicked(check) && !shell.modules.mono_busy {
        shell.modules.mono_busy = true;
        shell.backend.monochrome_check();
    }
    let (session_dot, session_label) = if has_session {
        (active_green, "Session active")
    } else {
        (warn_amber, "Check needed")
    };
    details = details
        .child(row().gap(8.0).align_center()
            .child(div().grow(1.0).min_w(0.0).child(field))
            .child(action_pill(ui, add, if shell.modules.mono_busy { "Adding..." } else { "Add" }, false, ready)))
        .child(row().gap(8.0).align_center().wrap()
            .child(action_pill(ui, test, if shell.modules.mono_busy { "Testing..." } else { "Test servers" }, false, !shell.modules.mono_busy))
            .child(action_pill(ui, check, "Quick check", false, !shell.modules.mono_busy))
            .child(row().gap(5.0).align_center()
                .child(div().size(6.0, 6.0).radius(999.0).no_shrink().bg(session_dot))
                .child(text(session_label, font(11.5, TEXT_TERTIARY)))));
    group = group.child(details);
    group
}
