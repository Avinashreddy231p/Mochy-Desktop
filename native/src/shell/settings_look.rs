// how the whole app looks and moves, the look that's on, covers, blur, motion and how hard the gpu works for it

use super::settings::{action_pill, card_group, light_badge, row_divider, section_title, slider_row, toggle_row, toggle_row_note};
use super::settings_modules::Page;
use super::settings_parts::{chip, flag_switch, group, head, line, pref_switch};
use super::settings_prefs::{blur_quality, pref_f32, set_pref, Category};
use super::Shell;
use crate::gfx::{BlurQuality, Color};
use crate::theme::{bold, font, SETTINGS_CARD, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, text, text_raw, El, Ui};
use crate::widgets::hover;
use mochy_core::modules::Shelf;
use serde_json::json;

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let look = look_card(shell, ui);
    let covers = covers(shell, ui, dirty);
    let s = &mut shell.settings;
    let hero = line("ap-hero", "home", "Turn the Home covers by themselves", "The big cover on Home moves on every few seconds.");
    let backdrop = line("ap-amb", "sparkles", "Colours behind pages", "The playing song's colours drift softly in the background.");
    let bars = line("ap-bars", "list", "Show scroll bars", "A thin bar down the side of pages that scroll.");
    let hero = flag_switch(&mut s.hero_auto_turn, ui, dirty, &hero);
    let backdrop = flag_switch(&mut s.animated_backgrounds, ui, dirty, &backdrop);
    let (bars, _) = pref_switch(s, ui, dirty, &bars, &["appearance", "scrollBars"], false);

    let blur = line("ap-blur", "expand", "Blur", "Frosted glass under the player bar and menus.");
    let soft = line("ap-eb", "lyrics", "Soft edges", "Lyrics and lists melt away at the edges instead of being cut.");
    let motion = line("ap-anim", "play", "Animations", "Pages slide, covers fly and buttons bounce.");
    let (blur, _) = pref_switch(s, ui, dirty, &blur, &["appearance", "blur"], true);
    let (soft, _) = pref_switch(s, ui, dirty, &soft, &["appearance", "elementBlur"], true);
    let (motion, _) = pref_switch(s, ui, dirty, &motion, &["appearance", "animations"], true);
    let quality = blur_quality_row(shell, ui, dirty);
    col()
        .w_full()
        .child(head(Category::Appearance))
        .child(look)
        .child(section_title("Interface style"))
        .child(ui_style_card(shell, ui, dirty))
        .child(section_title("Covers"))
        .child(covers)
        .child(section_title("Pages"))
        .child(group(vec![hero, backdrop, bars]))
        .child(section_title("Blur & motion"))
        .child(group(vec![motion, blur, quality, soft]))
        .child(section_title("Mini player & notch"))
        .child(mini_player_section(shell, ui, dirty))
        .child_opt((!crate::system::MOBILE).then(|| graphics(shell, ui, dirty)))
}

// the look that's on right now, and the way to the others
fn look_card<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let me = id("ap-looks");
    if ui.clicked(me) {
        shell.settings_ui.category = Category::Modules;
        shell.modules.go(Page::Shelf(Shelf::Looks));
    }
    shell.modules.ask_once(&shell.backend);
    let on = shell.modules.list.iter().find(|module| module.is_look() && module.enabled).cloned();
    let name = on.as_ref().map_or_else(|| "Mochy".to_string(), |module| module.name.clone());
    let logo = on.map(|module| super::module_parts::logo(shell, &module, 46.0, 0.26));
    row()
        .id(me)
        .w_full()
        .pad(16.0, 20.0, 16.0, 18.0)
        .gap(16.0)
        .align_center()
        .radius(26.0)
        .bg(SETTINGS_CARD.lerp(Color::WHITE, 0.04 * hover(ui, me)))
        .child_opt(logo)
        .child(col().grow(1.0).min_w(0.0).gap(3.0).child(text_raw(name, bold(16.0, *TEXT).lines(1))).child(text("The look all of Mochy wears. Click to try another.", font(12.5, *TEXT_SECONDARY).lines(1))))
        .child(icon("chevron", 15.0, *TEXT_SECONDARY))
}

fn ui_style_card<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let is_v21 = super::settings_prefs::ui_style_v21(&shell.settings);
    let mut pills = row().gap(6.0);
    for (idx, (key, label)) in [("bento", "Bento (classic)"), ("v21", "Mochy 2.1.0")].into_iter().enumerate() {
        let me = id_at("ap-uistyle", idx);
        let on = (key == "v21") == is_v21;
        if ui.clicked(me) && !on {
            set_pref(&mut shell.settings, &["appearance", "uiStyle"], json!(key));
            *dirty = true;
        }
        pills = pills.child(chip(ui, me, label, on));
    }
    let note = if is_v21 {
        "Enables v2.1.0 UI features (player flight, v2.1.0 artist/profile views) alongside your look."
    } else {
        "Keeps your custom Bento layouts, Stats, watch page, and dual-bar Downloads."
    };
    card_group().child(
        col()
            .w_full()
            .p(14.0)
            .gap(8.0)
            .child(text("UI features mode", bold(14.0, *TEXT)))
            .child(text(note, font(12.0, *TEXT_SECONDARY)).wrap())
            .child(pills),
    )
}

// how round covers are, with three of them to see it on
fn covers<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let round = pref_f32(&shell.settings, &["appearance", "coverRadius"], 14.0).clamp(0.0, 24.0);
    let (slider, changed) = slider_row(ui, id("ap-rad"), "Cover rounding", format!("{} px", round.round() as i32), round, 0.0, 24.0, 2.0);
    if let Some(v) = changed {
        set_pref(&mut shell.settings, &["appearance", "coverRadius"], json!(v));
        *dirty = true;
    }
    let scale = shell.settings_ui.window.1;
    let covers: Vec<String> = shell.library.snapshot().map(|snapshot| snapshot.liked_songs.iter().take(3).map(|song| song.thumbnail.clone()).collect()).unwrap_or_default();
    let shown = row().w_full().gap(12.0).px(14.0).pad(14.0, 14.0, 4.0, 14.0).children((0..3).map(|i| {
        let picture = covers.get(i).and_then(|url| shell.images.get(&shell.backend, url, 84.0, 84.0, scale));
        let tile = div().size(84.0, 84.0).no_shrink().radius(round).clip().bg(Color::WHITE.with_alpha(0.08));
        tile.child_opt(picture.map(|picture| crate::ui::image(picture).size(84.0, 84.0)))
    }).collect::<Vec<_>>());
    card_group().child_if(!covers.is_empty(), || shown).child(slider)
}

// three pills for how sharp blurs are, with a line under saying what the picked one costs
fn blur_quality_row<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let opts = [(BlurQuality::UltraLow, "ultraLow", "Ultra low"), (BlurQuality::Low, "low", "Low"), (BlurQuality::High, "high", "High")];
    let current = blur_quality(&shell.settings);
    let mut pills = row().gap(6.0);
    for (idx, (quality, value, label)) in opts.into_iter().enumerate() {
        let me = id_at("ap-bq", idx);
        if ui.clicked(me) && quality != current {
            set_pref(&mut shell.settings, &["appearance", "blurQuality"], json!(value));
            *dirty = true;
        }
        pills = pills.child(chip(ui, me, label, quality == current));
    }
    let note = match current {
        BlurQuality::UltraLow => "Lightest, for older computers",
        BlurQuality::Low => "Balanced look and speed",
        BlurQuality::High => "Smoothest, uses more of the GPU",
    };
    let copy = col().grow(1.0).min_w(0.0).gap(3.0).child(text("Blur quality", bold(14.0, *TEXT))).child(text(note, font(12.5, *TEXT_SECONDARY)));
    row().w_full().min_h(52.0).px(14.0).py(10.0).gap(13.0).child(light_badge("sparkles")).child(copy).child(pills)
}

fn mini_pill_row<'a>(
    ui: &mut Ui,
    shell: &mut Shell,
    dirty: &mut bool,
    row_key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    pref_key: &'static str,
    opts: &[(&'static str, &'static str)],
    current: &str,
) -> El<'a> {
    let mut pills = row().gap(5.0).scroll_x(id(row_key));
    for (idx, &(value, label)) in opts.iter().enumerate() {
        let me = crate::ui::sub(id(row_key), idx as u64 + 1);
        let on = value == current;
        if ui.clicked(me) && !on {
            set_pref(&mut shell.settings, &["appearance", pref_key], json!(value));
            *dirty = true;
        }
        pills = pills.child(action_pill(ui, me, label, false, on));
    }
    let copy = col()
        .w_full()
        .gap(2.0)
        .child(text(title, bold(14.0, *TEXT)))
        .child(text(subtitle, font(12.0, *TEXT_SECONDARY)));
    col().w_full().px(14.0).py(10.0).gap(7.0).child(copy).child(pills)
}

fn mini_player_section<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    use super::settings_prefs::{
        mini_click_through, mini_collapse_delay_id, mini_default_mode, mini_hide_taskbar,
        mini_hover_expand, mini_karaoke, mini_lyrics_size_id, mini_notch_content, mini_notch_ears,
        mini_notch_height_id, mini_notch_max_w_id, mini_notch_style, mini_opacity,
        mini_player_scale, mini_player_size, mini_show_on_launch, MINI_OPACITIES, MINI_PLAYER_SIZES,
    };

    let cur_size = mini_player_size(&shell.settings).to_string();
    let mut size_pills = row().gap(5.0).scroll_x(id("ap-mini-size-strip"));
    for (idx, &(value, label, _)) in MINI_PLAYER_SIZES.iter().enumerate() {
        let me = id_at("ap-mini-sz", idx);
        let on = value == cur_size;
        if ui.clicked(me) && !on {
            set_pref(&mut shell.settings, &["appearance", "miniPlayerSize"], json!(value));
            *dirty = true;
        }
        size_pills = size_pills.child(action_pill(ui, me, label, false, on));
    }
    let scale_pct = (mini_player_scale(&shell.settings) * 100.0).round() as u32;
    let r_size = col()
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(7.0)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(text("Size", bold(14.0, *TEXT)))
                .child(text(
                    crate::i18n::tr(format!("Scales the floating card and notch ({scale_pct}%)").into()),
                    font(12.0, *TEXT_SECONDARY),
                )),
        )
        .child(size_pills);

    let cur_op = mini_opacity(&shell.settings);
    let mut op_pills = row().gap(5.0).scroll_x(id("ap-mini-op-strip"));
    for (idx, &(label, val)) in MINI_OPACITIES.iter().enumerate() {
        let me = id_at("ap-mini-op", idx);
        let on = (cur_op - val).abs() < 0.03;
        if ui.clicked(me) && !on {
            set_pref(&mut shell.settings, &["appearance", "miniOpacity"], json!(val));
            *dirty = true;
        }
        op_pills = op_pills.child(action_pill(ui, me, label, false, on));
    }
    let r_opacity = col()
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(7.0)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(text("Opacity", bold(14.0, *TEXT)))
                .child(text("Makes the floating mini player and notch see-through", font(12.0, *TEXT_SECONDARY))),
        )
        .child(op_pills);

    let cur_style = mini_notch_style(&shell.settings).to_string();
    let r_style = mini_pill_row(
        ui, shell, dirty, "ap-mini-style", "Notch style",
        "Pitch black OLED, subtle album tint, or frosted glass", "miniNotchStyle",
        &[("black", "Pitch black"), ("tinted", "Album tinted"), ("glass", "Frosted glass")], &cur_style,
    );

    let ears = mini_notch_ears(&shell.settings);
    let cur_shape = if ears { "ears" } else { "pill" };
    let mut shape_pills = row().gap(5.0);
    for (idx, (val, label)) in [("ears", "Concave ears"), ("pill", "Floating pill")].into_iter().enumerate() {
        let me = id_at("ap-mini-shape", idx);
        let on = val == cur_shape;
        if ui.clicked(me) && !on {
            set_pref(&mut shell.settings, &["appearance", "miniNotchEars"], json!(val == "ears"));
            *dirty = true;
        }
        shape_pills = shape_pills.child(action_pill(ui, me, label, false, on));
    }
    let r_shape = col()
        .w_full().px(14.0).py(10.0).gap(7.0)
        .child(col().w_full().gap(2.0)
            .child(text("Notch shape", bold(14.0, *TEXT)))
            .child(text("Top-edge concave ears or a rounded floating pill", font(12.0, *TEXT_SECONDARY))))
        .child(shape_pills);

    let cur_content = mini_notch_content(&shell.settings).to_string();
    let r_content = mini_pill_row(
        ui, shell, dirty, "ap-mini-content", "Notch idle content",
        "What shows in the collapsed notch", "miniNotchContent",
        &[("lyric", "Active lyric"), ("title", "Song & artist"), ("both", "Both (flash title)")], &cur_content,
    );

    let cur_maxw = mini_notch_max_w_id(&shell.settings).to_string();
    let r_maxw = mini_pill_row(
        ui, shell, dirty, "ap-mini-maxw", "Notch max width",
        "How wide the collapsed notch can grow for long lines", "miniNotchMaxW",
        &[("compact", "360 px"), ("normal", "560 px"), ("wide", "780 px")], &cur_maxw,
    );

    let cur_h = mini_notch_height_id(&shell.settings).to_string();
    let r_height = mini_pill_row(
        ui, shell, dirty, "ap-mini-height", "Notch height",
        "Vertical height of the collapsed notch pill", "miniNotchHeight",
        &[("slim", "Slim (30px)"), ("normal", "Normal (38px)"), ("tall", "Tall (46px)"), ("xtall", "XL (54px)")], &cur_h,
    );

    let cur_delay = mini_collapse_delay_id(&shell.settings).to_string();
    let r_delay = mini_pill_row(
        ui, shell, dirty, "ap-mini-delay", "Collapse delay",
        "How long the notch waits after your cursor leaves", "miniCollapseDelay",
        &[("fast", "Fast (150ms)"), ("normal", "Normal (320ms)"), ("relaxed", "Relaxed (700ms)")], &cur_delay,
    );

    let cur_lsize = mini_lyrics_size_id(&shell.settings).to_string();
    let r_lsize = mini_pill_row(
        ui, shell, dirty, "ap-mini-lsize", "Lyrics size",
        "Font size of lyrics inside the expanded mini player", "miniLyricsSize",
        &[("xs", "XS"), ("sm", "Small"), ("normal", "Normal"), ("lg", "Large"), ("xl", "XL"), ("xxl", "2XL"), ("xxxl", "3XL")], &cur_lsize,
    );

    let cur_def = mini_default_mode(&shell.settings).to_string();
    let r_default = mini_pill_row(
        ui, shell, dirty, "ap-mini-def", "Default open mode",
        "Starting layout when opening the mini player", "miniDefaultMode",
        &[("lyrics", "Bento lyrics"), ("compact", "Compact cover"), ("notch", "Docked notch")], &cur_def,
    );

    let karaoke = mini_karaoke(&shell.settings);
    let hover_exp = mini_hover_expand(&shell.settings);
    let hide_tb = mini_hide_taskbar(&shell.settings);
    let ghost = mini_click_through(&shell.settings);
    let on_launch = mini_show_on_launch(&shell.settings);

    let (r_karaoke, f_karaoke) = toggle_row(ui, id("ap-mini-karaoke"), Some("lyrics"), "Karaoke fill", karaoke);
    let (r_hover, f_hover) = toggle_row(ui, id("ap-mini-hover"), Some("pointer"), "Hover auto-expand", hover_exp);
    let (r_tb, f_tb) = toggle_row(ui, id("ap-mini-tb"), Some("winMin"), "Hide from taskbar & Alt+Tab", hide_tb);
    let (r_ghost, f_ghost) = toggle_row(ui, id("ap-mini-ghost"), Some("lock"), "Click-through / Ghost (Ctrl+Alt+G)", ghost);
    let (r_launch, f_launch) = toggle_row(ui, id("ap-mini-launch"), Some("pip"), "Show on launch", on_launch);

    if f_karaoke { set_pref(&mut shell.settings, &["appearance", "miniKaraoke"], json!(!karaoke)); *dirty = true; }
    if f_hover { set_pref(&mut shell.settings, &["appearance", "miniHoverExpand"], json!(!hover_exp)); *dirty = true; }
    if f_tb { set_pref(&mut shell.settings, &["appearance", "miniHideTaskbar"], json!(!hide_tb)); *dirty = true; }
    if f_ghost { set_pref(&mut shell.settings, &["appearance", "miniClickThrough"], json!(!ghost)); *dirty = true; }
    if f_launch { set_pref(&mut shell.settings, &["appearance", "miniShowOnLaunch"], json!(!on_launch)); *dirty = true; }

    card_group()
        .child(r_size).child(row_divider())
        .child(r_lsize).child(row_divider())
        .child(r_opacity).child(row_divider())
        .child(r_style).child(row_divider())
        .child(r_shape).child(row_divider())
        .child(r_content).child(row_divider())
        .child(r_maxw).child(row_divider())
        .child(r_height).child(row_divider())
        .child(r_delay).child(row_divider())
        .child(r_default).child(row_divider())
        .child(r_karaoke).child(row_divider())
        .child(r_hover).child(row_divider())
        .child(r_tb).child(row_divider())
        .child(r_ghost).child(row_divider())
        .child(r_launch)
}

fn graphics<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let efficient = super::settings_prefs::efficient_rendering(&shell.settings);
    let (toggle, clicked) = toggle_row_note(ui, id("bh-efficient"), Some("sparkles"), "Reduce GPU usage",
        ("Lighter blurs and calmer motion. Scrolling stays just as smooth.", *TEXT_SECONDARY), efficient);
    if clicked {
        set_pref(&mut shell.settings, &["behavior", "efficientRendering"], json!(!efficient));
        *dirty = true;
    }
    let mut choices = row().w_full().wrap().gap(6.0);
    let mut choice = None;
    for (i, (key, name)) in shell.graphics.choices.iter().enumerate() {
        let me = id_at("gpu-choice", i);
        if ui.clicked(me) && *key != shell.graphics.selected {
            choice = Some(key.clone());
        }
        let label = if key.is_empty() { crate::i18n::tr_str("Automatic").to_owned() } else { name.clone() };
        choices = choices.child(chip(ui, me, label, *key == shell.graphics.selected));
    }
    if let Some(key) = choice {
        if let Err(e) = shell.graphics.select(key) {
            shell.toast(format!("Could not save GPU choice ({e})."));
        }
    }
    let selector = col().w_full().p(14.0).gap(8.0)
        .child(text(format!("GPU · {}", shell.graphics.active), bold(14.0, *TEXT)).wrap())
        .child(choices)
        .child(text(shell.graphics.note(), font(12.5, *TEXT_SECONDARY)).wrap());
    col().w_full().child(section_title("Performance")).child(card_group().child(toggle).child(row_divider()).child(selector))
}
