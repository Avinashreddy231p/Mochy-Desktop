// always-on-top floating bento-grid mini player window over windows

use super::settings_prefs::animations_enabled;
use super::{cover_fade, lyrics, LyricsState, Shell};
use crate::gfx::{Align, Color, Rect, Scene, TextSystem};
use crate::theme::{bold, font, ACCENT, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{col, div, icon, id, id_at, image, row, text_raw, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover};
use std::time::Duration;

pub const LYRICS_W: f32 = 596.0;
pub const LYRICS_H: f32 = 316.0;
pub const LYRICS_MIN_W: f32 = 508.0;
pub const LYRICS_MIN_H: f32 = 264.0;

pub const COMPACT_W: f32 = 248.0;
pub const COMPACT_H: f32 = 304.0;
pub const COMPACT_MIN_W: f32 = 204.0;
pub const COMPACT_MIN_H: f32 = 248.0;

pub const NOTCH_W: f32 = 312.0;
pub const NOTCH_MIN_W: f32 = 220.0;
pub const NOTCH_H: f32 = 38.0;
pub const EAR_R: f32 = 12.0;

const LYRIC_SLIDE_SECS: f32 = 0.28;
const Q_ROW_H: f32 = 40.0;

// deterministic, unit-tested Dynamic Island notch hover & spring state machine
#[derive(Clone, Debug)]
pub struct NotchState {
    pub docked: bool,
    pub expanded: bool,
    pub leave_at: Option<std::time::Instant>,
    pub morph: f32,
    pub morph_vel: f32,
    pub notch_w: f32,
}

impl Default for NotchState {
    fn default() -> Self {
        Self {
            docked: false,
            expanded: false,
            leave_at: None,
            morph: 1.0,
            morph_vel: 0.0,
            notch_w: NOTCH_W + EAR_R * 2.0,
        }
    }
}

impl NotchState {
    pub fn on_pointer_inside(&mut self, hover_expand: bool) -> bool {
        self.leave_at = None;
        if self.docked && hover_expand && !self.expanded {
            self.expanded = true;
            return true;
        }
        false
    }

    pub fn on_pointer_outside(&mut self, now: std::time::Instant, pointer_held_busy: bool) {
        if self.docked && self.expanded && !pointer_held_busy {
            self.leave_at.get_or_insert(now);
        }
    }

    // checks collapse timer against the REAL cursor state (guards against spurious Windows CursorLeft on resize/track-change)
    pub fn tick_collapse(
        &mut self,
        now: std::time::Instant,
        delay: Duration,
        hover_expand: bool,
        real_cursor_inside: Option<bool>,
        pointer_held_busy: bool,
    ) -> bool {
        if !self.docked {
            return false;
        }
        if real_cursor_inside == Some(true) {
            return self.on_pointer_inside(hover_expand);
        }
        if pointer_held_busy {
            self.leave_at = None;
            return false;
        }
        // guarantee collapse timer starts even if Windows swallowed the CursorLeft event
        if self.expanded && real_cursor_inside == Some(false) {
            self.leave_at.get_or_insert(now);
        }
        if self.expanded && self.leave_at.is_some_and(|at| now.saturating_duration_since(at) >= delay) {
            self.expanded = false;
            self.leave_at = None;
            return true;
        }
        false
    }

    // unconditionally stable sub-stepped spring integration (safe even after GC/network/track-change stalls)
    pub fn step_spring(&mut self, dt_raw: f32, desired_nw: f32) -> bool {
        if !self.docked {
            self.morph = 1.0;
            self.morph_vel = 0.0;
            return false;
        }
        // update collapsed notch width with a deadband so track/lyric changes never thrash OS resizes
        if !self.expanded && (desired_nw - self.notch_w).abs() > 10.0 {
            self.notch_w = desired_nw;
        }
        let target = if self.expanded { 1.0 } else { 0.0 };
        let dt_total = if dt_raw.is_finite() { dt_raw.clamp(0.0, 0.1) } else { 0.016 };
        let sub_steps = ((dt_total / 0.008).ceil() as usize).clamp(1, 12);
        let h = dt_total / sub_steps as f32;
        let stiffness = 280.0;
        let damping = 26.0;
        for _ in 0..sub_steps {
            let force = stiffness * (target - self.morph) - damping * self.morph_vel;
            self.morph_vel += force * h;
            self.morph += self.morph_vel * h;
            if !self.morph.is_finite() || !self.morph_vel.is_finite() {
                self.morph = target;
                self.morph_vel = 0.0;
                break;
            }
        }
        self.morph = self.morph.clamp(-0.02, 1.04);
        if (target - self.morph).abs() < 0.012 && self.morph_vel.abs() < 0.04 {
            self.morph = target;
            self.morph_vel = 0.0;
            false
        } else {
            true
        }
    }
}

// interactive click-to-cycle stat tile state for the mini player bento cards
#[derive(Clone, Copy, Default)]
pub struct MiniStatsState {
    pub show_score: bool,
    pub show_time: bool,
    pub show_size: bool,
    pub show_add_menu: bool,
    pub show_src_menu: bool,
    pub scroll_queue_to_now: bool,
}

// smooth drag-and-drop reordering state for the mini player queue
#[derive(Clone, Default)]
pub struct QueueDrag {
    pub dragging: Option<usize>,
    pub start_y: f32,
    pub cur_y: f32,
    pub target: Option<usize>,
}

// persisted mini player preferences stored in <base_dir>/mini_player.json
#[derive(Clone, Debug)]
pub struct MiniPrefs {
    pub mode: MiniMode,
    pub pinned: bool,
    pub docked_notch: bool,
    pub notch_x_frac: f64,
    pub floating_x: Option<i32>,
    pub floating_y: Option<i32>,
    pub floating_w: Option<f32>,
    pub floating_h: Option<f32>,
}

impl Default for MiniPrefs {
    fn default() -> Self {
        Self {
            mode: MiniMode::Lyrics,
            pinned: true,
            docked_notch: false,
            notch_x_frac: 0.5,
            floating_x: None,
            floating_y: None,
            floating_w: None,
            floating_h: None,
        }
    }
}

impl MiniPrefs {
    fn path() -> std::path::PathBuf {
        mochy_core::profiles::base_dir().join("mini_player.json")
    }

    pub fn load() -> Self {
        let Ok(raw) = std::fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Self::default();
        };
        let mode = match v.get("mode").and_then(|x| x.as_str()) {
            Some("compact") => MiniMode::Compact,
            _ => MiniMode::Lyrics,
        };
        Self {
            mode,
            pinned: v.get("pinned").and_then(|x| x.as_bool()).unwrap_or(true),
            docked_notch: v.get("docked_notch").and_then(|x| x.as_bool()).unwrap_or(false),
            notch_x_frac: v.get("notch_x_frac").and_then(|x| x.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0),
            floating_x: v.get("floating_x").and_then(|x| x.as_i64()).map(|n| n as i32),
            floating_y: v.get("floating_y").and_then(|x| x.as_i64()).map(|n| n as i32),
            floating_w: v.get("floating_w").and_then(|x| x.as_f64()).map(|n| n as f32),
            floating_h: v.get("floating_h").and_then(|x| x.as_f64()).map(|n| n as f32),
        }
    }

    pub fn save(&self) {
        let mode_str = match self.mode {
            MiniMode::Lyrics => "lyrics",
            MiniMode::Compact => "compact",
        };
        let json = serde_json::json!({
            "mode": mode_str,
            "pinned": self.pinned,
            "docked_notch": self.docked_notch,
            "notch_x_frac": self.notch_x_frac.clamp(0.0, 1.0),
            "floating_x": self.floating_x,
            "floating_y": self.floating_y,
            "floating_w": self.floating_w,
            "floating_h": self.floating_h,
        });
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, json.to_string());
    }
}

// estimates rendered pixel width for Latin, Indic (Telugu/Hindi/etc.), CJK, and wide Unicode scripts
fn estimate_lyric_px(text: &str, font_size: f32) -> f32 {
    let mut ems = 0.0f32;
    for ch in text.chars() {
        ems += match ch {
            ' ' => 0.34,
            'i' | 'l' | 'I' | '!' | '.' | ',' | '\'' | ':' | ';' | '|' => 0.36,
            'm' | 'w' | 'M' | 'W' => 0.88,
            c if c.is_ascii_uppercase() => 0.72,
            c if c.is_ascii() => 0.56,
            // Telugu, Devanagari, Tamil, Kannada, Malayalam, Bengali, Gurmukhi, Gujarati, Oriya
            '\u{0900}'..='\u{0D7F}' => 0.92,
            // CJK & Hangul
            '\u{3000}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' => 1.05,
            _ => 0.78,
        };
    }
    ems * font_size
}

fn notch_font_size(text: &str) -> f32 {
    let w = estimate_lyric_px(text, 12.5);
    if w > 480.0 {
        11.0
    } else if w > 380.0 {
        11.8
    } else {
        12.5
    }
}

// computes the ideal collapsed notch width (including the outer concave ears when enabled) from the active lyric line
pub fn desired_notch_width(shell: &Shell) -> f32 {
    let ears = notch_ears(shell);
    let max_w = super::settings_prefs::mini_notch_max_w(&shell.settings);
    let content = super::settings_prefs::mini_notch_content(&shell.settings);
    let text = if content == "title" {
        match &shell.current {
            Some(s) => {
                let artists = s.artist_names();
                if artists.is_empty() { s.title.clone() } else { format!("{} — {artists}", s.title) }
            }
            None => "Nothing playing".to_string(),
        }
    } else {
        lyrics::sung_text(&shell.lyrics, shell.position())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| match &shell.current {
                Some(s) => {
                    let artists = s.artist_names();
                    if artists.is_empty() {
                        s.title.clone()
                    } else {
                        format!("{} — {artists}", s.title)
                    }
                }
                None => "Nothing playing".to_string(),
            })
    };
    let font_sz = notch_font_size(&text);
    // cover (22) + eq (20) + horizontal padding (24) + gaps (20) + generous safety margin (32)
    let body_w = (estimate_lyric_px(&text, font_sz) + 118.0).clamp(NOTCH_MIN_W, max_w);
    if ears { body_w + EAR_R * 2.0 } else { body_w }
}

#[derive(Clone, Default)]
pub struct LyricMotion {
    pub active_idx: Option<usize>,
    pub prev_text: String,
    pub changed_at: f32,
    pub last_song_id: String,
    pub song_changed_at: f32,
}

impl LyricMotion {
    pub fn update(&mut self, idx: Option<usize>, current_text: &str, time: f32) -> (f32, Option<String>) {
        if self.active_idx != idx {
            if self.active_idx.is_some() && !current_text.is_empty() {
                self.prev_text = self.last_text_cache(current_text);
                self.changed_at = time;
            }
            self.active_idx = idx;
        }
        let t = ((time - self.changed_at) / LYRIC_SLIDE_SECS).clamp(0.0, 1.0);
        // smooth ease-out cubic
        let eased = 1.0 - (1.0 - t).powi(3);
        let prev = if eased < 0.99 && !self.prev_text.is_empty() {
            Some(self.prev_text.clone())
        } else {
            None
        };
        (eased, prev)
    }

    fn last_text_cache(&self, fallback: &str) -> String {
        if self.prev_text.is_empty() {
            fallback.to_string()
        } else {
            self.prev_text.clone()
        }
    }
}

pub const TOP_BAR_H: f32 = 34.0;
const PAD: f32 = 8.0;
const GAP: f32 = 8.0;
pub const WIN_RADIUS: f32 = 14.0;
const TILE_RADIUS: f32 = 12.0;

const BASE_BG: Color = Color::rgba(14.0 / 255.0, 14.0 / 255.0, 18.0 / 255.0, 0.96);
const BAR_BG: Color = Color::rgba(18.0 / 255.0, 18.0 / 255.0, 22.0 / 255.0, 0.72);
const TILE_BG: Color = Color::rgba(255.0 / 255.0, 255.0 / 255.0, 255.0 / 255.0, 0.055);
const TILE_STROKE: Color = Color::rgba(255.0 / 255.0, 255.0 / 255.0, 255.0 / 255.0, 0.095);
const CHIP_BG: Color = Color::rgba(0.0, 0.0, 0.0, 0.56);
const CLOSE_RED: Color = Color::hex(0xe5484d);

pub fn size_scale(shell: &Shell) -> f32 {
    super::settings_prefs::mini_player_scale(&shell.settings)
}

pub fn opacity(shell: &Shell) -> f32 {
    super::settings_prefs::mini_opacity(&shell.settings)
}

pub fn notch_ears(shell: &Shell) -> bool {
    super::settings_prefs::mini_notch_ears(&shell.settings)
}

pub fn notch_height(shell: &Shell) -> f32 {
    super::settings_prefs::mini_notch_height(&shell.settings)
}

pub fn hover_expand(shell: &Shell) -> bool {
    super::settings_prefs::mini_hover_expand(&shell.settings)
}

pub fn collapse_delay(shell: &Shell) -> Duration {
    Duration::from_millis(super::settings_prefs::mini_collapse_delay_ms(&shell.settings))
}

pub fn hide_taskbar(shell: &Shell) -> bool {
    super::settings_prefs::mini_hide_taskbar(&shell.settings)
}

pub fn click_through(shell: &Shell) -> bool {
    super::settings_prefs::mini_click_through(&shell.settings)
}

pub fn show_on_launch(shell: &Shell) -> bool {
    super::settings_prefs::mini_show_on_launch(&shell.settings)
}

pub fn default_open_mode(shell: &Shell) -> (MiniMode, bool) {
    match super::settings_prefs::mini_default_mode(&shell.settings) {
        "compact" => (MiniMode::Compact, false),
        "notch" => (MiniMode::Lyrics, true),
        _ => (MiniMode::Lyrics, false),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MiniMode {
    #[default]
    Lyrics,
    Compact,
}

impl MiniMode {
    pub fn size(self) -> (f32, f32) {
        match self {
            MiniMode::Lyrics => (LYRICS_W, LYRICS_H),
            MiniMode::Compact => (COMPACT_W, COMPACT_H),
        }
    }

    pub fn min_size(self) -> (f32, f32) {
        match self {
            MiniMode::Lyrics => (LYRICS_MIN_W, LYRICS_MIN_H),
            MiniMode::Compact => (COMPACT_MIN_W, COMPACT_MIN_H),
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            MiniMode::Lyrics => MiniMode::Compact,
            MiniMode::Compact => MiniMode::Lyrics,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MiniAction {
    #[default]
    None,
    Close,
    ExpandToMain,
    OpenNowPlaying,
    OpenDetails,
    ToggleMode,
    SetPanel(bool),
    ToggleStatScore,
    ToggleStatTime,
    ToggleStatSize,
    ToggleAddMenu,
    CloseAddMenu,
    ToggleSrcMenu,
    CloseSrcMenu,
    TogglePin,
    ToggleNotch,
}

// returns true when the pointer sits on the draggable top header bar (outside its icon buttons)
pub fn is_drag_area(ui: &Ui, x: f32, y: f32) -> bool {
    let buttons = [
        id("mini-expand"),
        id("mini-now-playing"),
        id("mini-pin"),
        id("mini-notch"),
        id("mini-close"),
    ];
    y < TOP_BAR_H && !ui.over_any_of(x, y, &buttons)
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    shell: &mut Shell,
    ui: &mut Ui,
    scene: &mut Scene,
    text_system: &mut TextSystem,
    mode: MiniMode,
    show_queue: bool,
    pinned: bool,
    docked_notch: bool,
    morph: f32,
    lyric_motion: &mut LyricMotion,
    q_drag: &mut QueueDrag,
    stats_state: MiniStatsState,
    time: f32,
) -> MiniAction {
    let (w, h) = (scene.width(), scene.height());
    let scale = scene.scale();
    let anim = animations_enabled(&shell.settings);

    let m = if docked_notch { morph.clamp(0.0, 1.0) } else { 1.0 };
    let notch_alpha = if docked_notch { (1.0 - m / 0.28).clamp(0.0, 1.0) } else { 0.0 };
    let bento_alpha = if docked_notch { ((m - 0.20) / 0.65).clamp(0.0, 1.0) } else { 1.0 };

    // handle interactions once the bento controls are visible enough to click
    let action = if !docked_notch || m > 0.35 {
        handle_clicks(shell, ui, q_drag, time)
    } else {
        MiniAction::None
    };

    let song = shell.current.clone();
    let url = song.as_ref().map(|s| shell.backend.downloads.song_cover(s)).unwrap_or_default();
    let soft_bg = shell.images.soft(&shell.backend, &url);

    // morph radius & background smoothly between the configured notch style and dark ambient bento card
    let ears = docked_notch && notch_ears(shell);
    let notch_style = super::settings_prefs::mini_notch_style(&shell.settings);
    let accent = super::module_theme::accent(shell, &url);
    let notch_base = match notch_style {
        "tinted" => Color::hex(0x09090d).lerp(accent.with_alpha(1.0), 0.22),
        "glass" => Color::rgba(18.0 / 255.0, 18.0 / 255.0, 24.0 / 255.0, 0.90),
        _ => Color::BLACK,
    };
    let card_r = if docked_notch { 16.0 + (WIN_RADIUS - 16.0) * m } else { WIN_RADIUS };
    let card_bg = if docked_notch {
        notch_base.lerp(Color::hex(0x09090c), m)
    } else {
        BASE_BG
    };

    let ear_pad = if ears { EAR_R } else { 0.0 };
    let inner_w = (w - ear_pad * 2.0).max(80.0);

    let mut card = div()
        .absolute(Some(0.0), Some(ear_pad), Some(0.0), Some(ear_pad))
        .radius(card_r)
        .bg(card_bg)
        .stroke(1.0, Color::WHITE.with_alpha(0.10 + 0.03 * m))
        .clip();

    if ears {
        // flatten top corners so the island hugs the top edge of the monitor
        card = card.child(
            div()
                .absolute(Some(0.0), Some(0.0), None, Some(0.0))
                .h(card_r)
                .bg(card_bg),
        );
    }

    if notch_style == "glass" && notch_alpha > 0.01 && m < 0.35 {
        if let Some(bg_img) = soft_bg {
            card = card.child(
                image(bg_img)
                    .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .opacity(0.30 * notch_alpha),
            );
        }
    }

    if bento_alpha > 0.01 {
        if let Some(bg_img) = soft_bg {
            card = card.child(
                image(bg_img)
                    .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .opacity((if docked_notch { 0.24 } else { 0.32 }) * bento_alpha),
            );
            card = card.child(
                div()
                    .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .bg(Color::rgba(10.0 / 255.0, 10.0 / 255.0, 14.0 / 255.0, 0.56 * bento_alpha)),
            );
        }

        let top_bar = top_bar(ui, pinned, docked_notch);
        let body_h = (h - TOP_BAR_H).max(120.0);
        let body = match mode {
            MiniMode::Lyrics => lyrics_bento(shell, ui, inner_w, body_h, &url, scale, anim, show_queue, lyric_motion, q_drag, stats_state, time),
            MiniMode::Compact => compact_bento(shell, ui, inner_w, body_h, &url, scale, anim),
        };
        let content_offset_y = if docked_notch { -8.0 * (1.0 - bento_alpha) } else { 0.0 };
        card = card.child(
            col()
                .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .offset(0.0, content_offset_y)
                .opacity(bento_alpha)
                .child(top_bar)
                .child(body),
        );
    }

    if notch_alpha > 0.01 {
        let notch_layer = draw_notch_content(shell, ui, scale, anim, lyric_motion, time)
            .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .opacity(notch_alpha);
        card = card.child(notch_layer);
    }

    let mut root = div().size(w, h).child(card);
    if ears {
        // concave outer ears so the notch melts smoothly into the monitor's top bezel
        root = root
            .child(
                div()
                    .absolute(Some(0.0), None, None, Some(0.0))
                    .size(EAR_R, EAR_R)
                    .child(icon("notchEarLeft", EAR_R, card_bg)),
            )
            .child(
                div()
                    .absolute(Some(0.0), Some(0.0), None, None)
                    .size(EAR_R, EAR_R)
                    .child(icon("notchEarRight", EAR_R, card_bg)),
            );
    }

    ui.render(scene, text_system, root, Rect::new(0.0, 0.0, w, h));

    action
}

fn draw_notch_content<'a>(
    shell: &mut Shell,
    ui: &mut Ui,
    scale: f32,
    anim: bool,
    lyric_motion: &mut LyricMotion,
    time: f32,
) -> El<'a> {
    let song = shell.current.clone();
    let url = song.as_ref().map(|s| shell.backend.downloads.song_cover(s)).unwrap_or_default();
    let cover = cover_fade::cover(ui, id("mini-notch-cover"), &url, anim, |u| {
        shell.images.get(&shell.backend, u, 24.0, 24.0, scale)
    });
    let art = cover.stack(
        22.0,
        22.0,
        6.0,
        row()
            .radius(6.0)
            .center()
            .bg(Color::rgba(255.0 / 255.0, 255.0 / 255.0, 255.0 / 255.0, 0.08))
            .child(icon("music", 11.0, *TEXT_SECONDARY)),
    );

    let fallback = match &song {
        Some(s) => {
            let artists = s.artist_names();
            if artists.is_empty() {
                s.title.clone()
            } else {
                format!("{} — {artists}", s.title)
            }
        }
        None => crate::i18n::tr_str("Nothing playing").to_string(),
    };

    // track song changes for "both" idle mode (briefly flashes Title — Artist for 2.5s)
    let cur_song_id = song.as_ref().map(|s| s.id.as_str()).unwrap_or("");
    if lyric_motion.last_song_id != cur_song_id {
        lyric_motion.last_song_id = cur_song_id.to_string();
        lyric_motion.song_changed_at = time;
    }
    let content_mode = super::settings_prefs::mini_notch_content(&shell.settings);
    let karaoke_on = super::settings_prefs::mini_karaoke(&shell.settings);
    let force_title = content_mode == "title" || (content_mode == "both" && (time - lyric_motion.song_changed_at) < 2.5);

    let active_idx = lyrics::sung_line(&shell.lyrics, shell.position());
    let (lyric_el, current_text) = if force_title {
        (
            text_raw(fallback.clone(), bold(12.5, Color::WHITE).lines(1).align(Align::Center)),
            fallback,
        )
    } else {
        match &shell.lyrics {
            LyricsState::Found(found) if found.is_synced => {
                let vis: Vec<&mochy_core::lyrics::models::LyricLine> = found
                    .lines
                    .iter()
                    .filter(|l| !l.text.trim().is_empty())
                    .collect();
                if let Some(i) = active_idx.filter(|&i| i < vis.len()) {
                    let line = vis[i];
                    let next_t = vis.get(i + 1).map(|l| l.time);
                    let txt = line.text.trim().to_string();
                    let (slide, prev_opt) = lyric_motion.update(Some(i), &txt, time);
                    let prev_copy = txt.clone();
                    if lyric_motion.prev_text.is_empty() {
                        lyric_motion.prev_text = prev_copy;
                    }
                    let fs = notch_font_size(&txt);
                    let active_child = if karaoke_on {
                        karaoke_line(line, next_t, shell.position(), fs, true, true)
                    } else {
                        text_raw(txt.clone(), bold(fs, Color::WHITE).lines(1).align(Align::Center))
                    };
                    let mut stack = div().w_full().h(22.0).clip();
                    if let Some(prev) = prev_opt {
                        if prev != txt {
                            stack = stack.child(
                                row()
                                    .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                                    .center()
                                    .offset(0.0, -14.0 * slide)
                                    .opacity(1.0 - slide)
                                    .child(text_raw(prev, font(12.5, Color::WHITE.with_alpha(0.75)).lines(1).align(Align::Center))),
                            );
                        }
                    }
                    stack = stack.child(
                        row()
                            .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .center()
                            .offset(0.0, 12.0 * (1.0 - slide))
                            .opacity(slide)
                            .child(active_child),
                    );
                    (stack, txt)
                } else {
                    (
                        text_raw(fallback.clone(), bold(12.5, Color::WHITE).lines(1).align(Align::Center)),
                        fallback,
                    )
                }
            }
            _ => (
                text_raw(fallback.clone(), bold(12.5, Color::WHITE).lines(1).align(Align::Center)),
                fallback,
            ),
        }
    };
    lyric_motion.prev_text = current_text;

    let playing = shell.playing();
    let eq_color = if playing { *ACCENT } else { Color::WHITE.with_alpha(0.38) };

    row()
        .w_full()
        .h_full()
        .px(12.0)
        .gap(10.0)
        .align_center()
        .child(div().size(22.0, 22.0).no_shrink().radius(6.0).clip().child(art))
        .child(row().grow(1.0).min_w(0.0).center().child(lyric_el))
        .child(
            row()
                .size(20.0, 20.0)
                .no_shrink()
                .center()
                .child(icon("graphicEq", 13.5, eq_color)),
        )
}

pub fn next_wakeup(shell: &Shell) -> Option<Duration> {
    if shell.playing() {
        Some(Duration::from_millis(60))
    } else {
        None
    }
}

fn handle_clicks(shell: &mut Shell, ui: &Ui, q_drag: &mut QueueDrag, time: f32) -> MiniAction {
    if ui.clicked(id("mini-close")) {
        return MiniAction::Close;
    }
    if ui.clicked(id("mini-expand")) {
        return MiniAction::ExpandToMain;
    }
    if ui.clicked(id("mini-now-playing")) {
        if shell.current.is_some() {
            shell.full_open = true;
        }
        return MiniAction::OpenNowPlaying;
    }
    if ui.clicked(id("mini-song-info")) {
        if let Some(song) = shell.current.clone() {
            super::sheet::open_song_with_details(shell, song, id("pill-chip"), None);
            return MiniAction::OpenDetails;
        }
    }
    if ui.clicked(id("mini-mode")) {
        return MiniAction::ToggleMode;
    }
    if ui.clicked(id("mini-tab-lyrics")) {
        return MiniAction::SetPanel(false);
    }
    if ui.clicked(id("mini-tab-queue")) {
        return MiniAction::SetPanel(true);
    }
    if ui.clicked(id("mini-stat-rank-score")) {
        return MiniAction::ToggleStatScore;
    }
    if ui.clicked(id("mini-stat-plays-time")) {
        return MiniAction::ToggleStatTime;
    }
    if ui.clicked(id("mini-stat-queue-size")) {
        return MiniAction::ToggleStatSize;
    }
    if ui.clicked(id("mini-stat-src")) {
        return MiniAction::ToggleSrcMenu;
    }
    if ui.clicked(id("mini-src-close")) {
        return MiniAction::CloseSrcMenu;
    }
    if ui.clicked(id("mini-src-pick-mono")) {
        shell.backend.monochrome_set_enabled(true);
        shell.reload_current_stream();
    }
    if ui.clicked(id("mini-src-pick-yt")) {
        shell.backend.monochrome_set_enabled(false);
        shell.reload_current_stream();
    }
    for (idx, &q_id) in ["high", "low"].iter().enumerate() {
        if ui.clicked(id_at("mini-src-aq", idx)) {
            shell.settings.audio_quality = q_id.to_string();
            shell.backend.update_settings(shell.settings.clone());
            shell.backend.monochrome_set_enabled(false);
            shell.reload_current_stream();
        }
    }
    for (idx, &q) in [mochy_core::monochrome::Quality::Lossless, mochy_core::monochrome::Quality::High, mochy_core::monochrome::Quality::Low].iter().enumerate() {
        if ui.clicked(id_at("mini-src-mq", idx)) {
            shell.backend.monochrome_set_enabled(true);
            shell.backend.monochrome_set_stream_quality(q);
            shell.reload_current_stream();
        }
    }
    if ui.clicked(id("mini-add-to")) {
        return MiniAction::ToggleAddMenu;
    }
    if ui.clicked(id("mini-add-close")) {
        return MiniAction::CloseAddMenu;
    }
    if ui.clicked(id("mini-add-download")) {
        if let Some(song) = shell.current.clone() {
            let hq = super::settings_prefs::high_quality_stream(&shell.settings);
            shell.backend.download_song(song, hq);
        }
        return MiniAction::CloseAddMenu;
    }
    if ui.clicked(id("mini-add-new-pl")) {
        if let Some(song) = shell.current.clone() {
            super::playlist_form::open_new(shell, vec![song]);
            return MiniAction::OpenDetails;
        }
    }
    if let Some(song) = shell.current.clone() {
        let pls: Vec<(String, String)> = shell
            .library
            .snapshot()
            .map(|s| {
                s.playlists
                    .iter()
                    .filter(|p| p.device_id.is_none())
                    .map(|p| (p.id.clone(), p.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (i, (pid, pname)) in pls.into_iter().enumerate() {
            if ui.clicked(id_at("mini-add-pl", i)) {
                shell.backend.playlist(crate::backend::PlaylistEdit::AddAll {
                    songs: vec![song],
                    playlist_id: pid,
                    name: pname,
                });
                return MiniAction::CloseAddMenu;
            }
        }
    }
    if ui.released_from(id("mini-vol-slider")) || ui.dragging(id("mini-vol-slider")) {
        if let Some(at) = ui.scrub_fraction(id("mini-vol-slider")) {
            shell.set_volume_direct(at, time);
        }
    }
    if ui.clicked(id("mini-repeat-ctrl")) {
        shell.toggle_repeat();
    }
    if ui.clicked(id("mini-lyric-dec")) {
        let cur = super::settings_prefs::mini_lyrics_size_id(&shell.settings);
        let prev = match cur {
            "xxxl" => "xxl",
            "xxl" => "xl",
            "xl" => "lg",
            "lg" => "normal",
            "normal" => "sm",
            _ => "xs",
        };
        super::settings_prefs::set_pref(&mut shell.settings, &["appearance", "miniLyricsSize"], serde_json::json!(prev));
        shell.backend.update_settings(shell.settings.clone());
    }
    if ui.clicked(id("mini-lyric-inc")) {
        let cur = super::settings_prefs::mini_lyrics_size_id(&shell.settings);
        let next = match cur {
            "xs" => "sm",
            "sm" => "normal",
            "normal" => "lg",
            "lg" => "xl",
            "xl" => "xxl",
            _ => "xxxl",
        };
        super::settings_prefs::set_pref(&mut shell.settings, &["appearance", "miniLyricsSize"], serde_json::json!(next));
        shell.backend.update_settings(shell.settings.clone());
    }
    if ui.clicked(id("mini-shuffle")) {
        shell.set_shuffle(!shell.shuffle);
    }
    if ui.clicked(id("mini-repeat")) {
        shell.toggle_repeat();
    }
    if ui.clicked(id("mini-pin")) {
        return MiniAction::TogglePin;
    }
    if ui.clicked(id("mini-notch")) {
        return MiniAction::ToggleNotch;
    }
    if ui.clicked(id("mini-play")) {
        shell.toggle_play();
    }
    if ui.clicked(id("mini-prev")) {
        shell.previous();
    }
    if ui.clicked(id("mini-next")) {
        shell.next();
    }
    if ui.clicked(id("mini-like")) {
        shell.toggle_like();
    }
    if ui.clicked(id("mini-mute")) {
        shell.toggle_mute(time);
    }
    if ui.released_from(id("mini-seek")) {
        if let Some(at) = ui.scrub_fraction(id("mini-seek")) {
            shell.seek(f64::from(at) * shell.duration());
        }
    }
    // wheel over the artwork / mute button / volume slider adjusts volume smoothly
    let scroll_y = ui.input.wheel + ui.input.scroll_direct;
    if scroll_y.abs() > 0.01
        && (ui.pointer_in(id("mini-art"))
            || ui.pointer_in(id("mini-mute"))
            || ui.pointer_in(id("mini-vol-slider"))
            || ui.pointer_in(id("mini-vol-bar")))
    {
        let delta = (-scroll_y / 48.0 * 0.05).clamp(-0.15, 0.15);
        shell.adjust_volume(delta, time);
    }
    // smooth drag-and-drop queue reordering
    let q_len = shell.queue.len();
    if let Some(from) = q_drag.dragging {
        if ui.input.down {
            if let Some((_, py)) = ui.input.pointer {
                q_drag.cur_y = py;
                let delta_rows = ((py - q_drag.start_y) / Q_ROW_H).round() as isize;
                let target = (from as isize + delta_rows).clamp(0, q_len.saturating_sub(1) as isize) as usize;
                q_drag.target = Some(target);
            }
        } else {
            if let Some(to) = q_drag.target {
                if to != from && from < q_len && to < q_len {
                    shell.move_in_queue(from, to);
                }
            }
            *q_drag = QueueDrag::default();
        }
    } else if ui.input.pressed {
        if let Some((_, py)) = ui.input.pointer {
            for i in 0..q_len {
                if ui.pointer_in(id_at("mini-q-grip", i)) {
                    q_drag.dragging = Some(i);
                    q_drag.start_y = py;
                    q_drag.cur_y = py;
                    q_drag.target = Some(i);
                    break;
                }
            }
        }
    }

    // queue row actions (play, play next, remove)
    if q_drag.dragging.is_none() {
        for i in 0..q_len {
            if ui.clicked(id_at("mini-q-next", i)) {
                let target = if i > shell.index {
                    (shell.index + 1).min(q_len.saturating_sub(1))
                } else {
                    shell.index.min(q_len.saturating_sub(1))
                };
                if i != target {
                    shell.move_in_queue(i, target);
                }
                break;
            }
            if ui.clicked(id_at("mini-q-rm", i)) {
                shell.remove_from_queue(i);
                break;
            }
            if ui.clicked(id_at("mini-q-row", i)) {
                shell.play_queued(i);
                break;
            }
        }
    }
    // click any synced lyric line in the mini player to seek there
    if let LyricsState::Found(found) = &shell.lyrics {
        if found.is_synced {
            let visible: Vec<f64> = found
                .lines
                .iter()
                .filter(|l| !l.text.trim().is_empty())
                .map(|l| l.time)
                .collect();
            for (i, t) in visible.into_iter().enumerate() {
                if ui.clicked(id_at("mini-lyric", i)) {
                    shell.seek(t.max(0.0));
                    break;
                }
            }
        }
    }
    MiniAction::None
}

fn top_bar<'a>(ui: &mut Ui, pinned: bool, docked_notch: bool) -> El<'a> {
    let expand_id = id("mini-expand");
    let expand_lit = hover(ui, expand_id);
    let expand_press = bounce(ui, expand_id, 1.0, 0.88);
    let expand_btn = row()
        .id(expand_id)
        .size(24.0, 24.0)
        .radius(7.0)
        .center()
        .bg(Color::WHITE.with_alpha(0.08 + 0.12 * expand_lit))
        .scale(expand_press)
        .child(icon("expand", 11.5, Color::WHITE.with_alpha(0.78 + 0.22 * expand_lit)));

    let np_id = id("mini-now-playing");
    let np_lit = hover(ui, np_id);
    let np_press = bounce(ui, np_id, 1.0, 0.88);
    let np_btn = row()
        .id(np_id)
        .size(24.0, 24.0)
        .radius(7.0)
        .center()
        .bg(Color::WHITE.with_alpha(0.06 + 0.12 * np_lit))
        .scale(np_press)
        .child(icon("music", 11.5, Color::WHITE.with_alpha(0.76 + 0.24 * np_lit)));

    let pin_id = id("mini-pin");
    let pin_lit = hover(ui, pin_id);
    let pin_press = bounce(ui, pin_id, 1.0, 0.88);
    let pin_color = if pinned { *ACCENT } else { Color::WHITE.with_alpha(0.70 + 0.30 * pin_lit) };
    let pin_bg = if pinned {
        ACCENT.with_alpha(0.18 + 0.08 * pin_lit)
    } else {
        Color::WHITE.with_alpha(0.06 + 0.12 * pin_lit)
    };
    let pin_btn = row()
        .id(pin_id)
        .size(24.0, 24.0)
        .radius(7.0)
        .center()
        .bg(pin_bg)
        .scale(pin_press)
        .child(icon("pin", 11.5, pin_color));

    let notch_id = id("mini-notch");
    let notch_lit = hover(ui, notch_id);
    let notch_press = bounce(ui, notch_id, 1.0, 0.88);
    let notch_color = if docked_notch { *ACCENT } else { Color::WHITE.with_alpha(0.70 + 0.30 * notch_lit) };
    let notch_bg = if docked_notch {
        ACCENT.with_alpha(0.18 + 0.08 * notch_lit)
    } else {
        Color::WHITE.with_alpha(0.06 + 0.12 * notch_lit)
    };
    let notch_btn = row()
        .id(notch_id)
        .size(24.0, 24.0)
        .radius(7.0)
        .center()
        .bg(notch_bg)
        .scale(notch_press)
        .child(icon("notch", 12.0, notch_color));

    let close_id = id("mini-close");
    let close_lit = hover(ui, close_id);
    let close_press = bounce(ui, close_id, 1.0, 0.88);
    let close_btn = row()
        .id(close_id)
        .size(24.0, 24.0)
        .radius(7.0)
        .center()
        .bg(Color::WHITE.with_alpha(0.06 * (1.0 - close_lit)).lerp(CLOSE_RED.with_alpha(0.92), close_lit))
        .scale(close_press)
        .child(icon("winClose", 10.5, Color::WHITE.with_alpha(0.78 + 0.22 * close_lit)));

    row()
        .w_full()
        .h(TOP_BAR_H)
        .no_shrink()
        .px(8.0)
        .align_center()
        .justify_between()
        .bg(BAR_BG)
        .child(expand_btn)
        .child(
            row()
                .gap(5.0)
                .align_center()
                .child(icon("mochy", 12.0, Color::WHITE.with_alpha(0.62)))
                .child(text_raw("Mochy".to_string(), font(11.5, Color::WHITE.with_alpha(0.72)).lines(1))),
        )
        .child(row().gap(4.0).align_center().child(np_btn).child(pin_btn).child(notch_btn).child(close_btn))
        .child(
            div()
                .absolute(None, Some(0.0), Some(0.0), Some(0.0))
                .h(1.0)
                .bg(Color::WHITE.with_alpha(0.07)),
        )
}

#[allow(clippy::too_many_arguments)]
fn lyrics_bento<'a>(
    shell: &mut Shell,
    ui: &mut Ui,
    w: f32,
    body_h: f32,
    url: &str,
    scale: f32,
    anim: bool,
    show_queue: bool,
    lyric_motion: &mut LyricMotion,
    q_drag: &QueueDrag,
    stats_state: MiniStatsState,
    time: f32,
) -> El<'a> {
    // 2-column vertical split with mathematically guaranteed non-overlapping minimums:
    // Left >= 228px (all 7 controls + two 58px stat columns + album art always fit cleanly)
    // Right >= 256px (Lyrics/Queue tabs + A-/A+ always have clear breathing room)
    let left_w = (w * 0.44).clamp(228.0, 276.0);
    let right_w = (w - left_w - PAD * 2.0 - GAP).max(220.0);
    let left_card = left_vertical_deck(shell, ui, url, left_w, body_h, scale, anim, stats_state);
    let right_card = right_tabbed_card(shell, ui, right_w, body_h, show_queue, scale, lyric_motion, q_drag, stats_state, time);

    row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(PAD, PAD, PAD, PAD)
        .gap(GAP)
        .child(left_card)
        .child(right_card)
}

fn left_vertical_deck<'a>(
    shell: &mut Shell,
    ui: &mut Ui,
    url: &str,
    left_w: f32,
    body_h: f32,
    scale: f32,
    anim: bool,
    stats_state: MiniStatsState,
) -> El<'a> {
    let vol_level = shell.shown_volume().clamp(0.0, 1.0);
    let vol_hovered = ui.pointer_in(id("mini-mute"))
        || ui.pointer_in(id("mini-vol-bar"))
        || ui.dragging(id("mini-vol-slider"));
    let vol_open = ui.anim(id("mini-vol-open"), if vol_hovered { 1.0 } else { 0.0 }, 0.16, Curve::Ease);
    let vol_h = if vol_open > 0.04 { 20.0 * vol_open } else { 0.0 };

    let inner_w = (left_w - 20.0).max(204.0);
    let inner_h = (body_h - PAD * 2.0 - 20.0).max(160.0);
    // guarantee >= 58px width for each stat column and reserve height for the volume slider when hovered so nothing ever overlaps
    let stat_col_w = 58.0;
    let max_art_w = (inner_w - stat_col_w * 2.0 - 12.0).max(60.0);
    let max_art_h = (inner_h - 134.0 - if vol_h > 0.0 { vol_h + 6.0 } else { 0.0 }).max(60.0);
    let art_size = max_art_w.min(max_art_h).clamp(60.0, 136.0);

    let playing = shell.playing();
    let liked = shell.current_liked();
    let muted = shell.shown_volume() <= 0.001;

    let like_btn = mini_icon_btn(ui, id("mini-like"), 23.0, |_ui, _me| {
        icon(
            if liked { "heartFilled" } else { "heart" },
            12.0,
            if liked { *ACCENT } else { Color::WHITE.with_alpha(0.75) },
        )
    });
    let add_btn = mini_icon_btn(ui, id("mini-add-to"), 23.0, |_ui, _me| {
        icon(
            "playlistAdd",
            12.0,
            if stats_state.show_add_menu { *ACCENT } else { Color::WHITE.with_alpha(0.78) },
        )
    });
    let prev_btn = mini_icon_btn(ui, id("mini-prev"), 24.0, |ui, me| {
        skip_glyph(ui, me, true, ui.clicked(me), (11.5, 9.0), Color::WHITE.with_alpha(0.90))
    });
    let play_id = id("mini-play");
    let play_lit = hover(ui, play_id);
    let play_press = bounce(ui, play_id, 1.0, 0.90);
    let play_btn = row()
        .id(play_id)
        .size(34.0, 34.0)
        .radius(17.0)
        .no_shrink()
        .center()
        .bg(Color::WHITE.with_alpha(0.92 + 0.08 * play_lit))
        .scale(play_press)
        .child(play_glyph(ui, play_id, playing, (13.0, 15.0), Color::hex(0x111114)));
    let next_btn = mini_icon_btn(ui, id("mini-next"), 24.0, |ui, me| {
        skip_glyph(ui, me, false, ui.clicked(me), (11.5, 9.0), Color::WHITE.with_alpha(0.90))
    });
    let repeat_icon = if shell.repeat == 1 { "repeatOne" } else { "repeat" };
    let repeat_on = shell.repeat != 0;
    let repeat_btn = mini_icon_btn(ui, id("mini-repeat-ctrl"), 23.0, |_ui, _me| {
        icon(repeat_icon, 12.0, if repeat_on { *ACCENT } else { Color::WHITE.with_alpha(0.72) })
    });
    let mute_btn = mini_icon_btn(ui, id("mini-mute"), 23.0, |_ui, _me| {
        icon(
            if muted { "mute" } else { "volume" },
            12.0,
            if muted { *ACCENT } else { Color::WHITE.with_alpha(0.78) },
        )
    });

    let controls_row = row()
        .w_full()
        .no_shrink()
        .justify_between()
        .align_center()
        .child(like_btn)
        .child(add_btn)
        .child(prev_btn)
        .child(play_btn)
        .child(next_btn)
        .child(repeat_btn)
        .child(mute_btn);

    // slim hover-revealed volume slider directly below controls (scroll or drag to adjust)
    let vol_bar = if vol_open > 0.04 {
        let pct = (vol_level * 100.0).round() as u32;
        row()
            .id(id("mini-vol-bar"))
            .w_full()
            .h(vol_h)
            .no_shrink()
            .px(6.0)
            .gap(8.0)
            .radius(7.0)
            .align_center()
            .bg(Color::WHITE.with_alpha(0.06 * vol_open))
            .opacity(vol_open)
            .child(icon(if muted { "mute" } else { "volume" }, 11.0, Color::WHITE.with_alpha(0.75)))
            .child(
                div()
                    .id(id("mini-vol-slider"))
                    .grow(1.0)
                    .h(14.0)
                    .child(
                        div()
                            .absolute(Some(5.0), Some(0.0), None, Some(0.0))
                            .h(4.0)
                            .radius(2.0)
                            .bg(Color::WHITE.with_alpha(0.20))
                            .clip()
                            .child(
                                div()
                                    .absolute(Some(0.0), None, Some(0.0), Some(0.0))
                                    .w_pct(vol_level)
                                    .bg(*ACCENT),
                            ),
                    ),
            )
            .child(text_raw(format!("{pct}%"), font(10.0, *TEXT_SECONDARY).lines(1)))
    } else {
        row().w_full().h(0.0).no_shrink()
    };

    let cover = cover_fade::cover(ui, id("mini-cover"), url, anim, |u| {
        shell.images.get(&shell.backend, u, art_size, art_size, scale)
    });
    let corner = shell.theme.cover_corner(10.0, 14.0);
    let art_img = cover.stack(
        art_size,
        art_size,
        corner,
        row()
            .radius(corner)
            .center()
            .bg(Color::rgba(255.0 / 255.0, 255.0 / 255.0, 255.0 / 255.0, 0.06))
            .child(icon("music", 24.0, *TEXT_SECONDARY)),
    );
    let song = shell.current.clone();
    // real all-time song listening stats from Mochy's library snapshot
    let song_stat = song
        .as_ref()
        .and_then(|s| shell.library.snapshot().and_then(|snap| snap.song_stats.get(&s.id)).cloned());

    let (rs_label, rs_val) = if stats_state.show_score {
        let sc = song_stat
            .as_ref()
            .filter(|s| s.plays > 0)
            .map(|s| format!("{:.1}", s.score))
            .unwrap_or_else(|| "0.0".to_string());
        ("POINTS", sc)
    } else {
        let r = match &song_stat {
            Some(st) if st.plays > 0 && st.rank > 0 => format!("#{}", st.rank),
            Some(st) if st.plays > 0 => st.tier.clone(),
            _ => "—".to_string(),
        };
        ("RANK", r)
    };
    let (pt_label, pt_val) = if stats_state.show_time {
        let dur = song_stat
            .as_ref()
            .filter(|s| s.plays > 0)
            .map(|s| mochy_core::stats::format_short_duration(s.play_time_ms))
            .unwrap_or_else(|| "—".to_string());
        ("TIME", dur)
    } else {
        let plays = song_stat
            .as_ref()
            .filter(|s| s.plays > 0)
            .map(|s| format!("{}", s.plays))
            .unwrap_or_else(|| "0".to_string());
        ("PLAYS", plays)
    };

    let q_total = shell.queue.len();
    let q_pos = if q_total > 0 { format!("{}/{}", shell.index + 1, q_total) } else { "—".to_string() };
    let size_lbl = shell
        .stream_meta
        .as_ref()
        .and_then(|m| m.file_size)
        .map(format_file_size)
        .unwrap_or_else(|| "—".to_string());
    let (qs_label, qs_val) = if stats_state.show_size {
        ("SIZE", size_lbl)
    } else {
        ("QUEUE", q_pos)
    };
    // read the real active stream_meta provider/codec first so Monochrome streams always show FLAC
    let source_lbl = if let Some(meta) = &shell.stream_meta {
        let prov = meta.provider.to_ascii_lowercase();
        let codec = meta.codec.to_ascii_lowercase();
        if meta.device.is_some() || prov.contains("link") {
            "LINK"
        } else if prov.contains("monochrome") || codec.contains("flac") {
            "FLAC"
        } else if prov.contains("local") {
            "LOCAL"
        } else {
            "YTM"
        }
    } else {
        match song.as_ref().and_then(|s| s.source.as_deref()) {
            Some("monochrome") => "FLAC",
            Some("local") => "LOCAL",
            Some(_) => "LINK",
            None if song.is_some() => "YTM",
            None => "—",
        }
    };

    let qs_id = id("mini-stat-queue-size");
    let qs_lit = hover(ui, qs_id);
    let qs_press = bounce(ui, qs_id, 1.0, 0.94);
    let qs_tile = col()
        .id(qs_id)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(5.0, 6.0, 5.0, 6.0)
        .radius(9.0)
        .bg(Color::WHITE.with_alpha(0.055 + 0.08 * qs_lit))
        .stroke(1.0, Color::WHITE.with_alpha(0.085 + 0.08 * qs_lit))
        .scale(qs_press)
        .center()
        .gap(1.0)
        .child(text_raw(qs_label.to_string(), font(8.0, *TEXT_TERTIARY).lines(1).align(Align::Center)))
        .child(text_raw(qs_val, bold(11.0, Color::WHITE.with_alpha(0.92)).lines(1).align(Align::Center)));

    let pt_id = id("mini-stat-plays-time");
    let pt_lit = hover(ui, pt_id);
    let pt_press = bounce(ui, pt_id, 1.0, 0.94);
    let pt_tile = col()
        .id(pt_id)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(5.0, 6.0, 5.0, 6.0)
        .radius(9.0)
        .bg(Color::WHITE.with_alpha(0.055 + 0.08 * pt_lit))
        .stroke(1.0, Color::WHITE.with_alpha(0.085 + 0.08 * pt_lit))
        .scale(pt_press)
        .center()
        .gap(1.0)
        .child(text_raw(pt_label.to_string(), font(8.0, *TEXT_TERTIARY).lines(1).align(Align::Center)))
        .child(text_raw(pt_val, bold(11.0, Color::WHITE.with_alpha(0.92)).lines(1).align(Align::Center)));

    let src_id = id("mini-stat-src");
    let src_lit = hover(ui, src_id);
    let src_press = bounce(ui, src_id, 1.0, 0.94);
    let src_accent = source_lbl == "FLAC" || stats_state.show_src_menu;
    let src_tile = col()
        .id(src_id)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(5.0, 6.0, 5.0, 6.0)
        .radius(9.0)
        .bg(Color::WHITE.with_alpha(0.055 + 0.08 * src_lit))
        .stroke(1.0, Color::WHITE.with_alpha(0.085 + 0.08 * src_lit))
        .scale(src_press)
        .center()
        .gap(1.0)
        .child(text_raw("SRC".to_string(), font(8.0, *TEXT_TERTIARY).lines(1).align(Align::Center)))
        .child(text_raw(source_lbl.to_string(), bold(11.0, if src_accent { *ACCENT } else { Color::WHITE.with_alpha(0.90) }).lines(1).align(Align::Center)));

    let rs_id = id("mini-stat-rank-score");
    let rs_lit = hover(ui, rs_id);
    let rs_press = bounce(ui, rs_id, 1.0, 0.94);
    let rs_tile = col()
        .id(rs_id)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(5.0, 6.0, 5.0, 6.0)
        .radius(9.0)
        .bg(Color::WHITE.with_alpha(0.055 + 0.08 * rs_lit))
        .stroke(1.0, Color::WHITE.with_alpha(0.085 + 0.08 * rs_lit))
        .scale(rs_press)
        .center()
        .gap(1.0)
        .child(text_raw(rs_label.to_string(), font(8.0, *TEXT_TERTIARY).lines(1).align(Align::Center)))
        .child(text_raw(rs_val, bold(11.0, *ACCENT).lines(1).align(Align::Center)));

    let left_stats = col()
        .w(stat_col_w)
        .no_shrink()
        .h(art_size)
        .gap(5.0)
        .child(rs_tile)
        .child(pt_tile);

    let right_stats = col()
        .w(stat_col_w)
        .no_shrink()
        .h(art_size)
        .gap(5.0)
        .child(qs_tile)
        .child(src_tile);

    let art_box = if stats_state.show_add_menu {
        mini_add_to_menu(shell, ui, song.as_ref())
    } else if stats_state.show_src_menu {
        mini_src_menu(shell, ui)
    } else {
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(6.0)
            .align_center()
            .child(left_stats)
            .child(
                div()
                    .size(art_size, art_size)
                    .no_shrink()
                    .radius(corner)
                    .stroke(1.0, TILE_STROKE)
                    .clip()
                    .child(art_img),
            )
            .child(right_stats)
    };
    let (title, subtitle) = match &song {
        Some(s) => {
            let artists = s.artist_names();
            let sub = match &s.album {
                Some(a) if !a.name.is_empty() && !artists.is_empty() => format!("{artists} • {}", a.name),
                Some(a) if !a.name.is_empty() => a.name.clone(),
                _ => artists,
            };
            (s.title.clone(), sub)
        }
        None => (
            crate::i18n::tr_str("Nothing playing").to_string(),
            crate::i18n::tr_str("Pick a song in Mochy").to_string(),
        ),
    };
    let info_id = id("mini-song-info");
    let info_lit = hover(ui, info_id);
    let info_press = bounce(ui, info_id, 1.0, 0.98);
    let details_chip = col()
        .id(info_id)
        .w_full()
        .no_shrink()
        .pad(4.0, 6.0, 4.0, 6.0)
        .radius(8.0)
        .gap(1.0)
        .bg(Color::WHITE.with_alpha(0.07 * info_lit))
        .scale(info_press)
        .child(text_raw(title, bold(12.5, *TEXT).lines(1).align(Align::Center)))
        .child(text_raw(subtitle, font(10.5, *TEXT_SECONDARY).lines(1).align(Align::Center)));

    bento_card()
        .w(left_w)
        .h_full()
        .no_shrink()
        .pad(9.0, 10.0, 8.0, 10.0)
        .gap(6.0)
        .clip()
        .child(seek_bar_with_times(shell, ui))
        .child(controls_row)
        .child(vol_bar)
        .child(art_box)
        .child(details_chip)
}

fn mini_src_menu<'a>(shell: &Shell, ui: &mut Ui) -> El<'a> {
    let header = row()
        .w_full()
        .no_shrink()
        .align_center()
        .justify_between()
        .child(text_raw("Stream options".to_string(), bold(11.0, *TEXT_SECONDARY).lines(1)))
        .child(q_action_btn(ui, id("mini-src-close"), "winClose", Color::WHITE.with_alpha(0.75)));

    let mono_on = shell.modules.mono_enabled();
    let cur_mq = shell.modules.mono_stream_quality();
    let cur_aq = shell.settings.audio_quality.as_str();

    // Monochrome section with Lossless / High / Low inside
    let mono_id = id("mini-src-pick-mono");
    let mono_lit = hover(ui, mono_id);
    let mut mq_pills = row().w_full().gap(4.0).wrap();
    for (idx, &(q, label)) in [
        (mochy_core::monochrome::Quality::Lossless, "Lossless"),
        (mochy_core::monochrome::Quality::High, "High"),
        (mochy_core::monochrome::Quality::Low, "Low"),
    ]
    .iter()
    .enumerate()
    {
        let me = id_at("mini-src-mq", idx);
        let on = mono_on && q == cur_mq;
        let lit = hover(ui, me);
        mq_pills = mq_pills.child(
            row()
                .id(me)
                .px(8.0)
                .py(3.5)
                .radius(6.0)
                .bg(if on { ACCENT.with_alpha(0.28) } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit) })
                .child(text_raw(label.to_string(), bold(10.0, if on { *ACCENT } else { *TEXT }).lines(1))),
        );
    }
    let mono_card = col()
        .id(mono_id)
        .w_full()
        .no_shrink()
        .pad(5.0, 7.0, 6.0, 7.0)
        .gap(5.0)
        .radius(8.0)
        .bg(if mono_on {
            ACCENT.with_alpha(0.10 + 0.05 * mono_lit)
        } else {
            Color::WHITE.with_alpha(0.04 + 0.06 * mono_lit)
        })
        .stroke(1.0, if mono_on { ACCENT.with_alpha(0.38) } else { Color::WHITE.with_alpha(0.07) })
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text_raw("Monochrome".to_string(), bold(11.0, if mono_on { Color::WHITE } else { *TEXT_SECONDARY }).lines(1)))
                .child(text_raw(if mono_on { "ACTIVE" } else { "OFF" }.to_string(), bold(9.0, if mono_on { *ACCENT } else { *TEXT_TERTIARY }).lines(1))),
        )
        .child(mq_pills);

    // YouTube Music section with High / Low inside
    let yt_id = id("mini-src-pick-yt");
    let yt_lit = hover(ui, yt_id);
    let yt_active = !mono_on;
    let mut aq_pills = row().w_full().gap(4.0).wrap();
    for (idx, &(val, label)) in [("high", "High"), ("low", "Low")].iter().enumerate() {
        let me = id_at("mini-src-aq", idx);
        let on = cur_aq == val;
        let lit = hover(ui, me);
        aq_pills = aq_pills.child(
            row()
                .id(me)
                .px(8.0)
                .py(3.5)
                .radius(6.0)
                .bg(if on { ACCENT.with_alpha(0.28) } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit) })
                .child(text_raw(label.to_string(), bold(10.0, if on { *ACCENT } else { *TEXT }).lines(1))),
        );
    }
    let yt_card = col()
        .id(yt_id)
        .w_full()
        .no_shrink()
        .pad(5.0, 7.0, 6.0, 7.0)
        .gap(5.0)
        .radius(8.0)
        .bg(if yt_active {
            ACCENT.with_alpha(0.10 + 0.05 * yt_lit)
        } else {
            Color::WHITE.with_alpha(0.04 + 0.06 * yt_lit)
        })
        .stroke(1.0, if yt_active { ACCENT.with_alpha(0.38) } else { Color::WHITE.with_alpha(0.07) })
        .child(
            row()
                .w_full()
                .justify_between()
                .align_center()
                .child(text_raw("YouTube Music".to_string(), bold(11.0, if yt_active { Color::WHITE } else { *TEXT_SECONDARY }).lines(1)))
                .child(text_raw(if yt_active { "ACTIVE" } else { "FALLBACK" }.to_string(), bold(9.0, if yt_active { *ACCENT } else { *TEXT_TERTIARY }).lines(1))),
        )
        .child(aq_pills);

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(6.0, 7.0, 6.0, 7.0)
        .gap(5.0)
        .radius(10.0)
        .bg(Color::WHITE.with_alpha(0.045))
        .stroke(1.0, Color::WHITE.with_alpha(0.09))
        .clip()
        .child(header)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(5.0)
                .scroll_y(id("mini-src-scroll"))
                .child(mono_card)
                .child(yt_card),
        )
}

fn mini_add_to_menu<'a>(shell: &Shell, ui: &mut Ui, song: Option<&mochy_core::youtube::models::SongItem>) -> El<'a> {
    let downloaded = song.is_some_and(|s| shell.backend.downloads.rows().iter().any(|r| r.song.id == s.id));
    let dl_label = if downloaded { "Downloaded" } else { "Download song" };
    let dl_id = id("mini-add-download");
    let dl_lit = hover(ui, dl_id);
    let dl_row = row()
        .id(dl_id)
        .w_full()
        .no_shrink()
        .pad(6.0, 8.0, 6.0, 8.0)
        .radius(8.0)
        .gap(8.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.07 + 0.08 * dl_lit))
        .child(icon(if downloaded { "check" } else { "download" }, 13.0, if downloaded { *ACCENT } else { Color::WHITE }))
        .child(text_raw(dl_label.to_string(), bold(11.5, if downloaded { *ACCENT } else { *TEXT }).lines(1)));

    let new_id = id("mini-add-new-pl");
    let new_lit = hover(ui, new_id);
    let new_row = row()
        .id(new_id)
        .w_full()
        .no_shrink()
        .pad(6.0, 8.0, 6.0, 8.0)
        .radius(8.0)
        .gap(8.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.05 + 0.08 * new_lit))
        .child(icon("plus", 13.0, *ACCENT))
        .child(text_raw("New playlist…".to_string(), bold(11.5, *TEXT).lines(1)));

    let pls: Vec<String> = shell
        .library
        .snapshot()
        .map(|s| s.playlists.iter().filter(|p| p.device_id.is_none()).map(|p| p.name.clone()).collect())
        .unwrap_or_default();

    let mut list = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(3.0)
        .scroll_y(id("mini-add-scroll"))
        .child(dl_row)
        .child(new_row);

    if !pls.is_empty() {
        list = list.child(div().w_full().h(1.0).no_shrink().bg(Color::WHITE.with_alpha(0.07)));
        for (i, name) in pls.into_iter().enumerate() {
            let pid = id_at("mini-add-pl", i);
            let plit = hover(ui, pid);
            list = list.child(
                row()
                    .id(pid)
                    .w_full()
                    .no_shrink()
                    .pad(5.0, 8.0, 5.0, 8.0)
                    .radius(7.0)
                    .gap(7.0)
                    .align_center()
                    .bg(Color::WHITE.with_alpha(0.08 * plit))
                    .child(icon("playlistPlay", 12.0, *TEXT_SECONDARY))
                    .child(text_raw(name, font(11.5, *TEXT).lines(1))),
            );
        }
    }

    let header = row()
        .w_full()
        .no_shrink()
        .align_center()
        .justify_between()
        .child(text_raw("Add to / Download".to_string(), bold(11.0, *TEXT_SECONDARY).lines(1)))
        .child(q_action_btn(ui, id("mini-add-close"), "winClose", Color::WHITE.with_alpha(0.75)));

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(6.0, 7.0, 6.0, 7.0)
        .gap(5.0)
        .radius(10.0)
        .bg(Color::WHITE.with_alpha(0.045))
        .stroke(1.0, Color::WHITE.with_alpha(0.09))
        .clip()
        .child(header)
        .child(list)
}

#[allow(clippy::too_many_arguments)]
fn right_tabbed_card<'a>(
    shell: &mut Shell,
    ui: &mut Ui,
    right_w: f32,
    body_h: f32,
    show_queue: bool,
    scale: f32,
    lyric_motion: &mut LyricMotion,
    q_drag: &QueueDrag,
    stats_state: MiniStatsState,
    time: f32,
) -> El<'a> {
    let q_len = shell.queue.len();
    let lyrics_tab = tab_pill(ui, id("mini-tab-lyrics"), "lyrics", "Lyrics", !show_queue);
    let queue_tab = tab_pill(ui, id("mini-tab-queue"), "queue", "Queue", show_queue);

    // only show extra right-side controls when there is guaranteed room so tabs never overlap
    let extra_btns = if right_w < 210.0 {
        row().no_shrink()
    } else if show_queue {
        row()
            .no_shrink()
            .align_center()
            .child(text_raw(format!("{q_len} songs"), font(10.5, *TEXT_TERTIARY).lines(1)))
    } else {
        // quick one-click lyric font size controls right next to the Lyrics/Queue tabs
        row()
            .no_shrink()
            .gap(3.0)
            .align_center()
            .child(q_text_btn(ui, id("mini-lyric-dec"), "A-", Color::WHITE.with_alpha(0.72)))
            .child(q_text_btn(ui, id("mini-lyric-inc"), "A+", Color::WHITE.with_alpha(0.88)))
    };

    let tab_bar = row()
        .w_full()
        .no_shrink()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .align_center()
        .justify_between()
        .clip()
        .child(
            row()
                .no_shrink()
                .gap(3.0)
                .pad(2.0, 2.0, 2.0, 2.0)
                .radius(9.0)
                .bg(Color::WHITE.with_alpha(0.05))
                .child(lyrics_tab)
                .child(queue_tab),
        )
        .child(extra_btns);

    let body = if show_queue {
        queue_list_body(shell, ui, scale, q_drag)
    } else {
        lyrics_body(shell, ui, body_h - 44.0, lyric_motion, time)
    };
    // auto-scroll the queue straight to "Now playing" when first switching to the Queue tab
    if show_queue && stats_state.scroll_queue_to_now {
        let cur_idx = shell.index;
        let offset = if cur_idx > 0 {
            (22.0 + cur_idx as f32 * Q_ROW_H - (body_h * 0.28)).max(0.0)
        } else {
            0.0
        };
        ui.scroll_to(id("mini-queue-scroll"), offset);
    }

    bento_card()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .clip()
        .child(tab_bar)
        .child(div().w_full().no_shrink().h(1.0).bg(Color::WHITE.with_alpha(0.06)))
        .child(body)
}

fn tab_pill<'a>(ui: &mut Ui, me: Id, icon_name: &'static str, label: &'static str, active: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.94);
    let fg = if active { Color::WHITE } else { Color::WHITE.with_alpha(0.58 + 0.25 * lit) };
    let bg = if active {
        ACCENT.with_alpha(0.24)
    } else {
        Color::WHITE.with_alpha(0.07 * lit)
    };
    row()
        .id(me)
        .pad(4.0, 8.0, 4.0, 8.0)
        .radius(7.0)
        .gap(4.0)
        .no_shrink()
        .align_center()
        .bg(bg)
        .scale(press)
        .child(icon(icon_name, 11.0, if active { *ACCENT } else { fg }))
        .child(text_raw(label.to_string(), bold(11.0, fg).lines(1)))
}

fn queue_list_body<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, q_drag: &QueueDrag) -> El<'a> {
    let q_len = shell.queue.len();
    let cur_idx = shell.index.min(q_len.saturating_sub(1));
    let playing = shell.playing();
    let shuffle_on = shell.shuffle;
    let repeat_mode = shell.repeat;
    let repeat_icon = if repeat_mode == 1 { "repeatOne" } else { "repeat" };

    if q_len == 0 {
        return row()
            .w_full()
            .grow(1.0)
            .center()
            .gap(6.0)
            .child(icon("queue", 13.0, *TEXT_TERTIARY))
            .child(text_raw(crate::i18n::tr_str("Queue is empty").to_string(), font(12.5, *TEXT_TERTIARY).lines(1)));
    }

    let mut items = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(4.0, 8.0, 8.0, 8.0)
        .gap(2.0)
        .scroll_y(id("mini-queue-scroll"));

    let build_row = |shell: &mut Shell, ui: &mut Ui, i: usize, is_history: bool, is_cur: bool| -> El<'a> {
        let song = shell.queue[i].clone();
        let is_dragged = q_drag.dragging == Some(i);
        let row_id = id_at("mini-q-row", i);
        let hovered = q_drag.dragging.is_none() && ui.pointer_in(row_id);
        let lit = hover(ui, row_id);

        // smooth slide displacement for neighboring rows while dragging
        let target_offset = match (q_drag.dragging, q_drag.target) {
            (Some(from), Some(_to)) if i == from => (q_drag.cur_y - q_drag.start_y).clamp(-260.0, 260.0),
            (Some(from), Some(to)) if from < to && i > from && i <= to => -Q_ROW_H,
            (Some(from), Some(to)) if from > to && i >= to && i < from => Q_ROW_H,
            _ => 0.0,
        };
        let anim_y = if is_dragged {
            target_offset
        } else {
            ui.anim(id_at("mini-q-oy", i), target_offset, 0.16, Curve::Ease)
        };
        let drop_line_top = q_drag.dragging.is_some()
            && q_drag.target == Some(i)
            && q_drag.dragging.is_some_and(|from| from > i);
        let drop_line_bot = q_drag.dragging.is_some()
            && q_drag.target == Some(i)
            && q_drag.dragging.is_some_and(|from| from < i);

        let thumb_url = shell.backend.downloads.song_cover(&song);
        let thumb_img = shell.images.get(&shell.backend, &thumb_url, 30.0, 30.0, scale);
        let mut thumb = if let Some(img) = thumb_img {
            div().size(30.0, 30.0).no_shrink().radius(6.0).clip().child(image(img).size(30.0, 30.0))
        } else {
            row()
                .size(30.0, 30.0)
                .no_shrink()
                .radius(6.0)
                .center()
                .bg(Color::WHITE.with_alpha(0.07))
                .child(icon("music", 12.0, *TEXT_TERTIARY))
        };
        if is_cur {
            // speaker badge overlaid on the active song's cover art (matches Mochy's main Queue)
            thumb = thumb.child(
                row()
                    .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .center()
                    .bg(Color::BLACK.with_alpha(0.45))
                    .child(icon(if playing { "volume" } else { "pause" }, 12.5, Color::WHITE)),
            );
        }

        let grip_id = id_at("mini-q-grip", i);
        let grip_lit = hover(ui, grip_id);
        let grip = row()
            .id(grip_id)
            .size(14.0, 28.0)
            .no_shrink()
            .center()
            .child(text_raw(
                "⋮⋮".to_string(),
                font(10.5, Color::WHITE.with_alpha(if is_dragged { 0.9 } else { 0.24 + 0.50 * grip_lit })).lines(1),
            ));

        let mut actions = row().no_shrink().gap(2.0).align_center();
        if hovered {
            if !is_cur && i != cur_idx + 1 {
                actions = actions.child(q_action_btn(ui, id_at("mini-q-next", i), "playlistPlay", Color::WHITE.with_alpha(0.85)));
            }
            actions = actions.child(q_action_btn(ui, id_at("mini-q-rm", i), "winClose", CLOSE_RED.with_alpha(0.90)));
        }

        let row_opacity = if is_history && !hovered && !is_dragged { 0.56 } else { 1.0 };
        let bg = if is_dragged {
            ACCENT.with_alpha(0.22)
        } else if is_cur {
            Color::WHITE.with_alpha(0.11 + 0.05 * lit)
        } else {
            Color::WHITE.with_alpha(0.07 * lit)
        };

        let mut entry = row()
            .id(row_id)
            .w_full()
            .h(Q_ROW_H - 2.0)
            .no_shrink()
            .pad(4.0, 6.0, 4.0, 4.0)
            .radius(9.0)
            .gap(6.0)
            .align_center()
            .offset(0.0, anim_y)
            .scale(if is_dragged { 1.02 } else { 1.0 })
            .opacity(row_opacity)
            .bg(bg)
            .stroke(1.0, if is_dragged { ACCENT.with_alpha(0.65) } else { Color::TRANSPARENT })
            .child(grip)
            .child(thumb)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text_raw(song.title.clone(), bold(12.0, if is_cur { Color::WHITE } else { *TEXT }).lines(1)))
                    .child(text_raw(song.artist_names(), font(10.5, *TEXT_SECONDARY).lines(1))),
            )
            .child(actions);

        if drop_line_top {
            entry = entry.child(div().absolute(Some(-2.0), Some(6.0), None, Some(6.0)).h(2.0).radius(1.0).bg(*ACCENT));
        }
        if drop_line_bot {
            entry = entry.child(div().absolute(None, Some(6.0), Some(-2.0), Some(6.0)).h(2.0).radius(1.0).bg(*ACCENT));
        }
        entry
    };

    // 1. History (dimmed songs played before current track)
    if cur_idx > 0 {
        items = items.child(
            row()
                .w_full()
                .no_shrink()
                .pad(4.0, 4.0, 2.0, 4.0)
                .child(text_raw("History".to_string(), bold(11.5, *TEXT_SECONDARY).lines(1))),
        );
        for i in 0..cur_idx {
            items = items.child(build_row(shell, ui, i, true, false));
        }
    }

    // 2. Now playing section + highlighted active track card
    items = items.child(
        row()
            .w_full()
            .no_shrink()
            .pad(6.0, 4.0, 3.0, 4.0)
            .child(text_raw("Now playing".to_string(), bold(12.5, Color::WHITE).lines(1))),
    );
    items = items.child(build_row(shell, ui, cur_idx, false, true));

    // 3. Playing next section with circular Shuffle & Repeat pills
    if cur_idx + 1 < q_len {
        let shuffle_pill = row()
            .id(id("mini-shuffle"))
            .size(24.0, 24.0)
            .radius(12.0)
            .no_shrink()
            .center()
            .bg(if shuffle_on { ACCENT.with_alpha(0.24) } else { Color::WHITE.with_alpha(0.09) })
            .child(icon("shuffle", 11.5, if shuffle_on { *ACCENT } else { Color::WHITE.with_alpha(0.85) }));
        let repeat_pill = row()
            .id(id("mini-repeat"))
            .size(24.0, 24.0)
            .radius(12.0)
            .no_shrink()
            .center()
            .bg(if repeat_mode != 0 { ACCENT.with_alpha(0.24) } else { Color::WHITE.with_alpha(0.09) })
            .child(icon(repeat_icon, 11.5, if repeat_mode != 0 { *ACCENT } else { Color::WHITE.with_alpha(0.85) }));

        items = items.child(
            row()
                .w_full()
                .no_shrink()
                .pad(8.0, 4.0, 3.0, 4.0)
                .align_center()
                .justify_between()
                .child(text_raw("Playing next".to_string(), bold(12.5, Color::WHITE).lines(1)))
                .child(row().gap(5.0).align_center().child(shuffle_pill).child(repeat_pill)),
        );
        for i in (cur_idx + 1)..q_len {
            items = items.child(build_row(shell, ui, i, false, false));
        }
    }

    items
}

fn q_text_btn<'a>(ui: &mut Ui, me: Id, label: &'static str, tint: Color) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.86);
    row()
        .id(me)
        .h(20.0)
        .px(5.0)
        .radius(6.0)
        .no_shrink()
        .center()
        .bg(Color::WHITE.with_alpha(0.08 + 0.10 * lit))
        .scale(press)
        .child(text_raw(label.to_string(), bold(10.0, tint).lines(1)))
}

fn q_action_btn<'a>(ui: &mut Ui, me: Id, glyph: &'static str, tint: Color) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.86);
    row()
        .id(me)
        .size(20.0, 20.0)
        .radius(6.0)
        .no_shrink()
        .center()
        .bg(Color::WHITE.with_alpha(0.12 * lit))
        .scale(press)
        .child(icon(glyph, 10.5, tint))
}

fn mini_icon_btn<'a, F>(ui: &mut Ui, me: Id, size: f32, glyph: F) -> El<'a>
where
    F: FnOnce(&mut Ui, Id) -> El<'a>,
{
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.88);
    let child = glyph(ui, me);
    row()
        .id(me)
        .size(size, size)
        .radius(size * 0.5)
        .no_shrink()
        .center()
        .bg(Color::WHITE.with_alpha(0.08 * lit))
        .scale(press)
        .child(child)
}

fn compact_bento<'a>(
    shell: &mut Shell,
    ui: &mut Ui,
    w: f32,
    body_h: f32,
    url: &str,
    scale: f32,
    anim: bool,
) -> El<'a> {
    let inner_w = (w - PAD * 2.0).max(120.0);
    let inner_h = (body_h - PAD * 2.0).max(120.0);
    let footer_h = 74.0;
    let art_h = (inner_h - footer_h - GAP).max(100.0);

    let art = artwork_tile(shell, ui, url, inner_w, art_h, scale, anim, MiniMode::Compact);

    let song = shell.current.clone();
    let (title, artist) = match &song {
        Some(s) => (s.title.clone(), s.artist_names()),
        None => (
            crate::i18n::tr_str("Nothing playing").to_string(),
            crate::i18n::tr_str("Pick a song").to_string(),
        ),
    };

    let footer = bento_card()
        .w_full()
        .h(footer_h)
        .no_shrink()
        .pad(8.0, 10.0, 8.0, 10.0)
        .gap(4.0)
        .justify_between()
        .child(
            col()
                .min_w(0.0)
                .gap(1.0)
                .child(text_raw(title, bold(13.0, *TEXT).lines(1)))
                .child(text_raw(artist, font(11.0, *TEXT_SECONDARY).lines(1))),
        )
        .child(seek_bar_with_times(shell, ui));

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(PAD, PAD, PAD, PAD)
        .gap(GAP)
        .child(art)
        .child(footer)
}

#[allow(clippy::too_many_arguments)]
fn artwork_tile<'a>(
    shell: &mut Shell,
    ui: &mut Ui,
    url: &str,
    w: f32,
    h: f32,
    scale: f32,
    anim: bool,
    mode: MiniMode,
) -> El<'a> {
    let art_id = id("mini-art");
    let cover = cover_fade::cover(ui, id("mini-cover"), url, anim, |u| {
        shell.images.get(&shell.backend, u, w.max(h), w.max(h), scale)
    });
    let corner = shell.theme.cover_corner(TILE_RADIUS, 18.0);
    let art_img = cover.stack(
        w,
        h,
        corner,
        row()
            .radius(corner)
            .center()
            .bg(Color::rgba(255.0 / 255.0, 255.0 / 255.0, 255.0 / 255.0, 0.04))
            .child(icon("music", 32.0, *TEXT_SECONDARY)),
    );

    let hovered = ui.pointer_in(art_id);
    let overlay_target = if hovered { 1.0 } else { 0.0 };
    let overlay = ui.anim(id("mini-art-overlay"), overlay_target, 0.18, Curve::Ease);
    let playing = shell.playing();
    let has_song = shell.current.is_some();
    // subtle hint of the play button when paused at rest; full controls on hover
    let play_alpha = if !playing { overlay.max(0.72) } else { overlay };

    let scrim = div()
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .bg(Color::BLACK.with_alpha(0.38 * overlay));

    // center transport cluster: Prev | solid white Play/Pause | Next
    let prev_btn = overlay_circle(ui, id("mini-prev"), 32.0, overlay, |ui, me| {
        skip_glyph(ui, me, true, ui.clicked(me), (14.0, 11.0), Color::WHITE)
    });
    let play_id = id("mini-play");
    let play_lit = hover(ui, play_id);
    let play_press = bounce(ui, play_id, 1.0, 0.90);
    let play_btn = row()
        .id(play_id)
        .size(44.0, 44.0)
        .radius(22.0)
        .center()
        .bg(Color::WHITE.with_alpha(0.94 + 0.06 * play_lit))
        .scale(play_press * (0.92 + 0.08 * play_alpha))
        .opacity(play_alpha)
        .child(play_glyph(ui, play_id, playing, (16.0, 18.0), Color::hex(0x111114)));
    let next_btn = overlay_circle(ui, id("mini-next"), 32.0, overlay, |ui, me| {
        skip_glyph(ui, me, false, ui.clicked(me), (14.0, 11.0), Color::WHITE)
    });

    let center_controls = row()
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .gap(8.0)
        .opacity(if has_song { 1.0 } else { 0.45 })
        .child(prev_btn)
        .child(play_btn)
        .child(next_btn);

    // corner chips: top-right = toggle compact/lyrics, bottom-left = like, bottom-right = mute/volume
    let mode_icon = match mode {
        MiniMode::Lyrics => "album",
        MiniMode::Compact => "lyrics",
    };
    let mode_chip = corner_chip(ui, id("mini-mode"), mode_icon, Color::WHITE, overlay)
        .absolute(Some(7.0), Some(7.0), None, None);

    let liked = shell.current_liked();
    let like_icon = if liked { "heartFilled" } else { "heart" };
    let like_color = if liked { *ACCENT } else { Color::WHITE };
    let like_chip = corner_chip(ui, id("mini-like"), like_icon, like_color, if liked { overlay.max(0.85) } else { overlay })
        .absolute(None, None, Some(7.0), Some(7.0));

    let muted = shell.shown_volume() <= 0.001;
    let vol_icon = if muted { "mute" } else { "volume" };
    let vol_chip = corner_chip(ui, id("mini-mute"), vol_icon, if muted { *ACCENT } else { Color::WHITE }, if muted { overlay.max(0.85) } else { overlay })
        .absolute(None, Some(7.0), Some(7.0), None);

    div()
        .id(art_id)
        .size(w, h)
        .no_shrink()
        .radius(TILE_RADIUS)
        .stroke(1.0, TILE_STROKE)
        .clip()
        .child(art_img)
        .child(scrim)
        .child(center_controls)
        .child(mode_chip)
        .child(like_chip)
        .child(vol_chip)
}

fn overlay_circle<'a, F>(ui: &mut Ui, me: Id, size: f32, alpha: f32, glyph: F) -> El<'a>
where
    F: FnOnce(&mut Ui, Id) -> El<'a>,
{
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.88);
    let child = glyph(ui, me);
    row()
        .id(me)
        .size(size, size)
        .radius(size * 0.5)
        .center()
        .bg(CHIP_BG.lerp(Color::BLACK.with_alpha(0.78), lit))
        .scale(press)
        .opacity(alpha)
        .child(child)
}

fn corner_chip<'a>(ui: &mut Ui, me: Id, name: &'static str, tint: Color, alpha: f32) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.88);
    row()
        .id(me)
        .size(26.0, 26.0)
        .radius(13.0)
        .center()
        .bg(CHIP_BG.lerp(Color::BLACK.with_alpha(0.82), lit))
        .stroke(1.0, Color::WHITE.with_alpha(0.12 * alpha))
        .scale(press)
        .opacity(alpha)
        .child(icon(name, 12.5, tint.with_alpha(0.92 + 0.08 * lit)))
}

fn seek_bar_with_times<'a>(shell: &Shell, ui: &mut Ui) -> El<'a> {
    let has_song = shell.current.is_some();
    let duration = shell.duration();
    let position = shell.position();
    let progress = if duration > 0.0 { (position / duration) as f32 } else { 0.0 };

    let seek = id("mini-seek");
    let lit = hover(ui, seek).max(if ui.dragging(seek) { 1.0 } else { 0.0 });
    let track_h = 3.5 + 1.5 * lit;
    let frac = progress.clamp(0.0, 1.0);

    let thumb_size = 9.0 + 2.0 * lit;
    let bar = div()
        .id(seek)
        .w_full()
        .h(14.0)
        .child(
            div()
                .absolute(Some((14.0 - track_h) * 0.5), Some(0.0), None, Some(0.0))
                .h(track_h)
                .radius(track_h * 0.5)
                .bg(Color::WHITE.with_alpha(0.20))
                .clip()
                .child(
                    div()
                        .absolute(Some(0.0), None, Some(0.0), Some(0.0))
                        .w_pct(frac)
                        .bg(Color::WHITE.with_alpha(0.95)),
                ),
        )
        .child(
            div()
                .absolute(Some((14.0 - thumb_size) * 0.5), None, None, Some(0.0))
                .w_pct(frac)
                .h(thumb_size)
                .child(
                    div()
                        .absolute(Some(0.0), Some(-thumb_size * 0.5), None, None)
                        .size(thumb_size, thumb_size)
                        .radius(thumb_size * 0.5)
                        .bg(Color::WHITE)
                        .opacity(if has_song { 0.90 + 0.10 * lit } else { 0.0 }),
                ),
        );

    let times = row()
        .w_full()
        .justify_between()
        .child(text_raw(if has_song { clock(position) } else { "0:00".to_string() }, font(10.5, *TEXT_TERTIARY).lines(1)))
        .child(text_raw(if duration > 0.0 { clock(duration) } else { "0:00".to_string() }, font(10.5, *TEXT_TERTIARY).lines(1)));

    col().w_full().gap(1.0).child(bar).child(times)
}

fn lyrics_body<'a>(shell: &Shell, ui: &mut Ui, body_h: f32, lyric_motion: &mut LyricMotion, time: f32) -> El<'a> {
    let scroll_id = id("mini-lyrics-scroll");
    let mut card = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pad(12.0, 14.0, 12.0, 14.0)
        .scroll_y(scroll_id);

    match &shell.lyrics {
        LyricsState::Finding => {
            card = card.child(
                row()
                    .w_full()
                    .center()
                    .child(text_raw(crate::i18n::tr_str("Loading lyrics…").to_string(), font(12.5, *TEXT_TERTIARY).lines(1))),
            );
        }
        LyricsState::Nothing | LyricsState::Missing => {
            card = card.child(
                row()
                    .w_full()
                    .center()
                    .gap(6.0)
                    .child(icon("lyrics", 13.0, *TEXT_TERTIARY))
                    .child(text_raw(crate::i18n::tr_str("No lyrics available").to_string(), font(12.5, *TEXT_TERTIARY).lines(1))),
            );
        }
        LyricsState::Found(found) => {
            let lines: Vec<&mochy_core::lyrics::models::LyricLine> = found
                .lines
                .iter()
                .filter(|l| !l.text.trim().is_empty())
                .collect();
            if lines.is_empty() {
                card = card.child(
                    row()
                        .w_full()
                        .center()
                        .child(icon("music", 16.0, *TEXT_TERTIARY)),
                );
            } else if !found.is_synced {
                let mut col_lines = col().w_full().gap(5.0).justify_center();
                for (i, line) in lines.iter().take(4).enumerate() {
                    let alpha = if i == 0 { 0.85 } else if i == 1 { 0.55 } else { 0.30 };
                    col_lines = col_lines.child(text_raw(line.text.clone(), font(13.0, TEXT.with_alpha(alpha)).lines(1)));
                }
                card = card.child(col_lines);
            } else {
                let pos = shell.position();
                let active_sz = super::settings_prefs::mini_lyrics_font_size(&shell.settings);
                let side_sz = (active_sz * 0.83).max(10.0);
                let far_sz = (active_sz * 0.76).max(9.5);
                let active = lyrics::sung_line(&shell.lyrics, pos).unwrap_or(0);
                let active_text = lines.get(active).map(|l| l.text.trim().to_string()).unwrap_or_default();
                let line_changed = lyric_motion.active_idx != Some(active);
                let (slide, _) = lyric_motion.update(Some(active), &active_text, time);
                lyric_motion.prev_text = active_text;
                // auto-scroll the active lyric line into view (paused briefly if the user scrolled manually)
                if !ui.scrolled_recently(scroll_id, 3.0) && (line_changed || ui.frame() <= 2) {
                    let est_line_h = active_sz * 1.65 + (active_sz * 0.50).clamp(6.0, 11.0);
                    let target_y = (active as f32 * est_line_h - (body_h * 0.32)).max(0.0);
                    ui.scroll_to(scroll_id, target_y);
                }
                let mut col_lines = col()
                    .w_full()
                    .gap((active_sz * 0.50).clamp(6.0, 11.0))
                    .offset(0.0, 8.0 * (1.0 - slide));

                // show all lines in a scrollable column so the user can freely scroll lyrics in the mini player
                for i in 0..lines.len() {
                    let offset = i as i32 - active as i32;
                    let line_id = id_at("mini-lyric", i);
                    let lit = hover(ui, line_id);
                    let el = if offset == 0 {
                        let next_t = lines.get(i + 1).map(|l| l.time);
                        let active_child = if super::settings_prefs::mini_karaoke(&shell.settings) {
                            karaoke_line(lines[i], next_t, pos, active_sz, true, false)
                        } else {
                            text_raw(lines[i].text.clone(), bold(active_sz, Color::WHITE).align(Align::Left)).wrap()
                        };
                        row()
                            .id(line_id)
                            .w_full()
                            .opacity(0.65 + 0.35 * slide)
                            .child(active_child)
                    } else {
                        let (size, color) = match offset {
                            -1 => (side_sz, Color::WHITE.with_alpha(0.32 + 0.30 * lit)),
                            1 => (side_sz, Color::WHITE.with_alpha(0.46 + 0.28 * lit)),
                            _ => (far_sz, Color::WHITE.with_alpha(0.20 + 0.24 * lit)),
                        };
                        row()
                            .id(line_id)
                            .w_full()
                            .child(text_raw(lines[i].text.clone(), font(size, color).align(Align::Left)).wrap())
                    };
                    col_lines = col_lines.child(el);
                }
                card = card.child(col_lines);
            }
        }
    }

    card
}

// draws an active lyric line with smooth word-by-word karaoke fill (or a line-level sweep when word timings aren't present)
fn karaoke_line<'a>(
    line: &mochy_core::lyrics::models::LyricLine,
    _next_time: Option<f64>,
    pos: f64,
    size: f32,
    is_bold: bool,
    centered: bool,
) -> El<'a> {
    let align = if centered { Align::Center } else { Align::Left };
    let make_style = |color: Color| {
        if is_bold {
            bold(size, color).lines(1).align(align)
        } else {
            font(size, color).lines(1).align(align)
        }
    };

    if !line.words.is_empty() {
        let mut container = row().w_full().align_center();
        if centered {
            container = container.justify_center();
        } else {
            // wrap gracefully onto the next line in the expanded mini player so full lyrics are always visible
            container = container.wrap();
        }
        let max_words = if centered { 12 } else { 40 };
        for w in line.words.iter().take(max_words) {
            let text_str = if w.space_after {
                format!("{} ", w.text)
            } else {
                w.text.clone()
            };
            let dur = (w.end - w.start).max(0.05);
            let frac = ((pos - w.start) / dur).clamp(0.0, 1.0) as f32;
            let lit = 0.38 + 0.62 * frac;
            let scale = if frac > 0.0 && frac < 1.0 { 1.0 + 0.03 * (frac * std::f32::consts::PI).sin() } else { 1.0 };
            container = container.child(
                div()
                    .no_shrink()
                    .scale(scale)
                    .child(text_raw(text_str, make_style(Color::WHITE.with_alpha(lit)))),
            );
        }
        return container;
    }

    // line-synced lyrics without word timings: show the crisp full active line (wraps cleanly with zero truncation)
    let txt = line.text.trim().to_string();
    if centered {
        let style = if is_bold { bold(size, Color::WHITE).lines(1).align(align) } else { font(size, Color::WHITE).lines(1).align(align) };
        text_raw(txt, style)
    } else {
        let style = if is_bold { bold(size, Color::WHITE).align(align) } else { font(size, Color::WHITE).align(align) };
        text_raw(txt, style).wrap()
    }
}

fn bento_card<'a>() -> El<'a> {
    col()
        .radius(TILE_RADIUS)
        .bg(TILE_BG)
        .stroke(1.0, TILE_STROKE)
}

fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn notch_expands_on_hover_and_morphs_smoothly_to_one() {
        let mut n = NotchState { docked: true, expanded: false, morph: 0.0, ..Default::default() };
        assert!(n.on_pointer_inside(true));
        assert!(n.expanded);
        assert!(n.leave_at.is_none());

        for _ in 0..120 {
            n.step_spring(1.0 / 60.0, 340.0);
        }
        assert!((n.morph - 1.0).abs() < 0.02, "expected morph ~1.0, got {}", n.morph);
    }

    #[test]
    fn spurious_cursor_left_while_real_cursor_inside_never_collapses() {
        let mut n = NotchState { docked: true, expanded: true, morph: 1.0, ..Default::default() };
        let t0 = Instant::now();
        n.on_pointer_outside(t0, false);
        let t1 = t0 + Duration::from_secs(5);
        // real OS cursor is physically inside -> must NOT collapse and must clear leave_at
        let changed = n.tick_collapse(t1, Duration::from_millis(320), true, Some(true), false);
        assert!(!changed);
        assert!(n.expanded);
        assert!(n.leave_at.is_none());
    }

    #[test]
    fn real_cursor_outside_collapses_after_delay_and_cancels_on_reenter() {
        let mut n = NotchState { docked: true, expanded: true, morph: 1.0, ..Default::default() };
        let t0 = Instant::now();
        n.on_pointer_outside(t0, false);
        // before delay: stays expanded
        assert!(!n.tick_collapse(t0 + Duration::from_millis(200), Duration::from_millis(320), true, Some(false), false));
        assert!(n.expanded);
        // re-enter cancels collapse
        n.on_pointer_inside(true);
        assert!(!n.tick_collapse(t0 + Duration::from_millis(900), Duration::from_millis(320), true, Some(false), false));
        assert!(n.expanded);
        // leave again and pass delay -> collapses
        let t2 = t0 + Duration::from_secs(1);
        n.on_pointer_outside(t2, false);
        assert!(n.tick_collapse(t2 + Duration::from_millis(330), Duration::from_millis(320), true, Some(false), false));
        assert!(!n.expanded);
    }

    #[test]
    fn collapsed_notch_opens_when_real_cursor_detected_inside_after_track_change() {
        let mut n = NotchState { docked: true, expanded: false, morph: 0.0, notch_w: 300.0, ..Default::default() };
        // simulate next song changing width while cursor is physically over the notch (no CursorMoved fired)
        n.step_spring(0.016, 480.0);
        assert_eq!(n.notch_w, 480.0);
        let changed = n.tick_collapse(Instant::now(), Duration::from_millis(320), true, Some(true), false);
        assert!(changed);
        assert!(n.expanded);
    }

    #[test]
    fn spring_is_stable_under_extreme_dt_and_nan() {
        let mut n = NotchState { docked: true, expanded: true, morph: 0.0, morph_vel: 50.0, ..Default::default() };
        n.step_spring(f32::NAN, 400.0);
        assert!(n.morph.is_finite());
        n.step_spring(10.0, 400.0);
        assert!(n.morph.is_finite() && n.morph >= -0.02 && n.morph <= 1.04);
        for _ in 0..120 {
            n.step_spring(1.0 / 60.0, 400.0);
        }
        assert!((n.morph - 1.0).abs() < 0.02);
    }

    #[test]
    fn never_collapses_while_dragging_seek_or_queue() {
        let mut n = NotchState { docked: true, expanded: true, morph: 1.0, ..Default::default() };
        let t0 = Instant::now();
        n.on_pointer_outside(t0, true);
        assert!(n.leave_at.is_none());
        assert!(!n.tick_collapse(t0 + Duration::from_secs(10), Duration::from_millis(150), true, Some(false), true));
        assert!(n.expanded);
    }

    #[test]
    fn hover_disabled_does_not_auto_expand() {
        let mut n = NotchState { docked: true, expanded: false, morph: 0.0, ..Default::default() };
        assert!(!n.on_pointer_inside(false));
        assert!(!n.expanded);
        assert!(!n.tick_collapse(Instant::now(), Duration::from_millis(150), false, Some(true), false));
        assert!(!n.expanded);
    }

    #[test]
    fn rapid_enter_leave_flicks_never_get_stuck() {
        let mut n = NotchState { docked: true, expanded: false, morph: 0.0, ..Default::default() };
        let mut now = Instant::now();
        for i in 0..50 {
            if i % 2 == 0 {
                n.on_pointer_inside(true);
            } else {
                n.on_pointer_outside(now, false);
            }
            n.step_spring(1.0 / 60.0, 320.0 + (i as f32) * 3.0);
            now += Duration::from_millis(16);
        }
        n.on_pointer_inside(true);
        for _ in 0..120 {
            n.step_spring(1.0 / 60.0, 420.0);
        }
        assert!(n.expanded);
        assert!((n.morph - 1.0).abs() < 0.02);
    }

    #[test]
    fn real_cursor_outside_without_cursor_left_event_still_collapses() {
        let mut n = NotchState { docked: true, expanded: true, morph: 1.0, ..Default::default() };
        let t0 = Instant::now();
        // NO CursorLeft event fired at all — only tick_collapse observing real_cursor_inside == Some(false)
        assert!(!n.tick_collapse(t0, Duration::from_millis(320), true, Some(false), false));
        assert!(n.leave_at.is_some());
        assert!(n.expanded);
        assert!(n.tick_collapse(t0 + Duration::from_millis(340), Duration::from_millis(320), true, Some(false), false));
        assert!(!n.expanded);
        assert!(n.leave_at.is_none());
    }

    #[test]
    fn estimate_lyric_px_handles_telugu_and_latin() {
        let en = estimate_lyric_px("Hello world", 12.5);
        let te = estimate_lyric_px("బహుమతి లాగా నిన్ను చూసుకుంటా", 12.5);
        assert!(te > en * 1.8, "expected Indic width ({te}) to be substantially wider than short Latin ({en})");
    }
}
