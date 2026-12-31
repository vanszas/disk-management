use crate::actions::{open_in_explorer, open_with_app_chooser, open_with_default_app};
use crate::models::format_bytes;
use crate::safety::classify_path_safety;
use crate::storage::user_protected;
use crate::ui::theme::{
    BtnStyle, accent, accent_subtle, card_frame, colors, is_light_mode, status_badge, status_crit,
    status_safe, status_warn, text_dim, text_muted, text_primary, toolbar_btn,
};
use egui::{Color32, CornerRadius, Margin, RichText, ScrollArea, Sense, Stroke};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Text,
    Document,
    Archive,
    Folder,
    Other,
}

impl MediaKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Video => "VIDEO",
            Self::Audio => "AUDIO",
            Self::Image => "IMAGE",
            Self::Text => "TEXT",
            Self::Document => "DOCUMENT",
            Self::Archive => "ARCHIVE",
            Self::Folder => "FOLDER",
            Self::Other => "FILE",
        }
    }

    pub fn play_cta(self) -> &'static str {
        match self {
            Self::Video => "▶ Play Video",
            Self::Audio => "▶ Play Audio",
            Self::Image => "Preview Image",
            Self::Text => "Open in Editor",
            Self::Document => "Open Document",
            Self::Archive => "Open Archive",
            Self::Folder => "Open in Explorer",
            Self::Other => "Open File",
        }
    }
}

pub fn classify_media_kind(path: &Path, is_folder: bool) -> MediaKind {
    if is_folder {
        return MediaKind::Folder;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "flv" | "3gp" => MediaKind::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" | "opus" => MediaKind::Audio,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "tiff" | "heic" | "svg" => MediaKind::Image,
        "txt" | "md" | "json" | "toml" | "yaml" | "yml" | "log" | "csv" | "ini" | "xml" | "html"
        | "css" | "rs" | "kt" | "py" | "js" | "ts" | "tsx" | "c" | "cpp" | "h" | "sh" | "ps1"
        | "bat" | "cfg" => MediaKind::Text,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" => MediaKind::Document,
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "apk" | "iso" => MediaKind::Archive,
        _ => MediaKind::Other,
    }
}

pub struct SpotlightTarget {
    pub path: PathBuf,
    pub name: String,
    pub size_bytes: u64,
    pub is_folder: bool,
    pub kind: MediaKind,
    pub modified: Option<String>,
    pub protected_reason: Option<String>,
    pub text_snippet: Option<String>,
    pub folder_preview: Vec<(String, bool)>,
    pub confirm_recycle: bool,
    pub confirm_shred: bool,
    pub shrink_busy: bool,
    pub(super) zip_tools: super::zip_tools::ZipTools,
    shrink_result: Arc<Mutex<Option<Result<crate::scanner::advanced::ShrinkResult, String>>>>,
    thumb_pending: Arc<Mutex<Option<Option<egui::ColorImage>>>>,
    thumb_loaded: bool,
    thumb_texture: Option<egui::TextureHandle>,
}

impl SpotlightTarget {
    pub(super) fn open_lock(&mut self) {
        self.zip_tools.open_lock();
    }

    pub(super) fn open_archive(&mut self, ctx: &egui::Context) {
        self.zip_tools.open(ctx, &self.path, self.is_folder);
    }

    pub fn from_path(
        path: PathBuf,
        size_bytes: u64,
        is_folder: bool,
        modified: Option<String>,
    ) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.display().to_string());
        let kind = classify_media_kind(&path, is_folder);
        let protected_reason = classify_path_safety(&path)
            .protected_reason()
            .map(str::to_owned)
            .or_else(|| {
                if user_protected(&path, is_folder) {
                    Some("Contains a protected system or user path".to_owned())
                } else {
                    None
                }
            });

        let text_snippet = if kind == MediaKind::Text && path.is_file() {
            read_text_snippet(&path, 6144)
        } else {
            None
        };

        let mut folder_preview = Vec::new();
        if is_folder
            && path.is_dir()
            && let Ok(entries) = std::fs::read_dir(&path)
        {
            for entry in entries.flatten().take(6) {
                let entry_name = entry.file_name().to_string_lossy().into_owned();
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                folder_preview.push((entry_name, is_dir));
            }
        }

        let thumb_pending = Arc::new(Mutex::new(None));
        let want_thumb = !is_folder
            && matches!(kind, MediaKind::Image | MediaKind::Video | MediaKind::Document)
            && path.is_file();
        if want_thumb {
            let p = path.clone();
            let slot = Arc::clone(&thumb_pending);
            std::thread::spawn(move || {
                let img = load_shell_thumbnail(&p, 512, 320);
                if let Ok(mut g) = slot.lock() {
                    *g = Some(img);
                }
            });
        }

        Self {
            path,
            name,
            size_bytes,
            is_folder,
            kind,
            modified,
            protected_reason,
            text_snippet,
            folder_preview,
            confirm_recycle: false,
            confirm_shred: false,
            shrink_busy: false,
            zip_tools: Default::default(),
            shrink_result: Arc::new(Mutex::new(None)),
            thumb_pending,
            thumb_loaded: !want_thumb,
            thumb_texture: None,
        }
    }
}

/// Loads a cached Windows Explorer shell thumbnail (`IShellItemImageFactory`) into an `egui::ColorImage`.
pub fn load_shell_thumbnail(path: &Path, max_w: i32, max_h: i32) -> Option<egui::ColorImage> {
    load_shell_image(path, max_w.max(32), max_h.max(32), false, false)
}

pub(super) fn load_gallery_thumbnail(path: &Path) -> Option<egui::ColorImage> {
    load_shell_image(path, 224, 144, false, true)
}

pub(super) fn photo_sample(path: &Path) -> Option<egui::ColorImage> {
    load_shell_image(path, 96, 96, false, true)
}

pub(super) fn load_shell_icon(path: &Path) -> Option<egui::ColorImage> {
    load_shell_image(path, 32, 32, true, false)
}

fn load_shell_image(path: &Path, width: i32, height: i32, icon_only: bool, bounded: bool) -> Option<egui::ColorImage> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
        SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
    };
    use windows::core::HSTRING;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, ReleaseDC,
    };

    let hpath = HSTRING::from(path.as_os_str());
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _com = ComGuard(com_hr.is_ok());

    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(&hpath, None) }.ok()?;
    let size = SIZE { cx: width, cy: height };
    let hbmp_wrap = if icon_only {
        unsafe { factory.GetImage(size, SIIGBF_ICONONLY) }.ok()?
    } else {
        let flags = if bounded {
            SIIGBF_THUMBNAILONLY
        } else {
            SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK
        };
        unsafe { factory.GetImage(size, flags) }
            .or_else(|err| if bounded && width == 96 { Err(err) } else { unsafe { factory.GetImage(size, SIIGBF_RESIZETOFIT) } })
            .ok()?
    };

    let hbmp = hbmp_wrap.0 as windows_sys::Win32::Graphics::Gdi::HBITMAP;
    if hbmp.is_null() {
        return None;
    }
    struct BmpGuard(windows_sys::Win32::Graphics::Gdi::HBITMAP);
    impl Drop for BmpGuard {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.0.cast());
            }
        }
    }
    let _bmp_guard = BmpGuard(hbmp);

    let mut bmp: BITMAP = unsafe { std::mem::zeroed() };
    let got = unsafe {
        GetObjectW(
            hbmp.cast(),
            std::mem::size_of::<BITMAP>() as i32,
            (&mut bmp as *mut BITMAP).cast(),
        )
    };
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        return None;
    }
    if bounded && (bmp.bmWidth > width || bmp.bmHeight > height) {
        return None;
    }
    let w = bmp.bmWidth as usize;
    let h = bmp.bmHeight as usize;

    let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: bmp.bmWidth,
        biHeight: -bmp.bmHeight,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..unsafe { std::mem::zeroed() }
    };

    let mut rgba = vec![0u8; w * h * 4];
    let hdc = unsafe { GetDC(std::ptr::null_mut()) };
    if hdc.is_null() {
        return None;
    }
    let scan_lines = unsafe {
        GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            rgba.as_mut_ptr().cast(),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(std::ptr::null_mut(), hdc) };
    if scan_lines == 0 {
        return None;
    }

    let mut all_alpha_zero = true;
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
        if px[3] != 0 {
            all_alpha_zero = false;
        }
    }
    if all_alpha_zero {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

fn read_text_snippet(path: &Path, limit: usize) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(limit.min(6144));
    let mut handle = file.take(limit as u64);
    handle.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotlightAction {
    None,
    Close,
    Drill(PathBuf),
    ScanFolder(PathBuf),
    Recycle(PathBuf, bool),
    Shredded(PathBuf, u64),
    Locked { original: PathBuf, vault: PathBuf },
}

pub fn render_spotlight_overlay(
    ctx: &egui::Context,
    target: &mut SpotlightTarget,
    busy: bool,
    status: &mut Option<String>,
) -> SpotlightAction {
    if !target.is_folder && super::zip_tools::is_vault(&target.path) {
        let dialog = egui::Modal::new(egui::Id::unique("vault_password")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(180.0, 420.0));
            ui.heading("Enter password");
            ui.label(&target.name);
            target.zip_tools.render(ui, &target.path, !busy && target.protected_reason.is_none());
            ui.add_enabled(!target.zip_tools.operation_busy(), egui::Button::new("Close")).clicked()
        });
        return if !target.zip_tools.operation_busy() && (dialog.inner || dialog.should_close()) {
            SpotlightAction::Close
        } else {
            SpotlightAction::None
        };
    }
    let locking = target.zip_tools.lock_busy();
    if !locking && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return SpotlightAction::Close;
    }

    if let Ok(mut guard) = target.shrink_result.try_lock()
        && let Some(res) = guard.take()
    {
        target.shrink_busy = false;
        *status = Some(match res {
            Ok(sr) => {
                let saved = sr.original_bytes.saturating_sub(sr.new_bytes);
                format!(
                    "Shrunk copy saved ({} -> {}, saved {}): {}",
                    format_bytes(sr.original_bytes),
                    format_bytes(sr.new_bytes),
                    format_bytes(saved),
                    sr.output_path.display()
                )
            }
            Err(e) => e,
        });
    }

    if !target.thumb_loaded
        && let Ok(mut guard) = target.thumb_pending.try_lock()
        && let Some(maybe_img) = guard.take()
    {
        target.thumb_loaded = true;
        if let Some(color_img) = maybe_img {
            target.thumb_texture = Some(ctx.load_texture(
                format!("dm_thumb_{}", target.path.display()),
                color_img,
                egui::TextureOptions::LINEAR,
            ));
        }
        ctx.request_repaint();
    }

    let screen = ctx.content_rect();
    let mut action = SpotlightAction::None;

    // Full-screen frosted/blurred dimmer scrim catching all hover and click events behind the card.
    egui::Area::new(egui::Id::unique("dm_spotlight_backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            let veil = if is_light_mode() {
                Color32::from_rgba_unmultiplied(232, 238, 235, 214)
            } else {
                Color32::from_rgba_unmultiplied(6, 9, 12, 212)
            };
            let soft_mist = if is_light_mode() {
                Color32::from_rgba_unmultiplied(255, 255, 255, 55)
            } else {
                Color32::from_rgba_unmultiplied(22, 34, 28, 70)
            };
            ui.painter().rect_filled(rect, CornerRadius::ZERO, veil);
            ui.painter().rect_filled(rect.shrink(12.0), CornerRadius::same(18), soft_mist);
            if !locking && resp.clicked() {
                action = SpotlightAction::Close;
            }
        });

    if action != SpotlightAction::None {
        return action;
    }

    let card_w = (screen.width() - 36.0).clamp(260.0, 560.0);
    egui::Area::new(egui::Id::unique("dm_spotlight_card"))
        .order(egui::Order::Tooltip)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            let c = colors();
            egui::Frame::new()
                .fill(c.surface)
                .stroke(Stroke::new(1.5, accent()))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    if locking {
                        ui.heading("Locking item");
                        target.zip_tools.render(ui, &target.path, false);
                        if let Some(vault) = target.zip_tools.take_locked_item() {
                            action = SpotlightAction::Locked { original: target.path.clone(), vault };
                        } else if !target.zip_tools.lock_busy() {
                            ctx.request_repaint();
                        }
                        return;
                    }
                    ui.spacing_mut().item_spacing.y = 9.0;

                    ui.horizontal(|ui| {
                        let badge_col = match target.kind {
                            MediaKind::Video | MediaKind::Audio => accent(),
                            MediaKind::Image => Color32::from_rgb(56, 189, 248),
                            MediaKind::Folder => status_warn(),
                            _ => text_muted(),
                        };
                        status_badge(ui, target.kind.badge(), badge_col);
                        ui.label(
                            RichText::new(&target.name)
                                .size(15.5)
                                .strong()
                                .color(text_primary()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if toolbar_btn(ui, "✕ Close", BtnStyle::Ghost, true).clicked() {
                                action = SpotlightAction::Close;
                            }
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Size: {}", format_bytes(target.size_bytes)))
                                .size(12.0)
                                .strong()
                                .color(text_primary()),
                        );
                        if let Some(ref modified) = target.modified {
                            ui.label(
                                RichText::new(format!("· Modified: {modified}"))
                                    .size(12.0)
                                    .color(text_muted()),
                            );
                        }
                        if let Some(ref reason) = target.protected_reason {
                            status_badge(ui, "Protected", status_crit()).on_hover_text(reason);
                        } else {
                            status_badge(ui, "Safe to inspect", status_safe());
                        }
                    });

                    card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new(target.path.display().to_string())
                                .size(11.5)
                                .monospace()
                                .color(text_dim()),
                        );
                    });

                    if let Some(ref snippet) = target.text_snippet {
                        card_frame().show(ui, |ui| {
                            ui.label(RichText::new("File Preview").size(11.5).strong().color(text_muted()));
                            ScrollArea::vertical()
                                .id_salt("spotlight_text_preview")
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(snippet)
                                                .size(11.5)
                                                .monospace()
                                                .color(text_primary()),
                                        )
                                        .wrap(),
                                    );
                                });
                        });
                    } else if target.is_folder {
                        card_frame().show(ui, |ui| {
                            ui.label(RichText::new("Folder Contents Preview").size(11.5).strong().color(text_muted()));
                            if target.folder_preview.is_empty() {
                                ui.label(RichText::new("Empty or unreadable directory.").size(11.5).color(text_dim()));
                            } else {
                                for (child, is_dir) in &target.folder_preview {
                                    let prefix = if *is_dir { "[DIR]" } else { "[FILE]" };
                                    ui.label(
                                        RichText::new(format!("{prefix} {child}"))
                                            .size(11.5)
                                            .monospace()
                                            .color(text_primary()),
                                    );
                                }
                            }
                        });
                    } else {
                        if let Some(ref tex) = target.thumb_texture {
                            card_frame().show(ui, |ui| {
                                let [tw, th] = tex.size();
                                let max_w = (card_w - 28.0).min(420.0);
                                let max_h = 200.0;
                                let scale = (max_w / tw.max(1) as f32).min(max_h / th.max(1) as f32).min(1.0);
                                let draw_size = egui::vec2((tw as f32) * scale, (th as f32) * scale);
                                ui.vertical_centered(|ui| {
                                    ui.add(
                                        egui::Image::new((tex.id(), draw_size))
                                            .corner_radius(CornerRadius::same(8)),
                                    );
                                });
                            });
                        } else if !target.thumb_loaded {
                            ui.label(
                                RichText::new("Loading inline preview thumbnail...")
                                    .size(11.0)
                                    .color(text_dim()),
                            );
                        }

                        egui::Frame::new()
                            .fill(accent_subtle())
                            .stroke(Stroke::new(1.0, c.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Play or inspect with any supporting app before deleting:")
                                            .size(12.0)
                                            .color(text_primary()),
                                    );
                                    if toolbar_btn(ui, "Choose App...", BtnStyle::Primary, true)
                                        .on_hover_text("Pick which Windows app should play or open this file")
                                        .clicked()
                                    {
                                        match open_with_app_chooser(&target.path) {
                                            Ok(()) => *status = Some(format!("Opened app chooser for {}.", target.name)),
                                            Err(err) => *status = Some(err),
                                        }
                                    }
                                    if toolbar_btn(ui, target.kind.play_cta(), BtnStyle::Secondary, true).clicked() {
                                        match open_with_default_app(&target.path) {
                                            Ok(()) => *status = Some(format!("Opened {} in default app.", target.name)),
                                            Err(err) => *status = Some(err),
                                        }
                                    }
                                });
                            });
                    }

                    target.zip_tools.render(ui, &target.path, !busy && target.protected_reason.is_none());

                    if let Some(msg) = status {
                        ui.label(RichText::new(msg.as_str()).size(11.5).color(status_warn()));
                    }

                    ui.separator();

                    ui.horizontal_wrapped(|ui| {
                        if target.is_folder {
                            if toolbar_btn(ui, "Drill into Folder", BtnStyle::Primary, true).clicked() {
                                action = SpotlightAction::Drill(target.path.clone());
                            }
                            if toolbar_btn(ui, "Scan Folder", BtnStyle::Secondary, !busy).clicked() {
                                action = SpotlightAction::ScanFolder(target.path.clone());
                            }
                        } else {
                            if toolbar_btn(ui, "Choose App...", BtnStyle::Primary, true)
                                .on_hover_text("Pick which Windows app should play or open this file")
                                .clicked()
                            {
                                match open_with_app_chooser(&target.path) {
                                    Ok(()) => *status = Some(format!("Opened app chooser for {}.", target.name)),
                                    Err(err) => *status = Some(err),
                                }
                            }
                            if toolbar_btn(ui, target.kind.play_cta(), BtnStyle::Secondary, true).clicked() {
                                match open_with_default_app(&target.path) {
                                    Ok(()) => *status = Some(format!("Opened {} in default app.", target.name)),
                                    Err(err) => *status = Some(err),
                                }
                            }
                            if matches!(target.kind, MediaKind::Image | MediaKind::Video) {
                                let lbl = if target.shrink_busy { "Shrinking..." } else { "Shrink Copy" };
                                if toolbar_btn(ui, lbl, BtnStyle::Secondary, !target.shrink_busy && !busy)
                                    .on_hover_text("Create a compressed copy alongside the original without deleting")
                                    .clicked()
                                {
                                    target.shrink_busy = true;
                                    *status = Some(format!("Compressing {}...", target.name));
                                    let p = target.path.clone();
                                    let slot = Arc::clone(&target.shrink_result);
                                    let ctx_c = ctx.clone();
                                    std::thread::spawn(move || {
                                        let r = crate::scanner::advanced::shrink_media_file(&p);
                                        if let Ok(mut g) = slot.lock() {
                                            *g = Some(r);
                                        }
                                        ctx_c.request_repaint();
                                    });
                                }
                            }
                        }

                        if toolbar_btn(ui, "Show in Explorer", BtnStyle::Secondary, true).clicked() {
                            open_in_explorer(&target.path);
                        }
                        if toolbar_btn(ui, "Copy Path", BtnStyle::Ghost, true).clicked() {
                            ctx.copy_text(target.path.display().to_string());
                            *status = Some("Path copied to clipboard.".to_owned());
                        }

                        if target.protected_reason.is_none() {
                            if target.confirm_recycle {
                                if toolbar_btn(ui, "Confirm Recycle", BtnStyle::Danger, !busy).clicked() {
                                    action = SpotlightAction::Recycle(target.path.clone(), target.is_folder);
                                }
                                if toolbar_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                                    target.confirm_recycle = false;
                                }
                            } else if toolbar_btn(ui, "Move to Recycle Bin", BtnStyle::Danger, !busy).clicked() {
                                target.confirm_recycle = true;
                                target.confirm_shred = false;
                            }

                            if !target.is_folder {
                                if target.confirm_shred {
                                    if toolbar_btn(ui, "Confirm Irreversible Shred", BtnStyle::Danger, !busy).clicked() {
                                        match crate::scanner::pro_tools::shred_file_secure(&target.path) {
                                            Ok(bytes) => {
                                                action = SpotlightAction::Shredded(target.path.clone(), bytes);
                                            }
                                            Err(err) => {
                                                target.confirm_shred = false;
                                                *status = Some(err);
                                            }
                                        }
                                    }
                                    if toolbar_btn(ui, "Cancel Shred", BtnStyle::Ghost, true).clicked() {
                                        target.confirm_shred = false;
                                    }
                                } else if toolbar_btn(ui, "Shred Permanently", BtnStyle::Ghost, !busy)
                                    .on_hover_text("Overwrite file with random bytes and zeros before permanently deleting")
                                    .clicked()
                                {
                                    target.confirm_shred = true;
                                    target.confirm_recycle = false;
                                }
                            }
                        }
                    });
                });
        });

    action
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires local image and H.264 MP4 fixtures and Windows thumbnail providers"]
    fn native_media_thumbnails_contain_decoded_pixels() {
        let directory = std::path::PathBuf::from(
            std::env::var_os("DISKMGMT_MEDIA_FIXTURES").expect("fixture directory"),
        );
        for name in ["photo.png", "clip.mp4"] {
            let thumbnail = super::load_gallery_thumbnail(&directory.join(name))
                .unwrap_or_else(|| panic!("No thumbnail for {name}"));
            assert!(thumbnail.size[0] >= 160 && thumbnail.size[1] >= 90, "{name}");
            assert!(thumbnail.pixels.windows(2).any(|pair| pair[0] != pair[1]), "{name}");
        }
    }

    use super::*;

    #[test]
    fn classifies_media_and_folder_kinds() {
        assert_eq!(classify_media_kind(Path::new("clip.mp4"), false), MediaKind::Video);
        assert_eq!(classify_media_kind(Path::new("song.MP3"), false), MediaKind::Audio);
        assert_eq!(classify_media_kind(Path::new("shot.PNG"), false), MediaKind::Image);
        assert_eq!(classify_media_kind(Path::new("notes.md"), false), MediaKind::Text);
        assert_eq!(classify_media_kind(Path::new("any"), true), MediaKind::Folder);
        assert_eq!(classify_media_kind(Path::new("blob.bin"), false), MediaKind::Other);
    }

    #[test]
    fn loads_text_snippet_into_spotlight_target() {
        let dir = std::env::temp_dir().join(format!("dm-preview-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("sample.txt");
        std::fs::write(&file, "hello spotlight preview").unwrap();

        let target = SpotlightTarget::from_path(file.clone(), 23, false, Some("2026-12-06".into()));
        assert_eq!(target.kind, MediaKind::Text);
        assert_eq!(target.text_snippet.as_deref(), Some("hello spotlight preview"));

        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }
}
