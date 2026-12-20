use super::*;
use crate::scanner::hardware_health::HealthReport;

pub(super) fn show(
    ui: &mut egui::Ui,
    report: Option<&HealthReport>,
    drives: &[DriveInfo],
    loading: bool,
    error: Option<&str>,
) {
    ui.colored_label(accent(), RichText::new("Drive health · SMART").strong());
    let Some(report) = report else {
        if loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading drive sensors...");
            });
        } else {
            ui.label(format!(
                "Drive sensors unavailable: {}",
                error.unwrap_or("No sensor data yet")
            ));
        }
        return;
    };
    if report.disks.is_empty() {
        ui.label("No physical drive sensors reported by Windows.");
    }
    if let Some(warning) = report.warning() {
        ui.colored_label(status_warn(), warning);
    }
    for disk in &report.disks {
        egui::Frame::new()
            .fill(bg_surface())
            .stroke(Stroke::new(1.0, border()))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(&disk.name).size(13.0).strong()).wrap());
                ui.label(
                    RichText::new(format!("{} · Windows: {}", disk.media, disk.status))
                        .size(11.0)
                        .color(text_muted()),
                );
                ui.horizontal_wrapped(|ui| {
                    let health = disk.wear.map_or_else(
                        || "Health N/A".to_owned(),
                        |w| format!("Health {}%", 100u64.saturating_sub(w)),
                    );
                    ui.label(RichText::new(health).size(16.0).strong())
                        .on_hover_text(disk.wear_source());
                    let temp = disk
                        .temperature
                        .map_or_else(|| "Temp N/A".to_owned(), |t| format!("{t}°C"));
                    ui.label(RichText::new(temp).size(16.0).strong());
                });
                if disk.wear.is_none() || disk.temperature.is_none() {
                    let reason = disk
                        .diagnostic
                        .as_deref()
                        .unwrap_or("Windows or the drive did not provide this reading.");
                    ui.label(RichText::new(reason).size(11.0).color(text_muted()));
                }
                let mut matched = false;
                for volume in &disk.volumes {
                    let letter = volume.split(':').next().unwrap_or("").trim();
                    if let Some(d) = drives
                        .iter()
                        .find(|d| d.letter.eq_ignore_ascii_case(letter))
                    {
                        matched = true;
                        ui.label(
                            RichText::new(format!(
                                "{}: · {} free of {}",
                                d.letter,
                                format_bytes(d.free_bytes),
                                format_bytes(d.total_bytes)
                            ))
                            .size(11.0),
                        );
                        ui.add(
                            egui::ProgressBar::new(d.used_ratio().clamp(0.0, 1.0))
                                .desired_width(ui.available_width())
                                .show_percentage(),
                        );
                    } else {
                        ui.label(volume);
                    }
                }
                if disk.volumes.is_empty() && !matched {
                    ui.label(
                        RichText::new("No mapped volume capacity")
                            .size(11.0)
                            .color(text_muted()),
                    );
                }
            });
        ui.add_space(5.0);
    }
}
