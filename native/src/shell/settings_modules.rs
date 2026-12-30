// the module manager in settings, what it remembers and which of its pages shows, like the phone's own manager in a desktop window



use super::module_parts::back;
use super::settings::{action_pill, card_group};

use super::Shell;

use crate::gfx::Color;

use crate::theme::{bold, font, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};

use crate::ui::{col, div, icon, id, id_at, row, sub, text, text_raw, El, Id, Ui};

use crate::widgets::{hover, text_field, toggle_switch, TextFieldOpts};

use mochy_core::modules::{CatalogEntry, Module, Shelf};

use mochy_core::monochrome;

use std::collections::HashMap;



// how long a page takes to settle in after it opens, and how far under its place it starts

const SETTLE: f32 = 0.26;

const RISE: f32 = 12.0;



#[derive(Clone, Debug, Default, PartialEq)]

pub(crate) enum Page {

    #[default]

    Hub,

    Shelf(Shelf),

    Module(String),

    Store,

}



#[derive(Default)]

pub(crate) struct ModulesUi {

    pub list: Vec<Module>,

    asked: bool,

    pub adding: bool,

    pub(super) link: String,

    page: Page,

    opened_at: Option<f32>,

    pub(super) sort: super::module_shelf::Sort,

    // the public list of modules, none until the store was opened once

    pub(super) catalog: Option<Result<Vec<CatalogEntry>, String>>,

    pub(super) catalog_loading: bool,

    // what's in each text field while it's typed, and whether it still has to be saved

    pub(super) drafts: HashMap<(String, String), super::module_options::Draft>,

    pub(super) theme_page: Option<(String, String)>,

    pub(super) editor: Option<super::module_editor::Editor>,

    // how the last check of each source went, and none while it's being asked

    checks: HashMap<String, Option<Result<String, String>>>,

    // the module about to be removed, since that can't be taken back

    pub(super) removing: Option<String>,

    // built-in monochrome lossless flac module state

    monochrome: Option<monochrome::StatusSnapshot>,

    mono_asked: bool,

    mono_open: bool,

    mono_busy: bool,

    mono_link: String,

}



impl ModulesUi {

    pub fn accept_catalog(&mut self, result: Result<Vec<CatalogEntry>, String>) {

        self.catalog_loading = false;

        self.catalog = Some(result);

    }



    pub fn accept_check(&mut self, id: String, result: Result<String, String>) {

        self.checks.insert(id, Some(result));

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



    pub(super) fn check(&self, module: &str) -> Option<Option<&Result<String, String>>> {

        self.checks.get(module).map(Option::as_ref)

    }



    pub(super) fn start_check(&mut self, module: &str) {

        self.checks.insert(module.to_string(), None);

    }



    // an answer about the old address or password says nothing about the new one

    pub(super) fn forget_check(&mut self, module: &str) {

        self.checks.remove(module);

    }

    // the list is read the first time a page wants it
    pub(super) fn ask_once(&mut self, backend: &crate::backend::Backend) {
        if !std::mem::replace(&mut self.asked, true) {
            backend.modules();
        }
    }

    pub(crate) fn go(&mut self, page: Page) {

        self.page = page;

        self.opened_at = None;

        self.removing = None;

        self.theme_page = None;

        self.editor = None;

    }



    // a shelf, the store or a module by its id, and anything else is one of the pages the theme that's on brings

    pub(super) fn open_at(&mut self, place: &str, theme: Option<&str>) {

        match place {

            "sources" => self.go(Page::Shelf(Shelf::Sources)),

            "looks" => self.go(Page::Shelf(Shelf::Looks)),

            "store" => self.go(Page::Store),

            module if module.contains('.') => self.go(Page::Module(module.to_string())),

            page => self.theme_page = theme.map(|module| (module.to_string(), page.to_string())),

        }

    }



    pub(super) fn find(&self, id: &str) -> Option<Module> {

        self.list.iter().find(|module| module.id == id).cloned()

    }



    // every page keeps its own place while you go in and out of it

    pub(super) fn scroll_id(&self, base: Id) -> Id {

        if let Some((module, page)) = &self.theme_page {

            return sub(id(module), id(page));

        }

        match &self.page {

            Page::Hub => base,

            Page::Shelf(shelf) => sub(base, 1 + *shelf as u64),

            Page::Store => sub(base, 9),

            Page::Module(module) => sub(base, id(module)),

        }

    }

}



pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    shell.modules.ask_once(&shell.backend);
    if !shell.modules.mono_asked {
        shell.modules.mono_asked = true;
        shell.backend.monochrome_status();
    }
    if let Some(page) = theme_page(shell, ui) {

        return page;

    }

    // a module that's gone takes its page with it, once the list has arrived

    if matches!(&shell.modules.page, Page::Module(id) if !shell.modules.list.is_empty() && shell.modules.find(id).is_none()) {

        shell.modules.go(Page::Hub);

    }

    let page = match shell.modules.page.clone() {

        Page::Hub => super::module_hub::render(shell, ui),

        Page::Shelf(shelf) => super::module_shelf::render(shell, ui, shelf),

        Page::Store => super::module_store_page::render(shell, ui),

        Page::Module(id) => match shell.modules.find(&id) {

            Some(module) => super::module_details::render(shell, ui, &module),

            None => col(),

        },

    };

    settle_in(shell, ui, page)

}



// a page a theme from the phone brings, or the editor that moves the player's parts around

fn theme_page<'a>(shell: &mut Shell, ui: &mut Ui) -> Option<El<'a>> {

    let (module_id, page_id) = shell.modules.theme_page.clone()?;

    let leave = id("module-page-back");

    let module = shell.modules.find(&module_id).filter(|module| module.enabled && !ui.clicked(leave));

    let body = module.and_then(|module| {

        if page_id == super::module_editor::PAGE {

            return Some(super::module_editor::render(shell, ui, &module));

        }

        let page = module.theme.as_ref()?["pages"].as_array()?.iter().find(|page| page["id"] == page_id)?;

        Some(super::module_pages::settings(shell, ui, &module, page))

    });

    if body.is_none() {

        shell.modules.theme_page = None;

        shell.modules.editor = None;

    }

    Some(col().w_full().gap(16.0).child(back(ui, leave)).child(body?))

}



fn settle_in<'a>(shell: &mut Shell, ui: &mut Ui, page: El<'a>) -> El<'a> {

    let opened = *shell.modules.opened_at.get_or_insert(ui.time());

    let on = super::settings_prefs::animations_enabled(&shell.settings);

    let through = if on { ((ui.time() - opened) / SETTLE).clamp(0.0, 1.0) } else { 1.0 };

    if through >= 1.0 {

        return page;

    }

    ui.keep_moving();

    let left = (1.0 - through).powi(3);

    page.opacity(1.0 - left).offset(0.0, RISE * left)

}


pub(super) fn monochrome_card<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {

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

        .child(row().px(8.0).py(2.0).radius(999.0).bg(Color::WHITE.with_alpha(0.1)).child(text(q_chip, bold(11.0, *TEXT_SECONDARY))))

        .child(row().px(8.0).py(2.0).radius(999.0).bg(Color::WHITE.with_alpha(0.1)).child(text("Built-in", bold(11.0, *TEXT_SECONDARY))));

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

                .child(text("Monochrome", bold(14.5, *TEXT).lines(1)))

                .child(text("v3.0", font(12.0, *TEXT_TERTIARY))))

            .child(chips))

        .child(div().id(toggle).child(toggle_switch(ui, toggle, enabled)));

    let mut group = card_group().child(head);

    if !shell.modules.mono_open {

        return group;

    }

    let mut details = col().w_full().gap(10.0).pad(0.0, 16.0, 14.0, 68.0)

        .child(text("Audio streaming and downloads, tried before YouTube Music. No account needed.", font(13.0, *TEXT_SECONDARY).line_height(1.4)));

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

                .child(text(q.label(), bold(12.0, if on { Color::BLACK } else { *TEXT }))),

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

                .child(text(q.label(), bold(12.0, if on { Color::BLACK } else { *TEXT }))),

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

                .child(text(format!("{n}"), bold(12.0, if on { Color::BLACK } else { *TEXT }))),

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

                .child(text(format!("{n}"), bold(12.0, if on { Color::BLACK } else { *TEXT }))),

        );

    }

    details = details

        .child(col().gap(6.0).child(text("Streaming quality", bold(12.5, *TEXT_SECONDARY))).child(stream_chips))

        .child(col().gap(6.0).child(text("Download quality", bold(12.5, *TEXT_SECONDARY))).child(dl_chips))

        .child(col().gap(6.0).child(text("Streaming timeouts before fallback", bold(12.5, *TEXT_SECONDARY))).child(stream_att_chips))

        .child(col().gap(6.0).child(text("Download timeouts before fallback", bold(12.5, *TEXT_SECONDARY))).child(dl_att_chips));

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

                .child(text_raw(srv.server.name.clone(), bold(13.0, *TEXT).lines(1)))

                .child(text(kind, font(11.0, *TEXT_TERTIARY))));

        if let Some(note) = state_note {

            info = info.child(text_raw(note, font(11.5, *TEXT_TERTIARY).lines(1)));

        }

        let mut line = row().w_full().gap(8.0).align_center().child(info);

        if srv.built_in {

            line = line.child(text("Default", font(11.5, *TEXT_TERTIARY)));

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

                .child(text(session_label, font(11.5, *TEXT_TERTIARY)))));

    group = group.child(details);

    group

}

