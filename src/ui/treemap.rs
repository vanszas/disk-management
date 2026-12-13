use crate::{actions::open_in_explorer, models::format_bytes};
use egui::{
    Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct TreemapRect {
    pub index: usize,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreemapAction {
    Select(PathBuf, bool),
    Archive(PathBuf, bool),
    Lock(PathBuf, bool),
    None,
    Drill(PathBuf),
    Scan(PathBuf),
    Recycle(PathBuf),
    Preview(PathBuf, u64, bool),
}

pub struct TreemapRenderOut {
    pub action: TreemapAction,
    pub hovered: Option<(String, u64, PathBuf, bool)>,
}

/// Computes a deterministic squarified treemap layout (Bruls, Huizing, van Wijk)
/// inside `bounds` for the provided byte sizes. Zero-sized entries are omitted.
pub fn compute_squarified_layout(sizes: &[u64], bounds: Rect) -> Vec<TreemapRect> {
    if !bounds.is_positive() || sizes.is_empty() {
        return Vec::new();
    }

    let mut items: Vec<(usize, u64)> = sizes
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, s)| s > 0)
        .collect();
    if items.is_empty() {
        return Vec::new();
    }

    // Deterministic descending order by size, tie-broken by original index.
    items.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let total_size: u128 = items.iter().map(|&(_, s)| s as u128).sum();
    if total_size == 0 {
        return Vec::new();
    }

    let total_area = (bounds.width() as f64) * (bounds.height() as f64);
    let areas: Vec<(usize, f64)> = items
        .iter()
        .map(|&(idx, s)| (idx, total_area * (s as f64 / total_size as f64)))
        .collect();

    let mut out = Vec::with_capacity(areas.len());
    let mut rem = bounds;
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut pos = 0usize;

    while pos < areas.len() {
        let side = (rem.width().min(rem.height()) as f64).max(f64::EPSILON);
        let candidate = areas[pos];
        if row.is_empty() {
            row.push(candidate);
            pos += 1;
            continue;
        }
        let cur_worst = worst_ratio(&row, None, side);
        let next_worst = worst_ratio(&row, Some(candidate.1), side);
        if next_worst <= cur_worst {
            row.push(candidate);
            pos += 1;
        } else {
            commit_row(&row, &mut rem, false, &mut out);
            row.clear();
        }
    }

    if !row.is_empty() {
        commit_row(&row, &mut rem, true, &mut out);
    }

    out
}

fn worst_ratio(row: &[(usize, f64)], extra: Option<f64>, side: f64) -> f64 {
    let mut sum = 0.0f64;
    let mut min_a = f64::INFINITY;
    let mut max_a = 0.0f64;
    for &(_, a) in row {
        sum += a;
        min_a = min_a.min(a);
        max_a = max_a.max(a);
    }
    if let Some(a) = extra {
        sum += a;
        min_a = min_a.min(a);
        max_a = max_a.max(a);
    }
    if sum <= 0.0 || min_a <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let w2 = side * side;
    let s2 = sum * sum;
    (w2 * max_a / s2).max(s2 / (w2 * min_a))
}

fn commit_row(row: &[(usize, f64)], rem: &mut Rect, is_last_row: bool, out: &mut Vec<TreemapRect>) {
    let row_sum: f64 = row.iter().map(|&(_, a)| a).sum();
    if row_sum <= 0.0 || !rem.is_positive() {
        for &(idx, _) in row {
            out.push(TreemapRect {
                index: idx,
                rect: Rect::from_min_max(rem.min, rem.min),
            });
        }
        return;
    }

    if rem.width() >= rem.height() {
        let strip_w = if is_last_row {
            rem.width()
        } else {
            ((row_sum / rem.height() as f64) as f32).clamp(0.0, rem.width())
        };
        let x0 = rem.left();
        let x1 = (x0 + strip_w).min(rem.right());
        let mut y = rem.top();
        let h = rem.height() as f64;
        for (i, &(idx, area)) in row.iter().enumerate() {
            let y_end = if i + 1 == row.len() {
                rem.bottom()
            } else {
                (y + (h * (area / row_sum)) as f32).clamp(y, rem.bottom())
            };
            out.push(TreemapRect {
                index: idx,
                rect: Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y_end)),
            });
            y = y_end;
        }
        rem.min.x = x1;
    } else {
        let strip_h = if is_last_row {
            rem.height()
        } else {
            ((row_sum / rem.width() as f64) as f32).clamp(0.0, rem.height())
        };
        let y0 = rem.top();
        let y1 = (y0 + strip_h).min(rem.bottom());
        let mut x = rem.left();
        let w = rem.width() as f64;
        for (i, &(idx, area)) in row.iter().enumerate() {
            let x_end = if i + 1 == row.len() {
                rem.right()
            } else {
                (x + (w * (area / row_sum)) as f32).clamp(x, rem.right())
            };
            out.push(TreemapRect {
                index: idx,
                rect: Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x_end, y1)),
            });
            x = x_end;
        }
        rem.min.y = y1;
    }
}

const SHARE_BANDS: [(f64, &str, [u8; 3], [u8; 3]); 4] = [
    (25.0, "25%+", [237, 105, 88], [216, 83, 64]),
    (10.0, "10–<25%", [216, 163, 66], [185, 120, 31]),
    (2.0, "2–<10%", [87, 156, 223], [56, 116, 182]),
    (0.0, "<2%", [115, 132, 154], [105, 123, 144]),
];

fn share_band(share_pct: f64) -> usize {
    SHARE_BANDS
        .iter()
        .position(|(minimum, ..)| share_pct >= *minimum)
        .unwrap_or(SHARE_BANDS.len() - 1)
}

pub fn render(
    ui: &mut egui::Ui,
    rows: &[(PathBuf, u64, bool)],
    total_bytes: u64,
    current_folder: &Path,
    enabled: bool,
    demo_hover_row: Option<usize>,
    selection: &std::collections::BTreeMap<PathBuf, bool>,
    selecting: bool,
) -> TreemapRenderOut {
    let mut out = TreemapRenderOut {
        action: TreemapAction::None,
        hovered: None,
    };

    if rows.is_empty() {
        ui.weak("No matching files in this saved scan.");
        return out;
    }

    let sizes: Vec<u64> = rows.iter().map(|(_, b, _)| *b).collect();
    if sizes.iter().all(|&s| s == 0) {
        ui.weak("No non-empty items to display in treemap.");
        return out;
    }

    let c = super::super::theme::colors();
    let light = super::super::theme::is_light_mode();
    let accent = super::super::theme::accent();
    let surface = super::super::theme::bg_surface();
    let elevated = super::super::theme::bg_elevated();
    let fg_primary = super::super::theme::text_primary();
    let fg_muted = super::super::theme::text_muted();

    let tones = SHARE_BANDS.map(|(_, _, dark, daylight)| {
        let [r, g, b] = if light { daylight } else { dark };
        Color32::from_rgb(r, g, b)
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak("Share of current view");
        for ((_, label, ..), tone) in SHARE_BANDS.iter().zip(tones) {
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                ui.painter().rect_filled(swatch, 2.0, tone);
                ui.label(*label);
            });
        }
    });
    ui.add_space(4.0);

    let canvas_bg = if light { elevated } else { c.background };
    let canvas_h = (ui.available_height() - 28.0).clamp(320.0, 640.0);

    let outer = egui::Frame::new()
        .fill(canvas_bg)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            let avail_w = ui.available_width().max(1.0);
            let (canvas_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, canvas_h), Sense::hover());

            let tiles = compute_squarified_layout(&sizes, canvas_rect);
            let share_denom = if total_bytes > 0 {
                total_bytes
            } else {
                sizes.iter().copied().sum::<u64>().max(1)
            };

            let mut hovered_tile_data: Option<(&Path, String, u64, f64, bool)> = None;

            for tile in &tiles {
                let (path, bytes, is_folder) = &rows[tile.index];
                let gap = if tile.rect.width() > 8.0 && tile.rect.height() > 8.0 {
                    1.75
                } else if tile.rect.width() > 4.0 && tile.rect.height() > 4.0 {
                    0.75
                } else {
                    0.0
                };
                let draw_rect = tile.rect.shrink(gap);
                if !draw_rect.is_positive() {
                    continue;
                }

                let tile_id = ui.make_persistent_id(("treemap_tile", path));
                let resp = ui.interact(draw_rect, tile_id, Sense::click());
                let is_hovered = resp.hovered() || demo_hover_row == Some(tile.index);
                let hover_t =
                    ui.ctx()
                        .animate_bool_with_time(tile_id.with("hover"), is_hovered, 0.12);

                if resp.hovered() && *is_folder {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }

                let share_pct = (*bytes as f64 / share_denom as f64) * 100.0;
                let band = share_band(share_pct);
                let tone = tones[band];
                let strength = [0.48, 0.34, 0.29, 0.17][band];
                let fill = lerp_col(surface, tone, strength + hover_t * 0.06);
                let base_border = lerp_col(c.border, tone, 0.65);

                let radius = if draw_rect.width() >= 14.0 && draw_rect.height() >= 14.0 {
                    CornerRadius::same(6)
                } else {
                    CornerRadius::same(2)
                };

                let p = ui.painter();

                let border_col = lerp_col(base_border, tone, hover_t);
                let border_w = 1.0 + 0.6 * hover_t;
                p.rect(
                    draw_rect,
                    radius,
                    fill,
                    Stroke::new(border_w, border_col),
                    StrokeKind::Inside,
                );

                let rel_name = path
                    .strip_prefix(current_folder)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                let size_str = format_bytes(*bytes);

                // Draw clipped labels when tile has sufficient area
                if draw_rect.width() >= 48.0 && draw_rect.height() >= 24.0 {
                    let protected = crate::safety::classify_path_safety(path)
                        .protected_reason()
                        .is_some();
                    let left_pad = if protected { 24.0 } else { 7.0 };
                    if protected {
                        super::super::icons::draw_nav_icon(
                            p,
                            Rect::from_min_size(
                                draw_rect.min + Vec2::new(6.0, 5.0),
                                Vec2::splat(13.0),
                            ),
                            super::super::icons::NavIcon::Locksmith,
                            fg_primary,
                        );
                    }
                    let inner = Rect::from_min_max(
                        Pos2::new(draw_rect.left() + left_pad, draw_rect.top() + 5.0),
                        Pos2::new(draw_rect.right() - 6.0, draw_rect.bottom() - 5.0),
                    );
                    if inner.is_positive() {
                        let clipped = p.with_clip_rect(inner.intersect(ui.clip_rect()));
                        let title_col = fg_primary;
                        let name_galley = clipped.layout_no_wrap(
                            rel_name.clone(),
                            FontId::proportional(12.0),
                            title_col,
                        );
                        clipped.galley(inner.min, name_galley, title_col);

                        if inner.height() >= 30.0 && inner.width() >= 52.0 {
                            let meta = format!("{size_str} · {share_pct:.1}%");
                            let meta_col = fg_primary;
                            let meta_galley =
                                clipped.layout_no_wrap(meta, FontId::proportional(10.5), meta_col);
                            clipped.galley(
                                Pos2::new(inner.left(), inner.top() + 16.0),
                                meta_galley,
                                meta_col,
                            );
                        }
                    }
                }

                let selected = selection.contains_key(path);
                let safe = enabled && (resp.hovered() || resp.secondary_clicked()) &&
                    crate::safety::classify_path_safety(path).protected_reason().is_none();
                if selected {
                    ui.painter().rect_stroke(resp.rect, 4.0, Stroke::new(2.0, crate::ui::theme::accent()), egui::StrokeKind::Inside);
                }
                if resp.clicked() {
                    if selecting {
                        if safe { out.action = TreemapAction::Select(path.clone(), *is_folder); }
                    } else if *is_folder {
                        out.action = TreemapAction::Drill(path.clone());
                    } else {
                        out.action = TreemapAction::Preview(path.clone(), *bytes, false);
                    }
                }

                resp.context_menu(|ui| {
                    ui.label(RichText::new(&rel_name).strong().color(fg_primary));
                    ui.label(
                        RichText::new(format!("{size_str} ({share_pct:.1}%)"))
                            .size(11.5)
                            .color(fg_muted),
                    );
                    ui.separator();
                    let safe = enabled && crate::safety::classify_path_safety(path).protected_reason().is_none();
                    if ui.add_enabled(safe, egui::Button::new(if selected { "Deselect" } else { "Select" })).clicked() {
                        out.action = TreemapAction::Select(path.clone(), *is_folder);
                        ui.close();
                    }
                    let zip = !*is_folder && crate::ui::zip_tools::is_zip(path);
                    if ui.add_enabled(zip || safe, egui::Button::new(if zip { "Extract ZIP…" } else { "Create ZIP…" })).clicked() {
                        out.action = TreemapAction::Archive(path.clone(), *is_folder);
                        ui.close();
                    }
                    if !*is_folder && crate::ui::zip_tools::is_vault(path) {
                        if ui.add_enabled(safe, egui::Button::new("Unlock with password…")).clicked() {
                            out.action = TreemapAction::Archive(path.clone(), false);
                            ui.close();
                        }
                    } else if ui.add_enabled(safe, egui::Button::new("Lock with password…")).clicked() {
                        out.action = TreemapAction::Lock(path.clone(), *is_folder);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(if *is_folder { "Focus / Inspect…" } else { "Preview / Play…" }).clicked() {
                        out.action = TreemapAction::Preview(path.clone(), *bytes, *is_folder);
                        ui.close();
                    }
                    if *is_folder {
                        if ui.button("Drill into folder").clicked() {
                            out.action = TreemapAction::Drill(path.clone());
                            ui.close();
                        }
                        if ui
                            .add_enabled(enabled, egui::Button::new("Scan this folder"))
                            .clicked()
                        {
                            out.action = TreemapAction::Scan(path.clone());
                            ui.close();
                        }
                    }
                    if ui.button("Open in Explorer").clicked() {
                        open_in_explorer(path);
                        ui.close();
                    }
                    if *is_folder && ui.add_enabled(enabled, egui::Button::new("Delete folder…")).clicked() {
                        out.action = TreemapAction::Recycle(path.clone());
                        ui.close();
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                });

                if !crate::ui::theme::is_spotlight_active() && resp.hovered() {
                    out.hovered = Some((rel_name.clone(), *bytes, path.clone(), *is_folder));
                    hovered_tile_data =
                        Some((path.as_path(), rel_name, *bytes, share_pct, *is_folder));
                } else if demo_hover_row == Some(tile.index) && out.hovered.is_none() {
                    out.hovered = Some((rel_name, *bytes, path.clone(), *is_folder));
                }
            }

            if let Some((path, name, bytes, share_pct, is_folder)) = hovered_tile_data {
                egui::Tooltip::always_open(
                    ui.ctx().clone(),
                    ui.layer_id(),
                    ui.make_persistent_id("treemap_hover_tooltip"),
                    egui::PopupAnchor::Pointer,
                )
                .show(|ui| {
                    ui.set_max_width(340.0);
                    ui.horizontal(|ui| {
                        let badge_lbl = if is_folder { "FOLDER" } else { "FILE" };
                        let badge_col = if is_folder { accent } else { fg_muted };
                        ui.label(
                            RichText::new(badge_lbl)
                                .size(10.0)
                                .strong()
                                .color(badge_col),
                        );
                        ui.label(RichText::new(&name).strong().color(fg_primary));
                    });
                    ui.label(
                        RichText::new(format!("{} · {:.2}% share", format_bytes(bytes), share_pct))
                            .strong()
                            .color(accent),
                    );
                    ui.label(
                        RichText::new(path.display().to_string())
                            .size(11.0)
                            .color(fg_muted),
                    );
                    if let Some(reason) =
                        crate::safety::classify_path_safety(path).protected_reason()
                    {
                        ui.label(format!("Protected · {reason}"));
                    }
                    ui.weak(if is_folder {
                        "Click to drill down · Right-click for actions"
                    } else {
                        "Right-click to open or copy path"
                    });
                });
            }
        });

    let _ = outer;
    out
}

fn lerp_col(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_colors_follow_the_legend_boundaries() {
        for (share, band) in [
            (40.6, 0),
            (25.0, 0),
            (24.99, 1),
            (10.0, 1),
            (9.99, 2),
            (2.0, 2),
            (1.99, 3),
        ] {
            assert_eq!(share_band(share), band);
        }
    }

    fn assert_valid_layout(sizes: &[u64], bounds: Rect) {
        let tiles = compute_squarified_layout(sizes, bounds);
        let non_zero_count = sizes.iter().filter(|&&s| s > 0).count();
        assert_eq!(tiles.len(), non_zero_count);

        let expected_total_area = bounds.width() as f64 * bounds.height() as f64;
        let total_size: f64 = sizes.iter().map(|&s| s as f64).sum();
        let mut area_sum = 0.0f64;

        for tile in &tiles {
            let r = tile.rect;
            assert!(
                r.width() >= 0.0 && r.height() >= 0.0,
                "negative dimension in {:?}",
                r
            );
            assert!(
                r.min.x >= bounds.min.x - 1e-3
                    && r.min.y >= bounds.min.y - 1e-3
                    && r.max.x <= bounds.max.x + 1e-3
                    && r.max.y <= bounds.max.y + 1e-3,
                "rect {:?} escaped bounds {:?}",
                r,
                bounds
            );

            let tile_area = r.width() as f64 * r.height() as f64;
            area_sum += tile_area;

            let expected_tile_area = expected_total_area * (sizes[tile.index] as f64 / total_size);
            let rel_err = (tile_area - expected_tile_area).abs();
            assert!(
                rel_err <= expected_total_area * 1e-3 + 1.0,
                "tile {} area {} deviated from expected {}",
                tile.index,
                tile_area,
                expected_tile_area
            );
        }

        if non_zero_count > 0 {
            assert!(
                (area_sum - expected_total_area).abs() <= expected_total_area * 1e-3 + 1.0,
                "area_sum {} != bounds area {}",
                area_sum,
                expected_total_area
            );
        }
    }

    #[test]
    fn squarified_layout_respects_bounds_and_proportional_areas() {
        let bounds = Rect::from_min_size(Pos2::new(20.0, 40.0), Vec2::new(800.0, 500.0));
        let sizes = vec![600, 400, 300, 200, 150, 100, 50, 25, 10];
        assert_valid_layout(&sizes, bounds);

        // Deterministic check across repeated calls
        let first = compute_squarified_layout(&sizes, bounds);
        let second = compute_squarified_layout(&sizes, bounds);
        assert_eq!(first, second);
    }

    #[test]
    fn squarified_layout_handles_tall_container_zeros_and_single_item() {
        let tall = Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 640.0));
        assert_valid_layout(&[1024, 0, 512, 256, 0, 128, 64], tall);
        assert_valid_layout(&[4096], tall);

        assert!(compute_squarified_layout(&[], tall).is_empty());
        assert!(compute_squarified_layout(&[0, 0], tall).is_empty());
        assert!(
            compute_squarified_layout(&[100, 200], Rect::from_min_size(Pos2::ZERO, Vec2::ZERO))
                .is_empty()
        );
    }
}
