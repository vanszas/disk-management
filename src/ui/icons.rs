use crate::ui::theme::{accent, accent_subtle, bg_surface, colors, text_muted, text_primary};
use egui::{Color32, CornerRadius, IconData, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavIcon {
    Overview,
    DiskUsage,
    Cleanup,
    HeavyFiles,
    Duplicates,
    Growth,
    SpaceGoal,
    GpuVram,
    Ram,
    Apps,
    Startup,
    Tasks,
    Network,
    Locksmith,
    History,
    Settings,
    Theme,
}

pub fn app_window_icon() -> IconData {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..2 {
                for sx in 0..2 {
                    let px = (x as f32 + (sx as f32 + 0.5) * 0.5) / size as f32;
                    let py = (y as f32 + (sy as f32 + 0.5) * 0.5) / size as f32;
                    let s = sample_icon_pixel(px, py);
                    for i in 0..4 {
                        acc[i] += s[i];
                    }
                }
            }
            let base = (y * size + x) * 4;
            for i in 0..4 {
                rgba[base + i] = ((acc[i] * 0.25).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

fn sd_round_box(px: f32, py: f32, r: f32) -> f32 {
    let qx = px.abs() - (0.46 - r);
    let qy = py.abs() - (0.46 - r);
    (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r
}

fn in_ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> bool {
    let dx = (x - cx) / rx;
    let dy = (y - cy) / ry;
    dx * dx + dy * dy <= 1.0
}

fn sample_icon_pixel(x: f32, y: f32) -> [f32; 4] {
    let sd = sd_round_box(x - 0.5, y - 0.5, 0.14);
    if sd > 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    // Outer dark obsidian tile + subtle emerald border
    let mut col = if sd > -0.025 {
        [0.10, 0.45, 0.24, 1.0]
    } else {
        [0.055, 0.068, 0.075, 1.0]
    };

    // Minimalist 3-tier database cylinder
    let cx = 0.50;
    let rx = 0.235;
    let ry = 0.068;

    let top_cy = 0.30;
    let mid_cy = 0.48;
    let bot_cy = 0.67;

    let in_cyl_x = (x - cx).abs() <= rx;
    let tier1 = (in_cyl_x && y >= top_cy && y <= mid_cy - 0.03)
        || in_ellipse(x, y, cx, top_cy, rx, ry)
        || in_ellipse(x, y, cx, mid_cy - 0.03, rx, ry);
    let tier2 = (in_cyl_x && y >= mid_cy + 0.02 && y <= bot_cy - 0.03)
        || in_ellipse(x, y, cx, bot_cy - 0.03, rx, ry);
    let tier3 = (in_cyl_x && y >= bot_cy + 0.02 && y <= 0.72)
        || in_ellipse(x, y, cx, 0.72, rx, ry);

    let gap1 = in_ellipse(x, y, cx, mid_cy - 0.005, rx * 1.03, ry * 0.72);
    let gap2 = in_ellipse(x, y, cx, bot_cy - 0.005, rx * 1.03, ry * 0.72);

    if in_ellipse(x, y, cx, top_cy, rx, ry) {
        col = [0.35, 0.94, 0.56, 1.0];
    } else if (tier1 || tier2 || tier3) && !gap1 && !gap2 {
        col = [0.12, 0.84, 0.38, 1.0];
    }

    // Subtle right-side indicator dots on middle/bottom tiers
    let d1 = (x - 0.65).hypot(y - 0.54) <= 0.020;
    let d2 = (x - 0.65).hypot(y - 0.71) <= 0.020;
    if d1 || d2 {
        col = [0.92, 0.96, 1.0, 1.0];
    }

    col
}

pub fn draw_database_logo(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let acc = accent();
    let bg = bg_surface();

    // Minimalist rounded square badge
    p.rect(
        rect,
        CornerRadius::same(8),
        accent_subtle(),
        Stroke::new(1.0, acc.linear_multiply(0.55)),
        egui::StrokeKind::Inside,
    );

    // Clean 3-tier vector database icon
    let cx = rect.center().x;
    let rx = size * 0.27;
    let ry = size * 0.085;
    let top_y = rect.top() + size * 0.28;
    let mid_y = rect.top() + size * 0.49;
    let bot_y = rect.top() + size * 0.70;

    let body = Rect::from_min_max(
        Pos2::new(cx - rx, top_y),
        Pos2::new(cx + rx, bot_y),
    );
    p.rect_filled(body, CornerRadius::ZERO, acc);
    paint_ellipse(p, Pos2::new(cx, bot_y), rx, ry, acc, Stroke::NONE);
    paint_ellipse(p, Pos2::new(cx, mid_y), rx * 1.04, ry * 0.75, bg, Stroke::NONE);
    paint_ellipse(p, Pos2::new(cx, top_y + size * 0.11), rx * 1.04, ry * 0.75, bg, Stroke::NONE);
    paint_ellipse(p, Pos2::new(cx, mid_y + size * 0.11), rx * 1.04, ry * 0.75, acc, Stroke::NONE);
    let top_cap = Color32::from_rgb(
        acc.r().saturating_add(36),
        acc.g().saturating_add(44),
        acc.b().saturating_add(10),
    );
    paint_ellipse(
        p,
        Pos2::new(cx, top_y),
        rx,
        ry,
        top_cap,
        Stroke::new(1.0, bg),
    );
}

fn paint_ellipse(
    p: &Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let steps = 20;
    let pts: Vec<Pos2> = (0..steps)
        .map(|i| {
            let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
            Pos2::new(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect();
    p.add(egui::Shape::convex_polygon(pts, fill, stroke));
}

pub fn nav_item(
    ui: &mut egui::Ui,
    width: f32,
    active: bool,
    icon: NavIcon,
    label: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let c = colors();
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), accent_subtle());
        let pill = Rect::from_min_size(
            Pos2::new(rect.left() + 2.0, rect.top() + 7.0),
            Vec2::new(3.0, rect.height() - 14.0),
        );
        ui.painter()
            .rect_filled(pill, CornerRadius::same(2), accent());
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), c.hover);
    }

    let icon_color = if active {
        accent()
    } else if resp.hovered() {
        text_primary()
    } else {
        text_muted()
    };
    let text_color = if active || resp.hovered() {
        text_primary()
    } else {
        text_muted()
    };

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(13.5),
    );
    draw_nav_icon(ui.painter(), icon_rect, icon, icon_color);

    ui.painter().text(
        Pos2::new(rect.left() + 33.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.5),
        text_color,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn nav_rail_icon(
    ui: &mut egui::Ui,
    active: bool,
    icon: NavIcon,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    let c = colors();
    if active {
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            accent_subtle(),
            Stroke::new(1.0, accent().linear_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), c.hover);
    }
    let icon_color = if active {
        accent()
    } else if resp.hovered() {
        text_primary()
    } else {
        text_muted()
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(15.0));
    draw_nav_icon(ui.painter(), icon_rect, icon, icon_color);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(tooltip)
}

pub fn theme_toggle_button(ui: &mut egui::Ui, width: f32, label: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let c = colors();
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        if resp.hovered() { c.hover } else { c.elevated },
        Stroke::new(1.0, if resp.hovered() { accent() } else { c.border }),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(13.5),
    );
    draw_nav_icon(ui.painter(), icon_rect, NavIcon::Theme, text_primary());
    ui.painter().text(
        Pos2::new(rect.left() + 33.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        RichText::new(label).text(),
        egui::FontId::proportional(12.5),
        text_primary(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn draw_nav_icon(p: &Painter, r: Rect, icon: NavIcon, color: Color32) {
    let s = Stroke::new(1.3, color);
    let c = r.center();
    let w = r.width();
    let h = r.height();

    match icon {
        NavIcon::Overview => {
            let box_sz = Vec2::splat(w * 0.36);
            for (dx, dy) in [(-0.24, -0.24), (0.24, -0.24), (-0.24, 0.24), (0.24, 0.24)] {
                let cell = Rect::from_center_size(Pos2::new(c.x + w * dx, c.y + h * dy), box_sz);
                p.rect_stroke(cell, CornerRadius::same(1), s, egui::StrokeKind::Inside);
            }
        }
        NavIcon::DiskUsage => {
            let rx = w * 0.38;
            let ry = h * 0.14;
            paint_ellipse(p, Pos2::new(c.x, r.top() + h * 0.22), rx, ry, Color32::TRANSPARENT, s);
            p.line_segment(
                [Pos2::new(c.x - rx, r.top() + h * 0.22), Pos2::new(c.x - rx, r.bottom() - h * 0.22)],
                s,
            );
            p.line_segment(
                [Pos2::new(c.x + rx, r.top() + h * 0.22), Pos2::new(c.x + rx, r.bottom() - h * 0.22)],
                s,
            );
            p.line_segment(
                [Pos2::new(c.x - rx, c.y + h * 0.04), Pos2::new(c.x + rx, c.y + h * 0.04)],
                s,
            );
            p.line_segment(
                [Pos2::new(c.x - rx, r.bottom() - h * 0.20), Pos2::new(c.x + rx, r.bottom() - h * 0.20)],
                s,
            );
        }
        NavIcon::Cleanup => {
            let pts = vec![
                Pos2::new(c.x, r.top() + 1.0),
                Pos2::new(c.x + w * 0.18, c.y - h * 0.12),
                Pos2::new(r.right() - 1.0, c.y),
                Pos2::new(c.x + w * 0.18, c.y + h * 0.12),
                Pos2::new(c.x, r.bottom() - 1.0),
                Pos2::new(c.x - w * 0.18, c.y + h * 0.12),
                Pos2::new(r.left() + 1.0, c.y),
                Pos2::new(c.x - w * 0.18, c.y - h * 0.12),
            ];
            p.add(egui::Shape::closed_line(pts, s));
        }
        NavIcon::HeavyFiles => {
            let doc = Rect::from_center_size(c, Vec2::new(w * 0.70, h * 0.86));
            p.rect_stroke(doc, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.line_segment(
                [Pos2::new(doc.left() + 2.5, c.y - 1.0), Pos2::new(doc.right() - 2.5, c.y - 1.0)],
                s,
            );
            p.line_segment(
                [Pos2::new(doc.left() + 2.5, c.y + 2.5), Pos2::new(doc.right() - 4.0, c.y + 2.5)],
                s,
            );
        }
        NavIcon::Duplicates => {
            let b1 = Rect::from_min_size(Pos2::new(r.left() + 1.5, r.top() + 1.5), Vec2::splat(w * 0.56));
            let b2 = Rect::from_min_size(Pos2::new(c.x - 1.0, c.y - 1.0), Vec2::splat(w * 0.56));
            p.rect_stroke(b1, CornerRadius::same(1), s, egui::StrokeKind::Inside);
            p.rect_stroke(b2, CornerRadius::same(1), s, egui::StrokeKind::Inside);
        }
        NavIcon::Growth => {
            let pts = vec![
                Pos2::new(r.left() + 1.0, r.bottom() - 2.0),
                Pos2::new(c.x - 1.5, c.y + 1.0),
                Pos2::new(c.x + 1.0, c.y - 1.5),
                Pos2::new(r.right() - 1.0, r.top() + 2.0),
            ];
            p.add(egui::Shape::line(pts, s));
        }
        NavIcon::SpaceGoal => {
            p.circle_stroke(c, w * 0.42, s);
            p.circle_filled(c, 1.8, color);
        }
        NavIcon::GpuVram => {
            let chip = Rect::from_center_size(c, Vec2::splat(w * 0.62));
            p.rect_stroke(chip, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(3.0)), CornerRadius::ZERO, color);
        }
        NavIcon::Ram => {
            let bar = Rect::from_center_size(c, Vec2::new(w * 0.84, h * 0.48));
            p.rect_stroke(bar, CornerRadius::same(1), s, egui::StrokeKind::Inside);
            p.line_segment([Pos2::new(c.x - 2.5, bar.top()), Pos2::new(c.x - 2.5, bar.bottom())], s);
            p.line_segment([Pos2::new(c.x + 2.5, bar.top()), Pos2::new(c.x + 2.5, bar.bottom())], s);
        }
        NavIcon::Apps => {
            let box_r = Rect::from_center_size(c, Vec2::splat(w * 0.72));
            p.rect_stroke(box_r, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.line_segment([Pos2::new(box_r.left(), c.y), Pos2::new(box_r.right(), c.y)], s);
        }
        NavIcon::Startup => {
            let pts = vec![
                Pos2::new(c.x + 1.5, r.top() + 1.0),
                Pos2::new(c.x - 3.0, c.y + 0.5),
                Pos2::new(c.x + 0.5, c.y + 0.5),
                Pos2::new(c.x - 1.5, r.bottom() - 1.0),
            ];
            p.add(egui::Shape::line(pts, s));
        }
        NavIcon::Tasks => {
            for dy in [-3.5, 0.0, 3.5] {
                p.line_segment([Pos2::new(r.left() + 1.5, c.y + dy), Pos2::new(r.right() - 1.5, c.y + dy)], s);
            }
        }
        NavIcon::Network => {
            p.circle_filled(Pos2::new(c.x, r.bottom() - 2.5), 1.6, color);
            p.circle_stroke(Pos2::new(c.x, r.bottom() - 2.5), w * 0.30, s);
            p.circle_stroke(Pos2::new(c.x, r.bottom() - 2.5), w * 0.52, s);
        }
        NavIcon::Locksmith => {
            let body = Rect::from_center_size(Pos2::new(c.x, c.y + 2.0), Vec2::new(w * 0.64, h * 0.46));
            p.rect_stroke(body, CornerRadius::same(1), s, egui::StrokeKind::Inside);
            let bow = Rect::from_center_size(Pos2::new(c.x, c.y - 2.2), Vec2::new(w * 0.42, h * 0.36));
            p.rect_stroke(bow, CornerRadius::same(3), s, egui::StrokeKind::Inside);
        }
        NavIcon::History => {
            p.circle_stroke(c, w * 0.42, s);
            p.line_segment([c, Pos2::new(c.x, c.y - 3.2)], s);
            p.line_segment([c, Pos2::new(c.x + 2.6, c.y + 1.2)], s);
        }
        NavIcon::Settings => {
            p.line_segment([Pos2::new(r.left() + 1.5, c.y - 2.8), Pos2::new(r.right() - 1.5, c.y - 2.8)], s);
            p.line_segment([Pos2::new(r.left() + 1.5, c.y + 2.8), Pos2::new(r.right() - 1.5, c.y + 2.8)], s);
            p.circle_filled(Pos2::new(c.x - 2.0, c.y - 2.8), 1.8, color);
            p.circle_filled(Pos2::new(c.x + 2.0, c.y + 2.8), 1.8, color);
        }
        NavIcon::Theme => {
            p.circle_stroke(c, w * 0.38, s);
            p.circle_filled(Pos2::new(c.x + 1.2, c.y), w * 0.18, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_window_icon_rgba() {
        let icon = app_window_icon();
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(icon.rgba.iter().any(|&b| b > 0));
    }
}
