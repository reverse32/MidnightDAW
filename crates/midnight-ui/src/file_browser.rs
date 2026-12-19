//! Pure-Rust modal file browser (zero GTK/portal dependencies) for opening/saving projects
//! and importing/exporting WAV and MIDI files.

use std::path::PathBuf;

use midnight_model::WavBitDepth;

use crate::theme::{
    ACCENT_CYAN, ACCENT_EMERALD, BG_CARD, BG_DARKEST, BORDER, TEXT_MUTED, TEXT_PRIMARY,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileDialogMode {
    OpenProject,
    SaveProject,
    ImportWav,
    ImportMidi,
    ExportWav,
    ExportMidi,
}

impl FileDialogMode {
    pub const fn title(self) -> &'static str {
        match self {
            Self::OpenProject => "Open MidnightDAW Project (.midnight)",
            Self::SaveProject => "Save MidnightDAW Project (.midnight)",
            Self::ImportWav => "Import Audio (.wav)",
            Self::ImportMidi => "Import Standard MIDI (.mid)",
            Self::ExportWav => "Bounce Mixdown to WAV (.wav)",
            Self::ExportMidi => "Export Standard MIDI (.mid)",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::OpenProject | Self::SaveProject => "midnight",
            Self::ImportWav | Self::ExportWav => "wav",
            Self::ImportMidi | Self::ExportMidi => "mid",
        }
    }

    pub const fn is_save(self) -> bool {
        matches!(self, Self::SaveProject | Self::ExportWav | Self::ExportMidi)
    }
}

#[derive(Clone, Debug)]
pub struct FileDialogResult {
    pub mode: FileDialogMode,
    pub path: PathBuf,
    pub wav_depth: WavBitDepth,
    pub normalize_db: Option<f32>,
}

pub struct FileBrowserModal {
    pub open: bool,
    pub mode: FileDialogMode,
    pub current_dir: PathBuf,
    pub filename: String,
    pub entries: Vec<(String, PathBuf, bool)>, // (name, path, is_dir)
    pub wav_depth: WavBitDepth,
    pub normalize: bool,
    pub normalize_target_db: f32,
    pub error: Option<String>,
}

impl FileBrowserModal {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
        Self {
            open: false,
            mode: FileDialogMode::OpenProject,
            current_dir: cwd,
            filename: "project.midnight".to_string(),
            entries: Vec::new(),
            wav_depth: WavBitDepth::Pcm16,
            normalize: false,
            normalize_target_db: -0.3,
            error: None,
        }
    }

    pub fn open_for(&mut self, mode: FileDialogMode, default_stem: &str) {
        self.open = true;
        self.mode = mode;
        self.error = None;
        let ext = mode.extension();
        let clean_stem: String = default_stem
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.filename = if mode.is_save() {
            format!(
                "{}.{ext}",
                if clean_stem.is_empty() {
                    "midnight"
                } else {
                    &clean_stem
                }
            )
        } else {
            String::new()
        };
        self.refresh_entries();
    }

    pub fn refresh_entries(&mut self) {
        self.entries.clear();
        let ext = self.mode.extension();
        let Ok(rd) = std::fs::read_dir(&self.current_dir) else {
            self.error = Some(format!("Cannot read {}", self.current_dir.display()));
            return;
        };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                dirs.push((format!("📁 {name}"), path, true));
            } else {
                let matches_ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case(ext))
                    .unwrap_or(false);
                if matches_ext {
                    files.push((format!("🎵 {name}"), path, false));
                }
            }
        }
        dirs.sort_by_key(|a| a.0.to_lowercase());
        files.sort_by_key(|a| a.0.to_lowercase());
        self.entries.extend(dirs);
        self.entries.extend(files);
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<FileDialogResult> {
        if !self.open {
            return None;
        }
        let mut result = None;
        let mut close_now = false;

        egui::Window::new(self.mode.title())
            .collapsible(false)
            .resizable(true)
            .default_width(540.0)
            .default_height(420.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // Quick directory shortcuts
                ui.horizontal(|ui| {
                    if ui.button("⬆ Up").clicked() {
                        if let Some(parent) = self.current_dir.parent() {
                            self.current_dir = parent.to_path_buf();
                            self.refresh_entries();
                        }
                    }
                    if ui.button("🏠 Home").clicked() {
                        if let Some(home) =
                            std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
                        {
                            self.current_dir = PathBuf::from(home);
                            self.refresh_entries();
                        }
                    }
                    if ui.button("📂 Workspace").clicked() {
                        if let Ok(cwd) = std::env::current_dir() {
                            self.current_dir = cwd;
                            self.refresh_entries();
                        }
                    }
                    if ui.button("🗂 Temp").clicked() {
                        self.current_dir = std::env::temp_dir();
                        self.refresh_entries();
                    }
                    #[cfg(target_os = "windows")]
                    {
                        for letter in b'C'..=b'H' {
                            let root = format!("{}:\\", letter as char);
                            let p = PathBuf::from(&root);
                            if p.exists() && ui.button(format!("{}:", letter as char)).clicked() {
                                self.current_dir = p;
                                self.refresh_entries();
                            }
                        }
                    }
                });

                ui.label(
                    egui::RichText::new(self.current_dir.display().to_string())
                        .size(11.0)
                        .monospace()
                        .color(TEXT_MUTED),
                );
                ui.separator();

                egui::Frame::NONE
                    .fill(BG_DARKEST)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER))
                    .corner_radius(4)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(220.0)
                            .show(ui, |ui| {
                                let mut nav_dir = None;
                                let mut pick_file = None;
                                for (label, path, is_dir) in &self.entries {
                                    let selected = !is_dir
                                        && path.file_name().and_then(|s| s.to_str())
                                            == Some(self.filename.as_str());
                                    let resp = ui.selectable_label(
                                        selected,
                                        egui::RichText::new(label).color(if *is_dir {
                                            ACCENT_CYAN
                                        } else {
                                            TEXT_PRIMARY
                                        }),
                                    );
                                    if resp.clicked() {
                                        if *is_dir {
                                            nav_dir = Some(path.clone());
                                        } else if let Some(fname) =
                                            path.file_name().and_then(|s| s.to_str())
                                        {
                                            self.filename = fname.to_string();
                                        }
                                    }
                                    if resp.double_clicked() && !*is_dir {
                                        pick_file = Some(path.clone());
                                    }
                                }
                                if let Some(d) = nav_dir {
                                    self.current_dir = d;
                                    self.refresh_entries();
                                }
                                if let Some(p) = pick_file {
                                    result = Some(FileDialogResult {
                                        mode: self.mode,
                                        path: p,
                                        wav_depth: self.wav_depth,
                                        normalize_db: self
                                            .normalize
                                            .then_some(self.normalize_target_db),
                                    });
                                    close_now = true;
                                }
                            });
                    });

                if self.mode == FileDialogMode::ExportWav {
                    ui.add_space(4.0);
                    egui::Frame::NONE
                        .fill(BG_CARD)
                        .corner_radius(4)
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Format:");
                                egui::ComboBox::from_id_salt("wav_depth_combo")
                                    .selected_text(self.wav_depth.name())
                                    .show_ui(ui, |ui| {
                                        for d in WavBitDepth::ALL {
                                            ui.selectable_value(&mut self.wav_depth, d, d.name());
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.normalize, "Normalize Peak to:");
                                ui.add_enabled(
                                    self.normalize,
                                    egui::DragValue::new(&mut self.normalize_target_db)
                                        .range(-6.0..=-0.1)
                                        .speed(0.05)
                                        .suffix(" dBFS"),
                                );
                            });
                        });
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("File:");
                    ui.add(egui::TextEdit::singleline(&mut self.filename).desired_width(340.0));
                });

                if let Some(err) = &self.error {
                    ui.colored_label(crate::theme::ACCENT_ROSE, err);
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let confirm_label = if self.mode.is_save() {
                        "Save / Export"
                    } else {
                        "Open"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(confirm_label)
                                    .color(BG_DARKEST)
                                    .strong(),
                            )
                            .fill(ACCENT_EMERALD),
                        )
                        .clicked()
                    {
                        let trimmed = self.filename.trim();
                        if trimmed.is_empty() {
                            self.error = Some("Please enter or select a filename".to_string());
                        } else {
                            let mut p = self.current_dir.join(trimmed);
                            let ext = self.mode.extension();
                            if self.mode.is_save()
                                && p.extension().and_then(|e| e.to_str()) != Some(ext)
                            {
                                p.set_extension(ext);
                            }
                            result = Some(FileDialogResult {
                                mode: self.mode,
                                path: p,
                                wav_depth: self.wav_depth,
                                normalize_db: self.normalize.then_some(self.normalize_target_db),
                            });
                            close_now = true;
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        close_now = true;
                    }
                });
            });

        if close_now {
            self.open = false;
        }
        result
    }
}
