use crate::{actions::open_in_explorer, models::format_bytes};
use egui::{Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct TreemapRect {
    pub index: usize,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreemapAction {
    None,
    Drill(PathBuf),
    Scan(PathBuf),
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

fn commit_row(
    row: &[(usize, f64)],
    rem: &mut Rect,
    is_last_row: bool,
    out: &mut Vec<TreemapRect>,
) {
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

pub fn render(
    ui: &mut egui::Ui,
    rows: &[(PathBuf, u64, bool)],
    total_bytes: u64,
    current_folder: &Path,
    enabled: bool,
    demo_hover_row: Option<usize>,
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
    let accent_sub = super::super::theme::accent_subtle();
    let surface = super::super::theme::bg_surface();
    let elevated = super::super::theme::bg_elevated();
    let fg_primary = super::super::theme::text_primary();
    let fg_muted = super::super::theme::text_muted();

    let canvas_bg = if light { elevated } else { c.background };
    let canvas_h = (ui.available_height() - 28.0).clamp(320.0, 640.0);

    let outer = egui::Frame::new()
        .fill(canvas_bg)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            let avail_w = ui.available_width().max(220.0);
            let (canvas_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, canvas_h), Sense::hover());

            let tiles = compute_squarified_layout(&sizes, canvas_rect);
            let share_denom = if total_bytes > 0 {
                total_bytes
            } else {
                sizes.iter().copied().sum::<u64>().max(1)
            };

            let mut hovered_tile_data: Option<(Rect, String, String, u64, f64, bool)> = None;

            for (rank, tile) in tiles.iter().enumerate() {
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
                let hover_t = ui.ctx().animate_bool_with_time(
                    tile_id.with("hover"),
                    is_hovered,
                    0.12,
                );

                if resp.hovered() && *is_folder {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }

                let rank_mix = ((rank % 6) as f32) * 0.08;
                let base_fill = if *is_folder {
                    let folder_tint = lerp_col(surface, accent_sub, if light { 0.42 } else { 0.55 });
                    lerp_col(folder_tint, elevated, rank_mix)
                } else {
                    lerp_col(surface, elevated, if light { 0.20 + rank_mix } else { 0.45 + rank_mix })
                };
                let hover_fill = if *is_folder {
                    lerp_col(base_fill, accent_sub, 0.72)
                } else {
                    lerp_col(base_fill, c.hover, 0.85)
                };
                let fill = lerp_col(base_fill, hover_fill, hover_t);

                let base_border = if *is_folder {
                    lerp_col(c.border, accent, if light { 0.28 } else { 0.24 })
                } else {
                    c.border
                };

                let radius = if draw_rect.width() >= 14.0 && draw_rect.height() >= 14.0 {
                    CornerRadius::same(6)
                } else {
                    CornerRadius::same(2)
                };

                let p = ui.painter();

                // Soft emerald outer glow on hover
                if hover_t > 0.04 && draw_rect.width() >= 6.0 && draw_rect.height() >= 6.0 {
                    let glow_alpha = (95.0 * hover_t).round() as u8;
                    p.rect_stroke(
                        draw_rect.expand(1.5),
                        CornerRadius::same(radius.nw.saturating_add(1)),
                        Stroke::new(
                            3.0,
                            Color32::from_rgba_unmultiplied(
                                accent.r(),
                                accent.g(),
                                accent.b(),
                                glow_alpha,
                            ),
                        ),
                        StrokeKind::Outside,
                    );
                }

                let border_col = lerp_col(base_border, accent, hover_t);
                let border_w = 1.0 + 0.6 * hover_t;
                p.rect(
                    draw_rect,
                    radius,
                    fill,
                    Stroke::new(border_w, border_col),
                    StrokeKind::Inside,
                );

                // Subtle raised top bevel on dark tiles
                if !light && draw_rect.width() >= 16.0 && draw_rect.height() >= 12.0 {
                    let bevel_alpha = if *is_folder { 28 } else { 18 };
                    p.line_segment(
                        [
                            Pos2::new(draw_rect.left() + 4.0, draw_rect.top() + 1.5),
                            Pos2::new(draw_rect.right() - 4.0, draw_rect.top() + 1.5),
                        ],
                        Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(
                                fg_primary.r(),
                                fg_primary.g(),
                                fg_primary.b(),
                                bevel_alpha,
                            ),
                        ),
                    );
                }

                // Emerald indicator strip on folder tiles
                if *is_folder && draw_rect.width() >= 12.0 && draw_rect.height() >= 12.0 {
                    let strip_h = (draw_rect.height() - 10.0).clamp(4.0, 22.0);
                    let strip_rect = Rect::from_min_size(
                        Pos2::new(draw_rect.left() + 4.0, draw_rect.top() + 5.0),
                        Vec2::new(2.5, strip_h),
                    );
                    let strip_alpha = if is_hovered { 255 } else { 195 };
                    p.rect_filled(
                        strip_rect,
                        CornerRadius::same(2),
                        Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            strip_alpha,
                        ),
                    );
                }

                let rel_name = path
                    .strip_prefix(current_folder)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                let share_pct = (*bytes as f64 / share_denom as f64) * 100.0;
                let size_str = format_bytes(*bytes);

                // Draw clipped labels when tile has sufficient area
                if draw_rect.width() >= 48.0 && draw_rect.height() >= 24.0 {
                    let left_pad = if *is_folder { 10.0 } else { 7.0 };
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
                            let meta_col = if *is_folder { accent } else { fg_muted };
                            let meta_galley = clipped.layout_no_wrap(
                                meta,
                                FontId::proportional(10.5),
                                meta_col,
                            );
                            clipped.galley(
                                Pos2::new(inner.left(), inner.top() + 16.0),
                                meta_galley,
                                meta_col,
                            );
                        }
                    }
                }

                if resp.clicked() && *is_folder {
                    out.action = TreemapAction::Drill(path.clone());
                }

                resp.context_menu(|ui| {
                    ui.label(RichText::new(&rel_name).strong().color(fg_primary));
                    ui.label(
                        RichText::new(format!("{size_str} ({share_pct:.1}%)"))
                            .size(11.5)
                            .color(fg_muted),
                    );
                    ui.separator();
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
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                });

                if resp.hovered() {
                    out.hovered = Some((rel_name.clone(), *bytes, path.clone(), *is_folder));
                    hovered_tile_data = Some((
                        draw_rect,
                        path.display().to_string(),
                        rel_name,
                        *bytes,
                        share_pct,
                        *is_folder,
                    ));
                } else if demo_hover_row == Some(tile.index) && out.hovered.is_none() {
                    out.hovered = Some((rel_name, *bytes, path.clone(), *is_folder));
                }
            }

            if let Some((_tile_rect, full_path, name, bytes, share_pct, is_folder)) =
                hovered_tile_data
            {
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
                        ui.label(RichText::new(badge_lbl).size(10.0).strong().color(badge_col));
                        ui.label(RichText::new(&name).strong().color(fg_primary));
                    });
                    ui.label(
                        RichText::new(format!("{} · {:.2}% share", format_bytes(bytes), share_pct))
                            .strong()
                            .color(accent),
                    );
                    ui.label(RichText::new(full_path).size(11.0).color(fg_muted));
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
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8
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
