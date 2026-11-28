use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Style, Vec2, Visuals};
use std::sync::atomic::{AtomicBool, Ordering};

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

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
    background: Color32::from_rgb(13, 15, 19),
    surface: Color32::from_rgb(20, 23, 29),
    elevated: Color32::from_rgb(28, 32, 40),
    hover: Color32::from_rgb(36, 41, 52),
    row_even: Color32::from_rgb(17, 19, 24),
    row_odd: Color32::from_rgb(22, 25, 31),
    border: Color32::from_rgb(40, 45, 56),
    foreground: Color32::from_rgb(236, 239, 244),
    muted_foreground: Color32::from_rgb(152, 160, 176),
    dim_foreground: Color32::from_rgb(104, 112, 128),
    primary: Color32::from_rgb(59, 130, 246),
    primary_subtle: Color32::from_rgb(26, 44, 74),
    safe: Color32::from_rgb(52, 211, 153),
    warn: Color32::from_rgb(245, 158, 11),
    destructive: Color32::from_rgb(239, 68, 68),
};

const LIGHT_COLORS: ThemeColors = ThemeColors {
    background: Color32::from_rgb(244, 246, 250),
    surface: Color32::from_rgb(255, 255, 255),
    elevated: Color32::from_rgb(238, 242, 247),
    hover: Color32::from_rgb(226, 232, 240),
    row_even: Color32::from_rgb(255, 255, 255),
    row_odd: Color32::from_rgb(248, 250, 252),
    border: Color32::from_rgb(214, 222, 233),
    foreground: Color32::from_rgb(15, 23, 42),
    muted_foreground: Color32::from_rgb(71, 85, 105),
    dim_foreground: Color32::from_rgb(100, 116, 139),
    primary: Color32::from_rgb(37, 99, 235),
    primary_subtle: Color32::from_rgb(219, 234, 254),
    safe: Color32::from_rgb(16, 148, 105),
    warn: Color32::from_rgb(202, 110, 4),
    destructive: Color32::from_rgb(214, 38, 38),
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
pub fn colors() -> ThemeColors {
    if LIGHT_MODE.load(Ordering::Relaxed) {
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
        Color32::from_rgb(56, 65, 82)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    let btn_fill = if theme.mode == ThemeMode::Dark {
        Color32::from_rgb(28, 34, 46)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    let btn_hover = if theme.mode == ThemeMode::Dark {
        Color32::from_rgb(38, 46, 62)
    } else {
        Color32::from_rgb(241, 245, 249)
    };

    visuals.widgets.inactive.bg_fill = btn_fill;
    visuals.widgets.inactive.weak_bg_fill = btn_fill;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, btn_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    visuals.widgets.hovered.bg_fill = btn_hover;
    visuals.widgets.hovered.weak_bg_fill = btn_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, c.primary);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = c.primary_subtle;
    visuals.widgets.active.weak_bg_fill = c.primary_subtle;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, c.primary);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    visuals.widgets.open.bg_fill = btn_hover;
    visuals.widgets.open.weak_bg_fill = btn_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, c.primary);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, c.foreground);
    visuals.widgets.open.corner_radius = CornerRadius::same(5);

    visuals.selection.bg_fill = c.primary_subtle;
    visuals.selection.stroke = Stroke::new(1.0, c.primary);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size.y = 24.0;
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
    let light = LIGHT_MODE.load(Ordering::Relaxed);
    let c = colors();
    match (style, light) {
        (BtnStyle::Primary, false) => (
            Color32::from_rgb(37, 99, 235),
            Color32::from_rgb(59, 130, 246),
            Color32::WHITE,
        ),
        (BtnStyle::Primary, true) => (
            Color32::from_rgb(37, 99, 235),
            Color32::from_rgb(29, 78, 216),
            Color32::WHITE,
        ),
        (BtnStyle::Secondary, false) => (
            Color32::from_rgb(30, 36, 48),
            Color32::from_rgb(56, 65, 82),
            c.foreground,
        ),
        (BtnStyle::Secondary, true) => (
            Color32::WHITE,
            Color32::from_rgb(203, 213, 225),
            c.foreground,
        ),
        (BtnStyle::Ghost, false) => (
            Color32::TRANSPARENT,
            Color32::from_rgb(46, 54, 70),
            c.muted_foreground,
        ),
        (BtnStyle::Ghost, true) => (
            Color32::TRANSPARENT,
            Color32::from_rgb(226, 232, 240),
            c.muted_foreground,
        ),
        (BtnStyle::Accent, false) => (
            Color32::from_rgb(23, 37, 61),
            Color32::from_rgba_unmultiplied(59, 130, 246, 165),
            Color32::from_rgb(147, 197, 253),
        ),
        (BtnStyle::Accent, true) => (
            Color32::from_rgb(239, 246, 255),
            Color32::from_rgba_unmultiplied(37, 99, 235, 150),
            Color32::from_rgb(29, 78, 216),
        ),
        (BtnStyle::Safe, false) => (
            Color32::from_rgb(16, 43, 36),
            Color32::from_rgba_unmultiplied(16, 185, 129, 155),
            Color32::from_rgb(52, 211, 153),
        ),
        (BtnStyle::Safe, true) => (
            Color32::from_rgb(236, 253, 245),
            Color32::from_rgba_unmultiplied(16, 148, 105, 155),
            Color32::from_rgb(4, 120, 87),
        ),
        (BtnStyle::Danger, false) => (
            Color32::from_rgb(46, 22, 27),
            Color32::from_rgba_unmultiplied(239, 68, 68, 155),
            Color32::from_rgb(248, 113, 113),
        ),
        (BtnStyle::Danger, true) => (
            Color32::from_rgb(254, 242, 242),
            Color32::from_rgba_unmultiplied(214, 38, 38, 150),
            Color32::from_rgb(185, 28, 28),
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
    styled_btn(ui, label, style, enabled, 22.0, 11.5, 5)
}

#[inline]
pub fn toolbar_btn(ui: &mut egui::Ui, label: &str, style: BtnStyle, enabled: bool) -> egui::Response {
    styled_btn(ui, label, style, enabled, 26.0, 12.0, 6)
}

pub fn status_badge(ui: &mut egui::Ui, label: &str, color: Color32) -> egui::Response {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 18);
    let stroke = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 95);
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.0).color(color));
        })
        .response
}

pub fn card_frame() -> egui::Frame {
    let c = colors();
    egui::Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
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
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 5))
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
