use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Style, Vec2, Visuals};
use std::sync::atomic::{AtomicBool, Ordering};

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);
static FOCUS_BAR_ENABLED: AtomicBool = AtomicBool::new(true);

#[inline]
pub fn focus_bar_enabled() -> bool {
    FOCUS_BAR_ENABLED.load(Ordering::Relaxed)
}

#[inline]
pub fn set_focus_bar_enabled(enabled: bool) {
    FOCUS_BAR_ENABLED.store(enabled, Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub background: Color32,
    pub surface: Color32,
    pub elevated: Color32,
    pub hover: Color32,
    pub row_even: Color32,
    pub row_odd: Color32,
    pub border: Color32,
    pub foreground: Color32,
    pub muted_foreground: Color32,
    pub dim_foreground: Color32,
    pub primary: Color32,
    pub primary_subtle: Color32,
    pub safe: Color32,
    pub warn: Color32,
    pub destructive: Color32,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct Spacing {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
}

#[derive(Debug, Clone)]
pub struct AppTheme {
    pub mode: ThemeMode,
    pub colors: ThemeColors,
    pub spacing: Spacing,
}

const DARK_COLORS: ThemeColors = ThemeColors {
    background: Color32::from_rgb(11, 13, 14),
    surface: Color32::from_rgb(19, 22, 25),
    elevated: Color32::from_rgb(27, 32, 36),
    hover: Color32::from_rgb(35, 42, 48),
    row_even: Color32::from_rgb(19, 22, 25),
    row_odd: Color32::from_rgb(23, 27, 31),
    border: Color32::from_rgb(34, 40, 46),
    foreground: Color32::from_rgb(243, 246, 249),
    muted_foreground: Color32::from_rgb(148, 160, 173),
    dim_foreground: Color32::from_rgb(99, 110, 123),
    primary: Color32::from_rgb(30, 215, 96),
    primary_subtle: Color32::from_rgb(17, 45, 28),
    safe: Color32::from_rgb(30, 215, 96),
    warn: Color32::from_rgb(251, 191, 36),
    destructive: Color32::from_rgb(255, 107, 107),
};

const LIGHT_COLORS: ThemeColors = ThemeColors {
    background: Color32::from_rgb(243, 246, 245),
    surface: Color32::from_rgb(255, 255, 255),
    elevated: Color32::from_rgb(237, 242, 240),
    hover: Color32::from_rgb(226, 234, 231),
    row_even: Color32::from_rgb(255, 255, 255),
    row_odd: Color32::from_rgb(247, 250, 249),
    border: Color32::from_rgb(216, 226, 222),
    foreground: Color32::from_rgb(15, 23, 26),
    muted_foreground: Color32::from_rgb(82, 96, 104),
    dim_foreground: Color32::from_rgb(124, 139, 148),
    primary: Color32::from_rgb(22, 163, 74),
    primary_subtle: Color32::from_rgb(220, 252, 231),
    safe: Color32::from_rgb(22, 163, 74),
    warn: Color32::from_rgb(217, 119, 6),
    destructive: Color32::from_rgb(225, 29, 72),
};

impl AppTheme {
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            colors: DARK_COLORS,
            spacing: Spacing {
                xs: 4.0,
                sm: 8.0,
                md: 12.0,
            },
        }
    }

    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            colors: LIGHT_COLORS,
            spacing: Spacing {
                xs: 4.0,
                sm: 8.0,
                md: 12.0,
            },
        }
    }
}

#[inline]
pub fn is_light_mode() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

#[inline]
pub fn colors() -> ThemeColors {
    if is_light_mode() {
        LIGHT_COLORS
    } else {
        DARK_COLORS
    }
}

#[inline]
pub fn bg_surface() -> Color32 {
    colors().surface
}

#[inline]
pub fn bg_elevated() -> Color32 {
    colors().elevated
}

#[inline]
pub fn row_even() -> Color32 {
    colors().row_even
}

#[inline]
pub fn row_odd() -> Color32 {
    colors().row_odd
}

#[inline]
pub fn border() -> Color32 {
    colors().border
}

#[inline]
pub fn text_primary() -> Color32 {
    colors().foreground
}

#[inline]
pub fn text_muted() -> Color32 {
    colors().muted_foreground
}

#[inline]
pub fn text_dim() -> Color32 {
    colors().dim_foreground
}

#[inline]
pub fn accent() -> Color32 {
    colors().primary
}

#[inline]
pub fn accent_subtle() -> Color32 {
    colors().primary_subtle
}

#[inline]
pub fn status_safe() -> Color32 {
    colors().safe
}

#[inline]
pub fn status_warn() -> Color32 {
    colors().warn
}

#[inline]
pub fn status_crit() -> Color32 {
    colors().destructive
}

pub fn apply_app_theme(ctx: &egui::Context, theme: &AppTheme) {
    LIGHT_MODE.store(theme.mode == ThemeMode::Light, Ordering::Relaxed);
    let c = &theme.colors;
    let mut style = Style::default();
    let mut visuals = match theme.mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };

    visuals.window_fill = c.background;
    visuals.panel_fill = c.background;
    visuals.faint_bg_color = c.surface;
    visuals.extreme_bg_color = c.elevated;

    visuals.widgets.noninteractive.bg_fill = c.surface;
    visuals.widgets.noninteractive.weak_bg_fill = c.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    let btn_border = if theme.mode == ThemeMode::Dark {
        Color32::from_rgb(44, 51, 59)
    } else {
        Color32::from_rgb(203, 213, 209)
    };
    let btn_fill = if theme.mode == ThemeMode::Dark {
        Color32::from_rgb(25, 30, 34)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    let btn_hover = if theme.mode == ThemeMode::Dark {
        Color32::from_rgb(35, 42, 48)
    } else {
        Color32::from_rgb(237, 242, 240)
    };

    visuals.widgets.inactive.bg_fill = btn_fill;
    visuals.widgets.inactive.weak_bg_fill = btn_fill;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, btn_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = btn_hover;
    visuals.widgets.hovered.weak_bg_fill = btn_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, c.primary);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = c.primary_subtle;
    visuals.widgets.active.weak_bg_fill = c.primary_subtle;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, c.primary);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = btn_hover;
    visuals.widgets.open.weak_bg_fill = btn_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, c.primary);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = c.primary_subtle;
    visuals.selection.stroke = Stroke::new(1.0, c.primary);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.window_margin = Margin::same(theme.spacing.md as i8);

    ctx.set_global_style(style);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnStyle {
    Primary,
    Secondary,
    Ghost,
    Accent,
    Safe,
    Danger,
}

fn btn_palette(style: BtnStyle) -> (Color32, Color32, Color32) {
    let light = is_light_mode();
    let c = colors();
    match (style, light) {
        (BtnStyle::Primary, false) => (
            Color32::from_rgb(30, 215, 96),
            Color32::from_rgb(30, 215, 96),
            Color32::from_rgb(7, 26, 14),
        ),
        (BtnStyle::Primary, true) => (
            Color32::from_rgb(22, 163, 74),
            Color32::from_rgb(21, 128, 61),
            Color32::WHITE,
        ),
        (BtnStyle::Secondary, false) => (
            Color32::from_rgb(26, 31, 35),
            Color32::from_rgb(45, 53, 60),
            c.foreground,
        ),
        (BtnStyle::Secondary, true) => (
            Color32::WHITE,
            Color32::from_rgb(203, 213, 209),
            c.foreground,
        ),
        (BtnStyle::Ghost, false) => (
            Color32::TRANSPARENT,
            Color32::from_rgb(38, 45, 52),
            c.muted_foreground,
        ),
        (BtnStyle::Ghost, true) => (
            Color32::TRANSPARENT,
            Color32::from_rgb(220, 228, 224),
            c.muted_foreground,
        ),
        (BtnStyle::Accent, false) => (
            Color32::from_rgb(17, 45, 28),
            Color32::from_rgba_unmultiplied(30, 215, 96, 145),
            Color32::from_rgb(74, 222, 128),
        ),
        (BtnStyle::Accent, true) => (
            Color32::from_rgb(236, 253, 245),
            Color32::from_rgba_unmultiplied(22, 163, 74, 140),
            Color32::from_rgb(21, 128, 61),
        ),
        (BtnStyle::Safe, false) => (
            Color32::from_rgb(16, 43, 29),
            Color32::from_rgba_unmultiplied(30, 215, 96, 150),
            Color32::from_rgb(74, 222, 128),
        ),
        (BtnStyle::Safe, true) => (
            Color32::from_rgb(236, 253, 245),
            Color32::from_rgba_unmultiplied(22, 163, 74, 150),
            Color32::from_rgb(21, 128, 61),
        ),
        (BtnStyle::Danger, false) => (
            Color32::from_rgb(46, 22, 24),
            Color32::from_rgba_unmultiplied(255, 107, 107, 150),
            Color32::from_rgb(255, 135, 135),
        ),
        (BtnStyle::Danger, true) => (
            Color32::from_rgb(254, 242, 242),
            Color32::from_rgba_unmultiplied(225, 29, 72, 145),
            Color32::from_rgb(190, 18, 60),
        ),
    }
}

pub fn styled_btn(
    ui: &mut egui::Ui,
    label: &str,
    style: BtnStyle,
    enabled: bool,
    height: f32,
    text_size: f32,
    radius: u8,
) -> egui::Response {
    let (fill, stroke, text_col) = btn_palette(style);
    let c = colors();
    let fg = if enabled { text_col } else { c.dim_foreground };
    let bg = if enabled { fill } else { Color32::TRANSPARENT };
    let border_col = if enabled { stroke } else { c.border };
    let mut text = RichText::new(label).size(text_size).color(fg);
    if matches!(style, BtnStyle::Primary) {
        text = text.strong();
    }
    ui.add_enabled(
        enabled,
        egui::Button::new(text)
            .fill(bg)
            .stroke(Stroke::new(1.0, border_col))
            .corner_radius(CornerRadius::same(radius))
            .min_size(Vec2::new(0.0, height)),
    )
}

#[inline]
pub fn row_btn(ui: &mut egui::Ui, label: &str, style: BtnStyle, enabled: bool) -> egui::Response {
    styled_btn(ui, label, style, enabled, 23.0, 11.5, 7)
}

#[inline]
pub fn toolbar_btn(ui: &mut egui::Ui, label: &str, style: BtnStyle, enabled: bool) -> egui::Response {
    styled_btn(ui, label, style, enabled, 28.0, 12.0, 14)
}

pub fn hero_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    primary_emerald: bool,
    enabled: bool,
) -> egui::Response {
    let light = is_light_mode();
    let (fill, stroke, text_col) = if primary_emerald {
        if enabled {
            (
                Color32::from_rgb(30, 215, 96),
                Color32::from_rgb(30, 215, 96),
                Color32::from_rgb(7, 26, 14),
            )
        } else {
            (
                Color32::from_rgb(190, 204, 196),
                Color32::from_rgb(190, 204, 196),
                Color32::from_rgb(90, 102, 95),
            )
        }
    } else if light {
        // Light mode hero card is inverted dark (#121619)
        (
            Color32::TRANSPARENT,
            Color32::from_rgb(70, 82, 90),
            Color32::from_rgb(240, 245, 248),
        )
    } else {
        // Dark mode hero card is crisp white (#FFFFFF)
        (
            Color32::WHITE,
            Color32::from_rgb(212, 220, 226),
            Color32::from_rgb(15, 23, 26),
        )
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).size(12.5).strong().color(text_col))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(17))
            .min_size(Vec2::new(112.0, 34.0)),
    )
}

pub fn status_badge(ui: &mut egui::Ui, label: &str, color: Color32) -> egui::Response {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26);
    let stroke = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90);
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                ui.painter().circle_filled(dot_r.center(), 2.5, color);
                ui.label(RichText::new(label).size(11.0).color(color));
            });
        })
        .response
}

pub fn card_frame() -> egui::Frame {
    let c = colors();
    egui::Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(16, 14))
}

pub fn hero_card_frame() -> egui::Frame {
    if is_light_mode() {
        egui::Frame::new()
            .fill(Color32::from_rgb(18, 22, 25))
            .stroke(Stroke::new(1.0, Color32::from_rgb(34, 40, 46)))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::symmetric(18, 16))
    } else {
        egui::Frame::new()
            .fill(Color32::WHITE)
            .stroke(Stroke::new(1.0, Color32::from_rgb(229, 235, 232)))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::symmetric(18, 16))
    }
}

pub fn section_header(ui: &mut egui::Ui, title: &str, subtitle: Option<&str>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(title)
                .size(16.0)
                .strong()
                .color(text_primary()),
        );
        if let Some(sub) = subtitle {
            ui.label(RichText::new(sub).size(12.0).color(text_muted()));
        }
    });
}

pub fn kpi_tile(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    detail: Option<&str>,
    value_color: Option<Color32>,
) -> egui::Response {
    let c = colors();
    let resp = egui::Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(label.to_uppercase())
                    .size(10.5)
                    .strong()
                    .color(c.dim_foreground),
            );
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    RichText::new(value)
                        .size(17.5)
                        .strong()
                        .color(value_color.unwrap_or(c.foreground)),
                )
                .truncate(),
            )
            .on_hover_text(value);
            if let Some(d) = detail {
                ui.add_space(1.0);
                ui.add(
                    egui::Label::new(RichText::new(d).size(11.0).color(c.muted_foreground))
                        .truncate(),
                )
                .on_hover_text(d);
            }
        });
    resp.response.interact(Sense::click())
}

pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.0, color);
}

pub fn estimated_loading_pct(started: std::time::Instant, expected_ms: f32) -> u8 {
    let t = started.elapsed().as_secs_f32() * 1000.0;
    let frac = 1.0 - (-t / expected_ms.max(100.0)).exp();
    (frac * 95.0).round().clamp(1.0, 95.0) as u8
}

pub fn loading_bar(ui: &mut egui::Ui, percent: u8, title: &str, detail: Option<&str>) {
    let pct = percent.min(100);
    let fill_color = if pct >= 100 { status_safe() } else { accent() };
    let c = colors();

    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        let row_w = ui.available_width();
        let pct_w = 42.0;
        let left_w = (row_w - pct_w - ui.spacing().item_spacing.x).max(80.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(left_w);
                    ui.set_max_width(left_w);
                    ui.label(RichText::new(title).size(11.5).strong().color(c.foreground));
                    if let Some(d) = detail
                        && !d.trim().is_empty()
                    {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("· {}", d.trim()))
                                    .size(11.0)
                                    .color(c.muted_foreground),
                            )
                            .truncate(),
                        )
                        .on_hover_text(d);
                    }
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(pct_w, 18.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_min_width(pct_w);
                    ui.label(
                        RichText::new(format!("{pct:>3}%"))
                            .size(11.5)
                            .strong()
                            .monospace()
                            .color(fill_color),
                    );
                },
            );
        });

        ui.add_space(3.0);
        let track_w = ui.available_width().max(40.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(track_w, 6.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), c.elevated);
        if pct > 0 {
            let mut filled = rect;
            filled.set_width((rect.width() * (f32::from(pct) / 100.0)).max(4.0));
            ui.painter()
                .rect_filled(filled, CornerRadius::same(3), fill_color);
        }
    });
}

pub fn truncate_middle(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 8 {
        return s.to_string();
    }
    let keep_left = (max_chars - 3) / 2;
    let keep_right = max_chars - 3 - keep_left;
    let left: String = s.chars().take(keep_left).collect();
    let right: String = s.chars().skip(count - keep_right).collect();
    format!("{left}...{right}")
}

pub fn table_header_frame() -> egui::Frame {
    let c = colors();
    egui::Frame::new()
        .fill(c.elevated)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 7))
}

pub fn donut_gauge(
    ui: &mut egui::Ui,
    diameter: f32,
    ratio: f32,
    ring_color: Color32,
    center_text: &str,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    let p = ui.painter();
    let c = colors();
    let center = rect.center();
    let stroke_w = (diameter * 0.12).clamp(5.0, 8.0);
    let radius = (diameter - stroke_w) * 0.5;
    let frac = ratio.clamp(0.0, 1.0);

    p.circle_stroke(center, radius, Stroke::new(stroke_w, c.elevated));

    if frac > 0.01 {
        let segs = ((frac * 56.0).ceil() as usize).max(2);
        let start = -std::f32::consts::FRAC_PI_2;
        let span = std::f32::consts::TAU * frac;
        let pts: Vec<egui::Pos2> = (0..=segs)
            .map(|i| {
                let a = start + span * (i as f32 / segs as f32);
                egui::Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
            p.circle_filled(first, stroke_w * 0.5, ring_color);
            p.circle_filled(last, stroke_w * 0.5, ring_color);
        }
        p.add(egui::Shape::line(pts, Stroke::new(stroke_w, ring_color)));
    }

    p.text(
        center,
        egui::Align2::CENTER_CENTER,
        center_text,
        egui::FontId::proportional((diameter * 0.21).clamp(11.0, 14.0)),
        c.foreground,
    );
}

pub fn focus_bar_toggle(ui: &mut egui::Ui) {
    let on = focus_bar_enabled();
    let label = if on { "Focus Bar: On" } else { "Focus Bar: Off" };
    let style = if on { BtnStyle::Accent } else { BtnStyle::Ghost };
    if toolbar_btn(ui, label, style, true)
        .on_hover_text("Highlight the hovered row end-to-end with an animated focus bar")
        .clicked()
    {
        set_focus_bar_enabled(!on);
    }
}

pub fn focus_bar_hud(
    ui: &mut egui::Ui,
    hovered_target: Option<(&str, &str, &str, bool)>,
) {
    let c = colors();
    let acc = accent();
    let (fill, stroke) = if hovered_target.is_some() {
        (
            accent_subtle(),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 145)),
        )
    } else {
        (c.surface, Stroke::new(1.0, c.border))
    };

    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some((name, size_str, full_path, is_folder)) = hovered_target {
                ui.horizontal(|ui| {
                    status_dot(ui, acc);
                    ui.label(
                        RichText::new("Focus ›")
                            .size(11.5)
                            .strong()
                            .color(acc),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(name)
                                .size(12.0)
                                .strong()
                                .color(c.foreground),
                        )
                        .truncate(),
                    );
                    ui.label(
                        RichText::new(format!("· {size_str}"))
                            .size(11.5)
                            .strong()
                            .monospace()
                            .color(acc),
                    );
                    let cue = if is_folder {
                        "Click to Drill · Scan live"
                    } else {
                        "Open in Explorer"
                    };
                    let right_reserve = if ui.available_width() > 360.0 { 165.0 } else { 10.0 };
                    let path_w = (ui.available_width() - right_reserve).max(0.0);
                    if path_w > 70.0 {
                        ui.allocate_ui_with_layout(
                            Vec2::new(path_w, 16.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_max_width(path_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("· {}", truncate_middle(full_path, 58)))
                                            .size(11.0)
                                            .color(c.muted_foreground),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(full_path);
                            },
                        );
                    }
                    if ui.available_width() >= 130.0 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(cue).size(11.0).color(c.muted_foreground));
                        });
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    status_dot(ui, c.dim_foreground);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Focus Bar active · Hover any row to highlight & track its actions across wide screens",
                            )
                            .size(11.5)
                            .color(c.muted_foreground),
                        )
                        .truncate(),
                    );
                });
            }
        });
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp_u8 = |x: u8, y: u8| -> u8 {
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        lerp_u8(a.r(), b.r()),
        lerp_u8(a.g(), b.g()),
        lerp_u8(a.b(), b.b()),
        lerp_u8(a.a(), b.a()),
    )
}

pub fn animated_focus_row(
    ui: &mut egui::Ui,
    row_id: egui::Id,
    base_fill: Color32,
    force_hover: bool,
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) -> (egui::Response, bool) {
    let prev_rect = ui.ctx().data_mut(|d| d.get_temp::<Rect>(row_id));
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    let hovered = force_hover
        || prev_rect.is_some_and(|r| pointer_pos.is_some_and(|p| r.intersect(ui.clip_rect()).contains(p)));
    let focus_on = focus_bar_enabled();
    let t = if force_hover {
        1.0
    } else {
        ui.ctx()
            .animate_bool_with_time(row_id.with("focus_t"), hovered, 0.14)
    };

    let c = colors();
    let acc = accent();
    let hover_fill = if focus_on {
        if is_light_mode() {
            Color32::from_rgb(230, 249, 238)
        } else {
            Color32::from_rgb(21, 41, 29)
        }
    } else if is_light_mode() {
        Color32::from_rgb(238, 244, 241)
    } else {
        Color32::from_rgb(26, 32, 36)
    };
    let fill = lerp_color(base_fill, hover_fill, t);
    let stroke = if t > 0.02 {
        let base_s = if focus_on { acc } else { c.border };
        let alpha = if focus_on {
            (155.0 * t).round() as u8
        } else {
            (120.0 * t).round() as u8
        };
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(base_s.r(), base_s.g(), base_s.b(), alpha),
        )
    } else {
        Stroke::NONE
    };

    let inner = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            add_contents(ui, t);
        });

    let rect = inner.response.rect;
    ui.ctx().data_mut(|d| d.insert_temp(row_id, rect));

    if focus_on && t > 0.02 {
        let bar_h = ((rect.height() - 10.0).max(8.0)) * t;
        let bar_r = Rect::from_center_size(
            egui::Pos2::new(rect.left() + 3.5, rect.center().y),
            Vec2::new(3.5, bar_h),
        );
        let alpha = (255.0 * t).round().clamp(0.0, 255.0) as u8;
        ui.painter().rect_filled(
            bar_r,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), alpha),
        );
    }

    (inner.response, hovered)
}

pub fn donut_kpi_card(
    ui: &mut egui::Ui,
    tag: &str,
    title: &str,
    value: &str,
    detail: &str,
    ratio: f32,
    ring_color: Color32,
) -> egui::Response {
    let c = colors();
    let resp = card_frame()
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(88.0);
            ui.horizontal(|ui| {
                let gauge_sz = 64.0;
                let left_w = (ui.available_width() - gauge_sz - 12.0).max(90.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 86.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(left_w);
                        ui.set_max_width(left_w);
                        ui.horizontal(|ui| {
                            let badge_bg =
                                Color32::from_rgba_unmultiplied(ring_color.r(), ring_color.g(), ring_color.b(), 30);
                            let (br, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            ui.painter().circle_filled(br.center(), 11.0, badge_bg);
                            ui.painter().text(
                                br.center(),
                                egui::Align2::CENTER_CENTER,
                                tag,
                                egui::FontId::proportional(9.5),
                                ring_color,
                            );
                            ui.label(RichText::new(title).size(12.5).color(c.muted_foreground));
                        });
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(value)
                                    .size(21.0)
                                    .strong()
                                    .color(c.foreground),
                            )
                            .truncate(),
                        )
                        .on_hover_text(value);
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(detail).size(11.0).color(c.muted_foreground),
                            )
                            .truncate(),
                        )
                        .on_hover_text(detail);
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pct_lbl = format!("{:.0}%", (ratio.clamp(0.0, 1.0) * 100.0).round());
                    donut_gauge(ui, gauge_sz, ratio, ring_color, &pct_lbl);
                });
            });
        })
        .response
        .interact(Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn area_trend_chart(
    ui: &mut egui::Ui,
    values: &[f32],
    x_labels: &[&str],
    peak_label: &str,
    height: f32,
) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let p = ui.painter();
    let c = colors();
    let pad_top = 22.0;
    let pad_bot = if x_labels.is_empty() { 8.0 } else { 20.0 };
    let pad_x = 10.0;
    let plot = Rect::from_min_max(
        egui::Pos2::new(rect.left() + pad_x, rect.top() + pad_top),
        egui::Pos2::new(rect.right() - pad_x, (rect.bottom() - pad_bot).max(rect.top() + pad_top + 16.0)),
    );

    // Subtle horizontal grid guidelines
    for t in [0.25f32, 0.55, 0.85] {
        let gy = egui::lerp(plot.top()..=plot.bottom(), t);
        p.line_segment(
            [egui::Pos2::new(plot.left(), gy), egui::Pos2::new(plot.right(), gy)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(c.border.r(), c.border.g(), c.border.b(), 140)),
        );
    }

    let pts_src: Vec<f32> = if values.len() >= 2 {
        values.iter().map(|v| v.clamp(0.05, 1.0)).collect()
    } else {
        vec![0.35, 0.52, 0.44, 0.82, 0.64, 0.48]
    };

    // Catmull-Rom-style smooth interpolation across 44 samples
    let samples = 44usize;
    let mut curve: Vec<egui::Pos2> = Vec::with_capacity(samples + 1);
    let n = pts_src.len();
    for s in 0..=samples {
        let u = s as f32 / samples as f32;
        let scaled = u * (n - 1) as f32;
        let i = (scaled.floor() as usize).min(n - 2);
        let t = scaled - i as f32;
        let smooth_t = t * t * (3.0 - 2.0 * t);
        let y_norm = pts_src[i] * (1.0 - smooth_t) + pts_src[i + 1] * smooth_t;
        let x = egui::lerp(plot.left()..=plot.right(), u);
        let y = egui::lerp(plot.bottom()..=plot.top(), y_norm);
        curve.push(egui::Pos2::new(x, y));
    }

    // Translucent emerald vertical gradient area fill
    let em = c.primary;
    let top_fill = Color32::from_rgba_unmultiplied(em.r(), em.g(), em.b(), 88);
    let bot_fill = Color32::from_rgba_unmultiplied(em.r(), em.g(), em.b(), 0);
    let mut mesh = egui::Mesh::default();
    for (idx, &pt) in curve.iter().enumerate() {
        let base_idx = (idx * 2) as u32;
        mesh.colored_vertex(pt, top_fill);
        mesh.colored_vertex(egui::Pos2::new(pt.x, plot.bottom()), bot_fill);
        if idx > 0 {
            mesh.add_triangle(base_idx - 2, base_idx - 1, base_idx);
            mesh.add_triangle(base_idx - 1, base_idx, base_idx + 1);
        }
    }
    p.add(egui::Shape::mesh(std::sync::Arc::new(mesh)));

    // Crisp smooth stroke on top
    p.add(egui::Shape::line(curve.clone(), Stroke::new(2.2, em)));

    // Peak highlight marker + floating callout badge
    if let Some(&peak_pt) = curve.iter().min_by(|a, b| a.y.total_cmp(&b.y)) {
        p.circle_filled(
            peak_pt,
            7.5,
            Color32::from_rgba_unmultiplied(em.r(), em.g(), em.b(), 55),
        );
        p.circle_filled(peak_pt, 4.0, Color32::WHITE);
        p.circle_stroke(peak_pt, 4.0, Stroke::new(2.0, em));

        if !peak_label.is_empty() {
            let galley = p.layout_no_wrap(
                peak_label.to_string(),
                egui::FontId::proportional(10.5),
                c.foreground,
            );
            let pill_w = galley.size().x + 12.0;
            let pill_h = 18.0;
            let px = (peak_pt.x - pill_w * 0.5).clamp(plot.left(), (plot.right() - pill_w).max(plot.left()));
            let py = (peak_pt.y - pill_h - 6.0).max(rect.top());
            let pill_r = Rect::from_min_size(egui::Pos2::new(px, py), Vec2::new(pill_w, pill_h));
            p.rect(
                pill_r,
                CornerRadius::same(9),
                c.elevated,
                Stroke::new(1.0, em.linear_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
            p.galley(
                egui::Pos2::new(pill_r.left() + 6.0, pill_r.center().y - galley.size().y * 0.5),
                galley,
                c.foreground,
            );
        }
    }

    if !x_labels.is_empty() {
        let count = x_labels.len();
        for (i, lbl) in x_labels.iter().enumerate() {
            let u = if count == 1 { 0.5 } else { i as f32 / (count - 1) as f32 };
            let x = egui::lerp(plot.left() + 8.0..=plot.right() - 8.0, u);
            p.text(
                egui::Pos2::new(x, rect.bottom() - 8.0),
                egui::Align2::CENTER_CENTER,
                *lbl,
                egui::FontId::proportional(10.5),
                c.dim_foreground,
            );
        }
    }
}

pub fn capsule_bar_chart(
    ui: &mut egui::Ui,
    items: &[(&str, f32)],
    peak_label: &str,
    height: f32,
) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    if items.is_empty() {
        return;
    }
    let p = ui.painter();
    let c = colors();
    let n = items.len().min(7);
    let slice = &items[..n];
    let peak_idx = slice
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let pad_top = 20.0;
    let pad_bot = 16.0;
    let bar_zone = Rect::from_min_max(
        egui::Pos2::new(rect.left() + 6.0, rect.top() + pad_top),
        egui::Pos2::new(rect.right() - 6.0, (rect.bottom() - pad_bot).max(rect.top() + pad_top + 14.0)),
    );
    let col_w = bar_zone.width() / n as f32;
    let cap_w = (col_w * 0.48).clamp(10.0, 18.0);
    let peak_color = if is_light_mode() {
        Color32::from_rgb(15, 23, 26)
    } else {
        Color32::WHITE
    };

    for (i, &(label, ratio)) in slice.iter().enumerate() {
        let cx = bar_zone.left() + col_w * (i as f32 + 0.5);
        // Subtle stem guide
        let stem = Rect::from_center_size(
            egui::Pos2::new(cx, bar_zone.center().y),
            Vec2::new(3.0, bar_zone.height()),
        );
        p.rect_filled(stem, CornerRadius::same(2), c.elevated);

        let bar_h = (bar_zone.height() * ratio.clamp(0.08, 1.0)).max(10.0);
        let cap = Rect::from_min_max(
            egui::Pos2::new(cx - cap_w * 0.5, bar_zone.bottom() - bar_h),
            egui::Pos2::new(cx + cap_w * 0.5, bar_zone.bottom()),
        );
        let is_peak = i == peak_idx;
        let fill = if is_peak { peak_color } else { c.primary };
        p.rect_filled(cap, CornerRadius::same((cap_w * 0.5).round() as u8), fill);

        if is_peak && !peak_label.is_empty() {
            let dot_c = egui::Pos2::new(cx, cap.top() + 5.5);
            p.circle_filled(dot_c, 2.5, c.primary);
            let pill_y = (cap.top() - 18.0).max(rect.top());
            let galley = p.layout_no_wrap(
                peak_label.to_string(),
                egui::FontId::proportional(10.0),
                c.foreground,
            );
            let pw = galley.size().x + 10.0;
            let px = (cx - pw * 0.5).clamp(rect.left(), (rect.right() - pw).max(rect.left()));
            let pr = Rect::from_min_size(egui::Pos2::new(px, pill_y), Vec2::new(pw, 16.0));
            p.rect(
                pr,
                CornerRadius::same(8),
                c.elevated,
                Stroke::new(1.0, c.border),
                egui::StrokeKind::Inside,
            );
            p.galley(
                egui::Pos2::new(pr.left() + 5.0, pr.center().y - galley.size().y * 0.5),
                galley,
                c.foreground,
            );
        }

        if !label.is_empty() {
            p.text(
                egui::Pos2::new(cx, rect.bottom() - 6.0),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(9.5),
                c.dim_foreground,
            );
        }
    }
}

pub fn table_cell(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    right_align: bool,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let layout = if right_align {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    ui.allocate_ui_with_layout(Vec2::new(width, height), layout, |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
        add_contents(ui);
    });
}
