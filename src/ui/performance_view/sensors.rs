use super::*;
use crate::scanner::hardware_health::DiskHealth;
use std::collections::BTreeMap;

#[derive(Default, serde::Serialize)]
pub(super) struct Sensors {
    series: BTreeMap<String, VecDeque<f64>>,
    #[serde(skip)]
    pub refreshed: Option<Instant>,
    #[serde(skip)]
    pub demo: bool,
}
impl Sensors {
    fn record(&mut self, key: String, value: Option<f64>) {
        let Some(v) = value.filter(|v| v.is_finite()) else {
            self.series.remove(&key);
            return;
        };
        let series = self.series.entry(key).or_default();
        if series.len() >= 120 {
            series.pop_front();
        }
        series.push_back(v);
    }
    pub fn sample(&mut self, sample: &Sample) {
        self.record("CPU load (%)".into(), sample.cpu);
        self.record(
            "RAM used (GiB)".into(),
            sample.ram_used.map(|v| v as f64 / 1073741824.),
        );
        for (i, gpu) in sample.adapters.iter().enumerate() {
            let s = &gpu.sensors;
            for (label, value) in [
                ("power (W)", s.watts),
                ("fan (%)", s.fan),
                ("clock (MHz)", s.graphics_mhz),
                ("memory (MHz)", s.memory_mhz),
                ("temperature (°C)", gpu.temperature_c.map(f64::from)),
                ("load (%)", gpu.load),
                ("VRAM (MiB)", gpu.dedicated.map(|v| v as f64 / 1048576.)),
            ] {
                self.record(format!("GPU {i} {label}"), value);
            }
        }
    }
    pub fn health(&mut self, report: &HealthReport) {
        let mut active = HashSet::new();
        for (key, value) in &report.sensors {
            let label = format!("System: {key}");
            active.insert(label.clone());
            self.record(label, Some(*value));
        }
        for disk in &report.disks {
            let id = disk
                .number
                .map_or_else(|| disk.name.clone(), |v| format!("{v} {}", disk.name));
            if let Some(s) = &disk.smart {
                for (i, temp) in &s.temperatures {
                    let label = format!("Disk {id} Sensor {i} (°C)");
                    active.insert(label.clone());
                    self.record(label, Some(*temp as f64));
                }
            }
            for (name, value) in [
                ("temperature (°C)", disk.temperature),
                ("Health (%)", disk.wear.map(|v| 100u64.saturating_sub(v))),
                ("power-on (h)", disk.hours),
                ("cycles", disk.smart.as_ref().and_then(|s| s.cycles)),
            ] {
                let label = format!("Disk {id} {name}");
                active.insert(label.clone());
                self.record(label, value.map(|v| v as f64));
            }
        }
        self.series.retain(|key, _| {
            !(key.starts_with("System: ") || key.starts_with("Disk ")) || active.contains(key)
        });
    }
    pub fn render(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Sensor history");
            ui.weak("Last 120 readings per sensor");
            if ui.small_button("Reset ranges").clicked() {
                for s in self.series.values_mut() {
                    s.drain(..s.len().saturating_sub(1));
                }
            }
        });
        for (name, values) in &self.series {
            let Some(current) = values.back() else {
                continue;
            };
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            ui.separator();
            ui.label(name);
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Now {current:.2}"));
                ui.weak(format!("Min {min:.2}"));
                ui.weak(format!("Max {max:.2}"));
                if values.len() > 1 {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(106., 19.), egui::Sense::hover());
                    let points = values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            egui::pos2(
                                rect.left() + rect.width() * i as f32 / (values.len() - 1) as f32,
                                rect.bottom()
                                    - rect.height() * ((v - min) / (max - min).max(0.001)) as f32,
                            )
                        })
                        .collect();
                    ui.painter().add(egui::Shape::line(
                        points,
                        Stroke::new(1.5, ui.visuals().hyperlink_color),
                    ));
                }
            });
        }
        ui.weak("Additional CPU, RAM and board sensors require a running LibreHardwareMonitor WMI provider. Only reported readings are shown.");
    }
}

// Volume descriptions are emitted by the Windows health collector. Keep the original
// text when parsing fails instead of inventing a usage value.
fn volume_usage(volume: &str) -> Option<f32> {
    let percent = volume.split("Used space ").nth(1)?.split('%').next()?;
    let value: f32 = percent.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value.clamp(0.0, 100.0))
}

pub(super) fn drive(ui: &mut egui::Ui, disk: &DiskHealth, slot: usize) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(if disk.name.is_empty() {
                "Physical drive"
            } else {
                &disk.name
            })
            .strong()
            .size(17.0),
        )
        .wrap(),
    );
    ui.label(format!("{} · Windows status: {}", disk.media, disk.status));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.vertical(|ui| {
            ui.label("Temperature");
            ui.label(
                egui::RichText::new(counter(disk.temperature, " °C"))
                    .strong()
                    .size(20.0),
            );
        });
        ui.add_space(20.0);
        ui.vertical(|ui| {
            ui.label("Estimated endurance left");
            let value = disk.wear.map_or_else(
                || "Unavailable".to_owned(),
                |v| format!("{}%", 100u64.saturating_sub(v)),
            );
            ui.label(egui::RichText::new(value).strong().size(20.0));
        });
    });
    ui.label(format!("Endurance source: {}", disk.wear_source()));
    if let Some(wear) = disk.wear {
        ui.add(
            egui::ProgressBar::new(100u64.saturating_sub(wear) as f32 / 100.0)
                .desired_width(ui.available_width())
                .text("Endurance remaining"),
        );
    } else {
        ui.label(disk.diagnostic.as_deref().unwrap_or("Endurance unavailable: the drive or Windows driver did not report a supported wear counter."));
    }
    for volume in &disk.volumes {
        ui.add(egui::Label::new(volume).wrap());
        if let Some(used) = volume_usage(volume) {
            ui.add(
                egui::ProgressBar::new(used / 100.0)
                    .desired_width(ui.available_width())
                    .text(format!("{used:.1}% used")),
            );
        }
    }
    if let Some(s) = &disk.smart {
        if s.warning != 0 {
            ui.colored_label(status_crit(), format!("SMART warning: 0x{:02X}", s.warning));
        }
    } else {
        ui.label("SMART unavailable: the drive or Windows driver did not provide SMART data.");
    }
    egui::CollapsingHeader::new("Advanced SMART details")
        .id_salt(("smart-details", &disk.identity, disk.number, slot))
        .show(ui, |ui| {
            if let Some(reason) = &disk.diagnostic {
                ui.label(reason);
            }
            metric(ui, "Wear used", &counter(disk.wear, "%"));
            metric(ui, "Power-on time", &counter(disk.hours, " h"));
            metric(ui, "Uncorrected reads", &counter(disk.read_errors, ""));
            metric(ui, "Uncorrected writes", &counter(disk.write_errors, ""));
            if let Some(s) = &disk.smart {
                for (i, temp) in &s.temperatures {
                    ui.label(format!("Sensor {i}: {temp} °C"));
                }
                for (name, value) in [("Host writes", s.written_tb), ("Host reads", s.read_tb)] {
                    if let Some(tb) = value {
                        metric(ui, name, &format!("{tb:.3} TB"));
                    }
                }
                metric(ui, "Available spare", &counter(s.spare.map(u64::from), "%"));
                metric(
                    ui,
                    "Spare threshold",
                    &counter(s.threshold.map(u64::from), "%"),
                );
                metric(ui, "Power cycles", &counter(s.cycles, ""));
                metric(ui, "Unsafe shutdowns", &counter(s.unsafe_shutdowns, ""));
                metric(ui, "Media errors", &counter(s.media_errors, ""));
                metric(ui, "Warning flags", &format!("0x{:02X}", s.warning));
                if !s.attributes.is_empty() {
                    ui.label("ATA SMART · vendor-specific raw values");
                    for (id, normalized, raw) in &s.attributes {
                        let label = match id {
                            5 => "Reallocated",
                            197 => "Pending",
                            198 => "Uncorrectable",
                            194 => "Temperature",
                            9 => "Power-on",
                            _ => "",
                        };
                        ui.add(
                            egui::Label::new(format!(
                                "{id} {label} · normalized {normalized} · raw {raw}"
                            ))
                            .wrap(),
                        );
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_volume_usage_without_inventing_values() {
        assert_eq!(
            volume_usage("C: Used space 42.5% · 100.0 GiB free"),
            Some(42.5)
        );
        assert_eq!(
            volume_usage("D: Used space 42,5% · 100,0 GiB free"),
            Some(42.5)
        );
        assert_eq!(volume_usage("unknown"), None);
        assert_eq!(volume_usage("Used space NaN%"), None);
    }
    #[test]
    fn smart_details_toggle_independently() {
        for width in [380., 720., 1200.] {
            let ctx = egui::Context::default();
            ctx.set_visuals(if width == 720. {
                egui::Visuals::light()
            } else {
                egui::Visuals::dark()
            });
            for theme in [egui::Theme::Light, egui::Theme::Dark] {
                ctx.style_mut_of(theme, |style| style.animation_time = 0.0);
            }
            let disks: Vec<DiskHealth> = (0..2)
                .map(|number| {
                    serde_json::from_value(serde_json::json!({
                "Number":number, "Name":"SSD", "Media":"SSD", "Status":"Healthy", "Hours":101+number
            })).unwrap()
                })
                .collect();
            let frame = |events| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 1400.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        for (slot, disk) in disks.iter().enumerate() {
                            card_frame().show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                drive(ui, disk, slot);
                            });
                            ui.add_space(6.0);
                        }
                    },
                );
                out.textures_delta.clear();
                out
            };
            let mut output = frame(vec![]);
            for (index, expected) in [
                (0, [true, false]),
                (1, [true, true]),
                (0, [false, true]),
                (1, [false, false]),
            ] {
                let pos = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t)
                            if t.galley.text().contains("Advanced SMART details") =>
                        {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .nth(index)
                    .unwrap();
                for pressed in [true, false] {
                    frame(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: Default::default(),
                        },
                    ]);
                }
                output = frame(vec![]);
                let shown = ["101 h","102 h"].map(|text| output.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains(text) && s.clip_rect.contains(t.pos + t.galley.size()/2.))));
                assert_eq!(shown, expected, "width {width}, drive {index}");
            }
        }
    }

    #[test]
    fn bounded_and_missing() {
        let mut state = Sensors::default();
        for i in 0..130 {
            state.record("fan".into(), Some(i as f64));
        }
        assert_eq!(state.series["fan"].len(), 120);
        assert_eq!(state.series["fan"][0], 10.);
        state.record("fan".into(), None);
        assert!(state.series.is_empty());
    }
}
