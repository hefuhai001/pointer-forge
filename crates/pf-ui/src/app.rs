use crate::i18n::Lang;
use crate::preview::{PreviewBackground, PreviewState};
use egui::{
    Align, Align2, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Layout,
    RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use egui_file_dialog::FileDialog;
use pf_backends::detect_backend;
use pf_core::{AppPaths, RoleId, Theme, ThemeSummary};
use pf_format::ThemeStore;
use pf_platform::{
    ApplyOptions, ApplyOutcome, BackendCapability, PendingApply, SupportLevel, SystemSnapshot,
    apply_theme, list_backups, now_unix_millis, pending_apply, restore_latest,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
const SUCCESS: Color32 = Color32::from_rgb(52, 211, 153);
const WARNING: Color32 = Color32::from_rgb(251, 191, 36);
const DANGER: Color32 = Color32::from_rgb(248, 113, 113);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Library,
    Editor,
    Import,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogPurpose {
    Import,
    RoleImage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
struct StatusMessage {
    kind: StatusKind,
    text: String,
}

enum TaskResult {
    Apply(Result<ApplyOutcome, String>),
    Restore(Result<SystemSnapshot, String>),
}

struct EditorState {
    theme: Theme,
    selected_role: RoleId,
    selected_variant: usize,
    dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorAction {
    ReplaceImage,
    RemoveRole,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct UiSettings {
    lang: Option<String>,
    dark_mode: Option<bool>,
    apply_size: Option<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ActiveThemeFile {
    theme_id: String,
}

pub struct PointerForgeApp {
    paths: AppPaths,
    store: ThemeStore,
    capability: BackendCapability,
    lang: Lang,
    dark_mode: bool,
    view: View,
    summaries: Vec<ThemeSummary>,
    editor: Option<EditorState>,
    active_theme_id: Option<String>,
    pending: Option<PendingApply>,
    file_dialog: FileDialog,
    dialog_purpose: DialogPurpose,
    task_rx: Option<Receiver<TaskResult>>,
    busy: Option<String>,
    status: Option<StatusMessage>,
    preview: PreviewState,
    apply_size: Option<u16>,
    library_previews: HashMap<String, TextureHandle>,
    last_import: Option<ThemeSummary>,
    last_import_warnings: Vec<String>,
}

impl PointerForgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Option<AppPaths>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let paths =
            paths.unwrap_or_else(|| AppPaths::discover().unwrap_or_else(|_| AppPaths::at(".")));
        let _ = paths.ensure();
        let store = ThemeStore::open(paths.clone()).expect("open theme store");
        let backend = detect_backend(paths.clone());
        let capability = backend.probe();
        let settings = load_settings(&paths);
        let lang = settings
            .lang
            .as_deref()
            .map(Lang::parse)
            .unwrap_or(Lang::Zh);
        let dark_mode = settings.dark_mode.unwrap_or(true);
        let apply_size = settings.apply_size;

        let mut summaries = store.list().unwrap_or_default();
        if summaries.is_empty() {
            let sample = pf_render::sample_theme();
            if store.save(&sample).is_ok() {
                summaries = store.list().unwrap_or_default();
            }
        }
        let active_theme_id = load_active_theme(&paths);
        let pending = pending_apply(&paths).ok().flatten();
        let file_dialog = FileDialog::new()
            .add_file_filter_extensions(
                "Cursor themes",
                vec![
                    "pforge", "cur", "ani", "zip", "png", "gif", "svg", "jpg", "jpeg", "webp",
                ],
            )
            .default_file_filter("Cursor themes")
            .title("Import cursor theme");

        let mut app = Self {
            paths,
            store,
            capability,
            lang,
            dark_mode,
            view: View::Library,
            summaries,
            editor: None,
            active_theme_id,
            pending,
            file_dialog,
            dialog_purpose: DialogPurpose::Import,
            task_rx: None,
            busy: None,
            status: None,
            preview: PreviewState::new(),
            apply_size,
            library_previews: HashMap::new(),
            last_import: None,
            last_import_warnings: Vec::new(),
        };
        if app.pending.is_some() {
            app.set_status(
                StatusKind::Warning,
                app.lang
                    .tr(
                        "检测到上次未完成的应用事务，可点击顶部“恢复”回滚。",
                        "An unfinished apply transaction was found. Use Restore to roll back.",
                    )
                    .to_string(),
            );
        }
        app.apply_visuals(&cc.egui_ctx);
        app
    }

    fn apply_visuals(&self, ctx: &Context) {
        let mut visuals = if self.dark_mode {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.selection.bg_fill = ACCENT;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.hyperlink_color = ACCENT;
        ctx.set_visuals(visuals);
    }

    fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status = Some(StatusMessage {
            kind,
            text: text.into(),
        });
    }

    fn save_settings(&self) {
        let settings = UiSettings {
            lang: Some(self.lang.as_str().to_string()),
            dark_mode: Some(self.dark_mode),
            apply_size: self.apply_size,
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&settings) {
            let _ = std::fs::create_dir_all(self.paths.config_root());
            let _ = std::fs::write(self.paths.config_root().join("ui.json"), bytes);
        }
    }

    fn reload_summaries(&mut self) {
        self.summaries = self.store.list().unwrap_or_default();
        self.library_previews.clear();
    }

    fn has_backups(&self) -> bool {
        list_backups(&self.paths)
            .map(|backups| !backups.is_empty())
            .unwrap_or(false)
    }

    fn can_apply(&self) -> bool {
        self.capability.available
            && self.capability.level != SupportLevel::L3
            && self.busy.is_none()
    }

    fn open_dialog(&mut self, purpose: DialogPurpose) {
        self.dialog_purpose = purpose;
        self.file_dialog.pick_file();
    }

    fn poll_file_dialog(&mut self, ctx: &Context) {
        self.file_dialog.update(ctx);
        if let Some(path) = self.file_dialog.take_picked() {
            match self.dialog_purpose {
                DialogPurpose::Import => self.import_path(&path),
                DialogPurpose::RoleImage => self.replace_role_image(&path),
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &Context) {
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            self.import_path(&path);
        }
    }

    fn poll_task(&mut self, ctx: &Context) {
        let Some(rx) = self.task_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.busy = None;
                self.handle_task_result(result);
            }
            Err(TryRecvError::Empty) => {
                self.task_rx = Some(rx);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(TryRecvError::Disconnected) => {
                self.busy = None;
                self.set_status(
                    StatusKind::Error,
                    self.lang.tr(
                        "后台任务异常终止。",
                        "The background task stopped unexpectedly.",
                    ),
                );
            }
        }
    }

    fn handle_task_result(&mut self, result: TaskResult) {
        match result {
            TaskResult::Apply(Ok(outcome)) => {
                let report = outcome.report;
                self.active_theme_id = Some(report.theme_id.clone());
                save_active_theme(&self.paths, &report.theme_id);
                self.pending = None;
                let mut text = format!(
                    "{} '{}' · {} · {}",
                    self.lang.tr("已应用", "Applied"),
                    report.theme_name,
                    report.level.label(),
                    self.lang.tr("校验通过", "verification passed")
                );
                if report.requires_restart {
                    text.push_str(&format!(
                        " · {}",
                        self.lang.tr(
                            "部分应用需重启或重新登录",
                            "some apps may need a restart or re-login"
                        )
                    ));
                }
                self.set_status(StatusKind::Success, text);
                if !report.warnings.is_empty() {
                    self.set_status(
                        StatusKind::Warning,
                        format!(
                            "{} {}",
                            self.lang.tr("已应用，但请注意：", "Applied with notes:"),
                            report.warnings.join(" ")
                        ),
                    );
                }
            }
            TaskResult::Apply(Err(err)) => {
                self.pending = pending_apply(&self.paths).ok().flatten();
                self.set_status(
                    StatusKind::Error,
                    format!("{}: {err}", self.lang.tr("应用失败", "Apply failed")),
                );
            }
            TaskResult::Restore(Ok(_snapshot)) => {
                self.active_theme_id = None;
                clear_active_theme(&self.paths);
                self.pending = None;
                self.set_status(
                    StatusKind::Success,
                    self.lang.tr(
                        "已恢复应用前的系统光标设置。",
                        "Restored the pre-apply cursor settings.",
                    ),
                );
            }
            TaskResult::Restore(Err(err)) => {
                self.pending = pending_apply(&self.paths).ok().flatten();
                self.set_status(
                    StatusKind::Error,
                    format!("{}: {err}", self.lang.tr("恢复失败", "Restore failed")),
                );
            }
        }
    }

    fn start_apply(&mut self, theme: Theme) {
        if self.busy.is_some() {
            return;
        }
        if !self.capability.available || self.capability.level == SupportLevel::L3 {
            self.set_status(
                StatusKind::Warning,
                self.lang.tr(
                    "当前平台仅支持编辑与导出，不会修改系统指针。",
                    "This platform supports editing and export only; the system cursor is not modified.",
                ),
            );
            return;
        }
        let paths = self.paths.clone();
        let options = ApplyOptions {
            size_px: self.apply_size,
        };
        let (tx, rx) = mpsc::channel();
        self.task_rx = Some(rx);
        self.busy = Some(
            self.lang
                .tr("正在应用主题并校验…", "Applying theme and verifying…")
                .to_string(),
        );
        self.status = None;
        std::thread::spawn(move || {
            let backend = detect_backend(paths.clone());
            let result = apply_theme(backend.as_ref(), &paths, &theme, &options)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(TaskResult::Apply(result));
        });
    }

    fn start_restore(&mut self) {
        if self.busy.is_some() {
            return;
        }
        let paths = self.paths.clone();
        let (tx, rx) = mpsc::channel();
        self.task_rx = Some(rx);
        self.busy = Some(
            self.lang
                .tr("正在恢复应用前的设置…", "Restoring pre-apply settings…")
                .to_string(),
        );
        self.status = None;
        std::thread::spawn(move || {
            let backend = detect_backend(paths.clone());
            let result = restore_latest(backend.as_ref(), &paths).map_err(|err| format!("{err:#}"));
            let _ = tx.send(TaskResult::Restore(result));
        });
    }

    fn apply_from_library(&mut self, theme_id: &str) {
        match self.store.load(theme_id) {
            Ok(theme) => self.start_apply(theme),
            Err(err) => self.set_status(
                StatusKind::Error,
                format!(
                    "{}: {err}",
                    self.lang.tr("无法读取主题", "Could not load theme")
                ),
            ),
        }
    }

    fn apply_from_editor(&mut self) {
        let dirty = self
            .editor
            .as_ref()
            .map(|editor| editor.dirty)
            .unwrap_or(false);
        if dirty && !self.save_editor() {
            return;
        }
        let Some(theme) = self.editor.as_ref().map(|editor| editor.theme.clone()) else {
            return;
        };
        self.start_apply(theme);
    }

    fn save_editor(&mut self) -> bool {
        let Some(theme) = self.editor.as_ref().map(|editor| editor.theme.clone()) else {
            return false;
        };
        if let Err(err) = theme.validate() {
            self.set_status(
                StatusKind::Error,
                format!(
                    "{}: {err}",
                    self.lang.tr("主题校验失败", "Theme validation failed")
                ),
            );
            return false;
        }
        match self.store.save(&theme) {
            Ok(_) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.dirty = false;
                }
                self.reload_summaries();
                self.set_status(
                    StatusKind::Success,
                    self.lang.tr(
                        "主题已保存到本地主题库。",
                        "Theme saved to the local library.",
                    ),
                );
                true
            }
            Err(err) => {
                self.set_status(
                    StatusKind::Error,
                    format!("{}: {err}", self.lang.tr("保存失败", "Save failed")),
                );
                false
            }
        }
    }

    fn export_theme(&mut self, theme_id: &str) {
        let theme = match self.store.load(theme_id) {
            Ok(theme) => theme,
            Err(err) => {
                self.set_status(
                    StatusKind::Error,
                    format!(
                        "{}: {err}",
                        self.lang.tr("无法读取主题", "Could not load theme")
                    ),
                );
                return;
            }
        };
        let out_dir = self.paths.root().join("exports").join(theme_id);
        let result = (|| -> Result<(), String> {
            std::fs::create_dir_all(&out_dir).map_err(|err| err.to_string())?;
            pf_format::export_pforge(&theme, &out_dir.join("theme.pforge"))
                .map_err(|err| err.to_string())?;
            pf_format::export_cur_ani(&theme, &out_dir.join("win"))
                .map_err(|err| err.to_string())?;
            let name = format!("pforge-{}", theme.id.replace('.', "-"));
            pf_format::export_xcursor_theme(&theme, &out_dir.join("xcursor"), &name)
                .map_err(|err| err.to_string())?;
            Ok(())
        })();
        match result {
            Ok(()) => self.set_status(
                StatusKind::Success,
                format!(
                    "{}: {}",
                    self.lang.tr(
                        "已导出 .pforge、Windows 与 Xcursor 格式到",
                        "Exported .pforge, Windows, and Xcursor formats to"
                    ),
                    out_dir.display()
                ),
            ),
            Err(err) => self.set_status(
                StatusKind::Error,
                format!("{}: {err}", self.lang.tr("导出失败", "Export failed")),
            ),
        }
    }

    fn delete_theme(&mut self, theme_id: &str) {
        if self.active_theme_id.as_deref() == Some(theme_id) {
            self.set_status(
                StatusKind::Warning,
                self.lang.tr(
                    "该主题正在生效，请先恢复系统指针再删除。",
                    "This theme is currently active. Restore the system cursor before deleting it.",
                ),
            );
            return;
        }
        match self.store.delete(theme_id) {
            Ok(()) => {
                if self.editor.as_ref().map(|editor| editor.theme.id.as_str()) == Some(theme_id) {
                    self.editor = None;
                    if self.view == View::Editor {
                        self.view = View::Library;
                    }
                }
                self.reload_summaries();
                self.set_status(
                    StatusKind::Success,
                    self.lang
                        .tr("主题已从主题库删除。", "Theme deleted from the library."),
                );
            }
            Err(err) => self.set_status(
                StatusKind::Error,
                format!("{}: {err}", self.lang.tr("删除失败", "Delete failed")),
            ),
        }
    }

    fn load_editor(&mut self, theme_id: &str) {
        match self.store.load(theme_id) {
            Ok(theme) => {
                let selected_role = theme.roles.keys().next().copied().unwrap_or(RoleId::Arrow);
                self.editor = Some(EditorState {
                    theme,
                    selected_role,
                    selected_variant: 0,
                    dirty: false,
                });
                self.preview.clear();
                self.view = View::Editor;
                self.status = None;
            }
            Err(err) => self.set_status(
                StatusKind::Error,
                format!(
                    "{}: {err}",
                    self.lang.tr("无法读取主题", "Could not load theme")
                ),
            ),
        }
    }

    fn new_theme(&mut self) {
        let mut theme = Theme::new(
            format!("pforge.custom.{}", now_unix_millis()),
            "My Cursor Theme",
        );
        theme.author = None;
        theme.license = Some("CC0-1.0".into());
        self.editor = Some(EditorState {
            theme,
            selected_role: RoleId::Arrow,
            selected_variant: 0,
            dirty: true,
        });
        self.preview.clear();
        self.view = View::Editor;
        self.set_status(
            StatusKind::Info,
            self.lang.tr(
                "在右侧点击“导入图片替换”为角色添加素材，至少添加一个角色后保存。",
                "Use 'Replace with image' to add at least one role, then save.",
            ),
        );
    }

    fn create_sample(&mut self) {
        let theme = pf_render::sample_theme();
        match self.store.save(&theme) {
            Ok(summary) => {
                self.reload_summaries();
                self.last_import = Some(summary);
                self.last_import_warnings.clear();
                self.set_status(
                    StatusKind::Success,
                    self.lang.tr(
                        "已创建原创示例主题 Aurora Glass。",
                        "Created the original sample theme Aurora Glass.",
                    ),
                );
            }
            Err(err) => self.set_status(
                StatusKind::Error,
                format!(
                    "{}: {err}",
                    self.lang
                        .tr("创建示例主题失败", "Could not create sample theme")
                ),
            ),
        }
    }

    fn import_path(&mut self, path: &Path) {
        match pf_format::import_path(path) {
            Ok(result) => match self.store.save(&result.theme) {
                Ok(summary) => {
                    self.reload_summaries();
                    self.last_import = Some(summary.clone());
                    self.last_import_warnings = result.warnings.clone();
                    if result.warnings.is_empty() {
                        self.set_status(
                            StatusKind::Success,
                            format!(
                                "{} '{}' · {} {}",
                                self.lang.tr("已导入", "Imported"),
                                summary.name,
                                summary.role_count,
                                self.lang.tr("个角色", "roles")
                            ),
                        );
                    } else {
                        self.set_status(
                            StatusKind::Warning,
                            format!(
                                "{} '{}' · {}",
                                self.lang
                                    .tr("已导入，但有提示：", "Imported with warnings:"),
                                summary.name,
                                result.warnings.join("; ")
                            ),
                        );
                    }
                }
                Err(err) => self.set_status(
                    StatusKind::Error,
                    format!(
                        "{}: {err}",
                        self.lang
                            .tr("保存导入主题失败", "Could not save imported theme")
                    ),
                ),
            },
            Err(err) => self.set_status(
                StatusKind::Error,
                format!("{}: {err}", self.lang.tr("导入失败", "Import failed")),
            ),
        }
    }

    fn replace_role_image(&mut self, path: &Path) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let role = editor.selected_role;
        match pf_render::import_image_file(path) {
            Ok(imported) => {
                let Some(imported_role) = imported.roles.get(&RoleId::Arrow) else {
                    self.set_status(
                        StatusKind::Error,
                        self.lang
                            .tr("图片中没有可用帧。", "The image contains no usable frames."),
                    );
                    return;
                };
                let Some(mut variant) = imported_role.variants.first().cloned() else {
                    return;
                };
                if let Some(frame) = variant.frames.first() {
                    variant.hotspot = role.default_hotspot(frame.image.width, frame.image.height);
                }
                editor.theme.roles.insert(
                    role,
                    pf_core::Role {
                        variants: vec![variant],
                    },
                );
                editor.selected_variant = 0;
                editor.dirty = true;
                self.preview.clear();
                self.set_status(
                    StatusKind::Success,
                    format!(
                        "{} {}",
                        self.lang.tr("已替换角色素材：", "Replaced role artwork:"),
                        role.as_str()
                    ),
                );
            }
            Err(err) => self.set_status(
                StatusKind::Error,
                format!(
                    "{}: {err}",
                    self.lang.tr("读取图片失败", "Could not read image")
                ),
            ),
        }
    }

    fn remove_selected_role(&mut self) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let role = editor.selected_role;
        if editor.theme.roles.remove(&role).is_some() {
            editor.selected_variant = 0;
            editor.dirty = true;
            self.preview.clear();
            self.set_status(
                StatusKind::Info,
                format!(
                    "{} {}",
                    self.lang.tr("已移除角色：", "Removed role:"),
                    role.as_str()
                ),
            );
        }
    }

    fn library_preview(&mut self, ctx: &Context, theme_id: &str) -> Option<egui::TextureId> {
        if let Some(texture) = self.library_previews.get(theme_id) {
            return Some(texture.id());
        }
        let theme = self.store.load(theme_id).ok()?;
        let frame = theme
            .roles
            .get(&RoleId::Arrow)
            .or_else(|| theme.roles.values().next())
            .and_then(|role| role.variants.first())
            .and_then(|variant| variant.frames.first())?;
        let image = &frame.image;
        let color_image = egui::ColorImage::from_rgba_unmultiplied(
            [image.width as usize, image.height as usize],
            &image.pixels,
        );
        let texture = ctx.load_texture(
            format!("library-{theme_id}"),
            color_image,
            TextureOptions::LINEAR,
        );
        let id = texture.id();
        self.library_previews.insert(theme_id.to_string(), texture);
        Some(id)
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        egui::Panel::top("top_bar").exact_size(56.0).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("PointerForge")
                        .strong()
                        .size(20.0)
                        .color(ACCENT),
                );
                ui.label(
                    RichText::new(self.lang.tr("指针工坊", "Cursor Studio"))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(14.0);
                self.active_chip(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    if ui
                        .add_enabled(
                            self.busy.is_none()
                                && (self.active_theme_id.is_some() || self.has_backups()),
                            egui::Button::new(format!("↩ {}", self.lang.tr("恢复", "Restore"))),
                        )
                        .on_hover_text(self.lang.tr(
                            "恢复最近一次应用前的系统光标设置",
                            "Restore the most recent pre-apply cursor settings",
                        ))
                        .clicked()
                    {
                        self.start_restore();
                    }
                    if ui
                        .button(if self.dark_mode { "☀" } else { "🌙" })
                        .on_hover_text(self.lang.tr("切换浅色/深色", "Toggle light/dark"))
                        .clicked()
                    {
                        self.dark_mode = !self.dark_mode;
                        self.save_settings();
                    }
                    if ui
                        .button(self.lang.label())
                        .on_hover_text(self.lang.tr("切换语言", "Switch language"))
                        .clicked()
                    {
                        self.lang = match self.lang {
                            Lang::Zh => Lang::En,
                            Lang::En => Lang::Zh,
                        };
                        self.save_settings();
                    }
                    if ui
                        .button(format!("⚙ {}", self.lang.tr("设置", "Settings")))
                        .clicked()
                    {
                        self.view = View::Settings;
                    }
                });
            });
        });
    }

    fn active_chip(&self, ui: &mut Ui) {
        let (text, color) = if let Some(active_id) = &self.active_theme_id {
            let name = self
                .summaries
                .iter()
                .find(|summary| &summary.id == active_id)
                .map(|summary| summary.name.clone())
                .unwrap_or_else(|| active_id.clone());
            (
                format!("{} · {name}", self.lang.tr("当前生效", "Active")),
                SUCCESS,
            )
        } else {
            (
                self.lang
                    .tr("未应用 · 系统默认", "Not applied · system default")
                    .to_string(),
                ui.visuals().weak_text_color(),
            )
        };
        egui::Frame::NONE
            .fill(ui.visuals().widgets.noninteractive.bg_fill)
            .corner_radius(14)
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, color);
                    ui.label(RichText::new(text).size(12.0));
                });
            });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("status_bar")
            .exact_size(34.0)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(6.0);
                    if let Some(busy) = &self.busy {
                        ui.spinner();
                        ui.label(RichText::new(busy).size(12.0));
                    } else if let Some(status) = self.status.clone() {
                        let color = match status.kind {
                            StatusKind::Info => ui.visuals().text_color(),
                            StatusKind::Success => SUCCESS,
                            StatusKind::Warning => WARNING,
                            StatusKind::Error => DANGER,
                        };
                        ui.label(RichText::new(status.text).size(12.0).color(color));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                self.status = None;
                            }
                        });
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {}",
                                self.capability.platform.display_name(),
                                self.capability.backend_name,
                                self.capability.level.label()
                            ))
                            .size(12.0)
                            .color(ui.visuals().weak_text_color()),
                        );
                    }
                });
            });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        egui::Panel::left("sidebar")
            .exact_size(190.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(self.lang.tr("工作台", "Workspace"))
                            .size(11.0)
                            .color(ui.visuals().weak_text_color()),
                    );
                });
                ui.add_space(4.0);
                if self.nav_button(ui, "▦", self.lang.tr("主题库", "Library"), View::Library) {
                    self.view = View::Library;
                }
                let editor_enabled = self.editor.is_some();
                ui.add_enabled_ui(editor_enabled, |ui| {
                    if self.nav_button(ui, "✎", self.lang.tr("编辑器", "Editor"), View::Editor)
                    {
                        self.view = View::Editor;
                    }
                });
                if self.nav_button(ui, "⇩", self.lang.tr("导入", "Import"), View::Import) {
                    self.view = View::Import;
                }
                if self.nav_button(ui, "⚙", self.lang.tr("设置", "Settings"), View::Settings) {
                    self.view = View::Settings;
                }
                ui.add_space(16.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            self.lang.tr("主题", "Themes"),
                            self.summaries.len()
                        ))
                        .size(11.0)
                        .color(ui.visuals().weak_text_color()),
                    );
                });
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(11.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                });
            });
    }

    fn nav_button(&self, ui: &mut Ui, icon: &str, label: &str, view: View) -> bool {
        let selected = self.view == view;
        let text = format!("  {icon}   {label}");
        ui.add_sized(
            [ui.available_width(), 36.0],
            egui::Button::new(RichText::new(text).size(14.0)).selected(selected),
        )
        .clicked()
    }

    fn pending_banner(&mut self, ui: &mut Ui) {
        let Some(pending) = self.pending.clone() else {
            return;
        };
        egui::Frame::NONE
            .fill(Color32::from_rgba_unmultiplied(251, 191, 36, 28))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "⚠ {} '{}' ({}) · {}",
                            self.lang.tr("上次应用未完成：", "Unfinished apply:"),
                            pending.theme_name,
                            pending.backend,
                            pending.phase
                        ))
                        .color(WARNING),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                self.busy.is_none(),
                                egui::Button::new(self.lang.tr("恢复", "Restore")),
                            )
                            .clicked()
                        {
                            self.start_restore();
                        }
                    });
                });
            });
        ui.add_space(8.0);
    }

    fn library_view(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading(self.lang.tr("主题库", "Theme Library"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(format!("＋ {}", self.lang.tr("新建主题", "New theme")))
                    .clicked()
                {
                    self.new_theme();
                }
                if ui
                    .button(format!("⇩ {}", self.lang.tr("导入主题", "Import")))
                    .clicked()
                {
                    self.open_dialog(DialogPurpose::Import);
                }
                if ui
                    .button(format!("★ {}", self.lang.tr("示例主题", "Sample")))
                    .clicked()
                {
                    self.create_sample();
                }
            });
        });
        ui.add_space(6.0);
        self.capability_card(ui);
        ui.add_space(10.0);

        if self.summaries.is_empty() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    ui.label(RichText::new("◆").size(42.0).color(ACCENT));
                    ui.label(
                        RichText::new(self.lang.tr("主题库还是空的", "Your library is empty"))
                            .strong()
                            .size(18.0),
                    );
                    ui.label(
                        self.lang.tr(
                            "导入 .cur/.ani、Xcursor 主题、图片或 .pforge 主题包，或先创建示例主题。",
                            "Import .cur/.ani files, an Xcursor theme, images, or a .pforge package, or start with the sample theme.",
                        ),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(self.lang.tr("导入主题", "Import theme")).clicked() {
                            self.open_dialog(DialogPurpose::Import);
                        }
                        if ui.button(self.lang.tr("创建示例主题", "Create sample theme")).clicked() {
                            self.create_sample();
                        }
                    });
                    ui.add_space(24.0);
                });
            });
            return;
        }

        let summaries = self.summaries.clone();
        ScrollArea::vertical()
            .id_salt("library_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for summary in summaries {
                    self.theme_card(ui, &summary);
                    ui.add_space(8.0);
                }
            });
    }

    fn capability_card(&self, ui: &mut Ui) {
        let level_color = level_color(self.capability.level);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                egui::Frame::NONE
                    .fill(level_color.gamma_multiply(0.18))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(self.capability.level.label())
                                .strong()
                                .color(level_color),
                        );
                    });
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        self.capability.platform.display_name(),
                        self.capability.backend_name
                    ))
                    .strong(),
                );
                if !self.capability.available {
                    ui.label(RichText::new(self.lang.tr("不可用", "Unavailable")).color(DANGER));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.capability.level == SupportLevel::L3 {
                        ui.label(
                            RichText::new(self.lang.tr("仅编辑/导出", "Edit/export only"))
                                .color(WARNING),
                        );
                    }
                });
            });
            ui.add_space(2.0);
            ui.label(RichText::new(&self.capability.details).size(12.5));
            if !self.capability.limitations.is_empty() {
                egui::CollapsingHeader::new(
                    self.lang
                        .tr("平台限制与说明", "Platform notes & limitations"),
                )
                .id_salt("capability_limitations")
                .show(ui, |ui| {
                    for limitation in &self.capability.limitations {
                        ui.label(format!("• {limitation}"));
                    }
                });
            }
        });
    }

    fn theme_card(&mut self, ui: &mut Ui, summary: &ThemeSummary) {
        let active = self.active_theme_id.as_deref() == Some(summary.id.as_str());
        let texture_id = self.library_preview(ui.ctx(), &summary.id);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (thumb_rect, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
                let painter = ui.painter_at(thumb_rect);
                painter.rect_filled(thumb_rect, 10, ui.visuals().extreme_bg_color);
                painter.rect_stroke(
                    thumb_rect,
                    10,
                    Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
                    egui::StrokeKind::Inside,
                );
                if let Some(texture_id) = texture_id {
                    painter.image(
                        texture_id,
                        thumb_rect.shrink(10.0),
                        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    painter.text(
                        thumb_rect.center(),
                        Align2::CENTER_CENTER,
                        "↖",
                        FontId::proportional(30.0),
                        ACCENT,
                    );
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&summary.name).strong().size(16.0));
                        if active {
                            ui.label(
                                RichText::new(format!("● {}", self.lang.tr("当前生效", "Active")))
                                    .color(SUCCESS)
                                    .size(12.0),
                            );
                        }
                        if summary.animated {
                            ui.label(
                                RichText::new(self.lang.tr("动画", "Animated"))
                                    .color(ACCENT)
                                    .size(12.0),
                            );
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} · {} {} · {} {}",
                            summary.id,
                            summary.role_count,
                            self.lang.tr("个角色", "roles"),
                            summary.frame_count,
                            self.lang.tr("帧", "frames")
                        ))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                    );
                    if let Some(author) = &summary.author {
                        ui.label(
                            RichText::new(format!("{}: {author}", self.lang.tr("作者", "Author")))
                                .size(11.5)
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(format!("✎ {}", self.lang.tr("打开编辑", "Edit")))
                            .clicked()
                        {
                            self.load_editor(&summary.id);
                        }
                        if ui
                            .add_enabled(
                                self.can_apply(),
                                egui::Button::new(format!("▶ {}", self.lang.tr("应用", "Apply"))),
                            )
                            .on_disabled_hover_text(self.lang.tr(
                                "当前平台仅支持编辑/导出，或正在执行其他操作",
                                "This platform is edit/export only, or another task is running",
                            ))
                            .clicked()
                        {
                            self.apply_from_library(&summary.id);
                        }
                        if ui
                            .button(format!("⇧ {}", self.lang.tr("导出", "Export")))
                            .clicked()
                        {
                            self.export_theme(&summary.id);
                        }
                        if ui
                            .button(format!("🗑 {}", self.lang.tr("删除", "Delete")))
                            .clicked()
                        {
                            self.delete_theme(&summary.id);
                        }
                    });
                });
            });
        });
    }

    fn editor_view(&mut self, ui: &mut Ui) {
        if self.editor.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.label(self.lang.tr("还没有打开的主题。", "No theme is open."));
                if ui
                    .button(self.lang.tr("返回主题库", "Back to library"))
                    .clicked()
                {
                    self.view = View::Library;
                }
            });
            return;
        }

        let (theme_id, theme_name, dirty) = {
            let editor = self.editor.as_ref().unwrap();
            (
                editor.theme.id.clone(),
                editor.theme.name.clone(),
                editor.dirty,
            )
        };
        ui.horizontal(|ui| {
            if ui
                .button(format!("← {}", self.lang.tr("主题库", "Library")))
                .clicked()
            {
                self.view = View::Library;
            }
            ui.heading(&theme_name);
            if dirty {
                ui.label(
                    RichText::new(self.lang.tr("● 未保存", "● Unsaved"))
                        .color(WARNING)
                        .size(12.0),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        self.can_apply(),
                        egui::Button::new(format!("▶ {}", self.lang.tr("应用", "Apply"))),
                    )
                    .on_disabled_hover_text(self.lang.tr(
                        "当前平台仅支持编辑/导出，或正在执行其他操作",
                        "This platform is edit/export only, or another task is running",
                    ))
                    .clicked()
                {
                    self.apply_from_editor();
                }
                if ui
                    .button(format!("⇧ {}", self.lang.tr("导出", "Export")))
                    .clicked()
                {
                    self.export_theme(&theme_id);
                }
                if ui
                    .button(format!("💾 {}", self.lang.tr("保存", "Save")))
                    .clicked()
                {
                    self.save_editor();
                }
            });
        });
        ui.separator();

        let lang = self.lang;
        let preview = &mut self.preview;
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut action: Option<EditorAction> = None;
        let available = ui.available_size();
        let role_width = 220.0;
        let inspector_width = 292.0;
        let center_width = (available.x - role_width - inspector_width - 28.0).max(300.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(role_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.label(
                        RichText::new(lang.tr("角色（17）", "Roles (17)"))
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("role_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for role in RoleId::ALL {
                                let selected = editor.selected_role == role;
                                let custom = editor.theme.roles.contains_key(&role);
                                let label = match lang {
                                    Lang::Zh => role.label_zh(),
                                    Lang::En => role.label_en(),
                                };
                                let status = if custom {
                                    lang.tr("已自定义", "custom")
                                } else {
                                    lang.tr("继承系统", "system")
                                };
                                let text = format!("{label}\n{} · {status}", role.as_str());
                                let button = egui::Button::new(RichText::new(text).size(12.5))
                                    .selected(selected);
                                if ui
                                    .add_sized([ui.available_width(), 42.0], button)
                                    .on_hover_text(role.as_str())
                                    .clicked()
                                {
                                    editor.selected_role = role;
                                    editor.selected_variant = 0;
                                }
                            }
                        });
                },
            );
            ui.separator();
            ui.allocate_ui_with_layout(
                vec2(center_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    let role = editor.selected_role;
                    let role_label = match lang {
                        Lang::Zh => role.label_zh(),
                        Lang::En => role.label_en(),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(role_label).strong().size(15.0));
                        ui.label(
                            RichText::new(role.as_str())
                                .monospace()
                                .size(12.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                    ui.add_space(4.0);
                    if !editor.theme.roles.contains_key(&role) {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(40.0);
                                ui.label(RichText::new("＋").size(36.0).color(ACCENT));
                                ui.label(
                                    RichText::new(lang.tr(
                                        "该角色尚未自定义，将继承系统默认指针。",
                                        "This role is not customized and will inherit the system cursor.",
                                    ))
                                    .strong(),
                                );
                                ui.label(
                                    RichText::new(lang.tr(
                                        "导入 PNG / GIF / SVG 作为该角色的素材。",
                                        "Import a PNG, GIF, or SVG as this role's artwork.",
                                    ))
                                    .size(12.0)
                                    .color(ui.visuals().weak_text_color()),
                                );
                                ui.add_space(8.0);
                                if ui
                                    .button(format!("⇩ {}", lang.tr("导入图片替换", "Replace with image")))
                                    .clicked()
                                {
                                    action = Some(EditorAction::ReplaceImage);
                                }
                                ui.add_space(40.0);
                            });
                        });
                    } else {
                        let variant_count = editor.theme.roles[&role].variants.len();
                        if editor.selected_variant >= variant_count {
                            editor.selected_variant = 0;
                        }
                        let variant_idx = editor.selected_variant;
                        let (frame_idx, next_delay) = {
                            let variant = &editor.theme.roles[&role].variants[variant_idx];
                            PreviewState::current_frame(variant, preview.playing, ui.input(|i| i.time))
                        };
                        if let Some(delay) = next_delay {
                            ui.ctx().request_repaint_after(delay);
                        }
                        let hotspot = {
                            let variant = &editor.theme.roles[&role].variants[variant_idx];
                            preview.draw(
                                ui,
                                &editor.theme.id,
                                role,
                                variant_idx,
                                variant,
                                frame_idx,
                            )
                        };
                        if let Some(hotspot) = hotspot {
                            if let Some(variant) = editor
                                .theme
                                .roles
                                .get_mut(&role)
                                .and_then(|role| role.variants.get_mut(variant_idx))
                            {
                                if variant.hotspot != hotspot {
                                    variant.hotspot = hotspot;
                                    editor.dirty = true;
                                }
                            }
                        }
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(lang.tr("背景", "Background")).size(12.0));
                            for (bg, label) in [
                                (PreviewBackground::Checker, lang.tr("棋盘", "Checker")),
                                (PreviewBackground::Light, lang.tr("浅色", "Light")),
                                (PreviewBackground::Dark, lang.tr("深色", "Dark")),
                            ] {
                                if ui
                                    .selectable_label(preview.background == bg, label)
                                    .clicked()
                                {
                                    preview.background = bg;
                                }
                            }
                            ui.separator();
                            ui.label(RichText::new(lang.tr("缩放", "Zoom")).size(12.0));
                            for zoom in [1.0f32, 2.0, 4.0] {
                                if ui
                                    .selectable_label(
                                        (preview.zoom - zoom).abs() < 0.01,
                                        format!("{}x", zoom as u32),
                                    )
                                    .clicked()
                                {
                                    preview.zoom = zoom;
                                }
                            }
                            ui.separator();
                            ui.checkbox(&mut preview.show_hotspot, lang.tr("热点", "Hotspot"));
                            if ui
                                .button(if preview.playing {
                                    format!("⏸ {}", lang.tr("暂停", "Pause"))
                                } else {
                                    format!("▶ {}", lang.tr("播放", "Play"))
                                })
                                .clicked()
                            {
                                preview.playing = !preview.playing;
                            }
                        });
                        ui.add_space(2.0);
                        let variant = &editor.theme.roles[&role].variants[variant_idx];
                        let total_ms: u32 = variant
                            .frames
                            .iter()
                            .map(|frame| frame.delay_ms as u32)
                            .sum();
                        ui.label(
                            RichText::new(format!(
                                "{} {}px · {} {} · {} {} · {} {}ms · {}",
                                lang.tr("尺寸", "Size"),
                                variant.size_px,
                                lang.tr("热点", "Hotspot"),
                                format!("({}, {})", variant.hotspot.0, variant.hotspot.1),
                                lang.tr("帧", "Frames"),
                                variant.frames.len(),
                                lang.tr("时长", "Duration"),
                                total_ms,
                                lang.tr("点击画布可设置热点", "Click the canvas to set the hotspot")
                            ))
                            .size(12.0)
                            .color(ui.visuals().weak_text_color()),
                        );
                    }
                },
            );
            ui.separator();
            ui.allocate_ui_with_layout(
                vec2(inspector_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt("inspector")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label(RichText::new(lang.tr("主题信息", "Theme")).strong().size(13.0));
                            ui.label(RichText::new(lang.tr("名称", "Name")).size(11.5));
                            if ui.text_edit_singleline(&mut editor.theme.name).changed() {
                                editor.dirty = true;
                            }
                            ui.label(
                                RichText::new(format!("ID: {}", editor.theme.id))
                                    .monospace()
                                    .size(11.0)
                                    .color(ui.visuals().weak_text_color()),
                            );
                            let mut author = editor.theme.author.clone().unwrap_or_default();
                            ui.label(RichText::new(lang.tr("作者", "Author")).size(11.5));
                            if ui.text_edit_singleline(&mut author).changed() {
                                editor.theme.author = if author.trim().is_empty() {
                                    None
                                } else {
                                    Some(author)
                                };
                                editor.dirty = true;
                            }
                            let mut license = editor.theme.license.clone().unwrap_or_default();
                            ui.label(RichText::new(lang.tr("许可", "License")).size(11.5));
                            if ui.text_edit_singleline(&mut license).changed() {
                                editor.theme.license = if license.trim().is_empty() {
                                    None
                                } else {
                                    Some(license)
                                };
                                editor.dirty = true;
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(4.0);
                            let role = editor.selected_role;
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    lang.tr("角色属性", "Role"),
                                    role.as_str()
                                ))
                                .strong()
                                .size(13.0),
                            );
                            if !editor.theme.roles.contains_key(&role) {
                                ui.label(
                                    RichText::new(lang.tr(
                                        "尚未自定义。导入图片后即可编辑热点与帧。",
                                        "Not customized yet. Import an image to edit hotspot and frames.",
                                    ))
                                    .size(12.0)
                                    .color(ui.visuals().weak_text_color()),
                                );
                                if ui
                                    .button(format!("⇩ {}", lang.tr("导入图片替换", "Replace with image")))
                                    .clicked()
                                {
                                    action = Some(EditorAction::ReplaceImage);
                                }
                            } else {
                                let labels: Vec<String> = editor.theme.roles[&role]
                                    .variants
                                    .iter()
                                    .map(|variant| {
                                        format!(
                                            "{}px @ {:.1}x · {} {}",
                                            variant.size_px,
                                            variant.scale,
                                            variant.frames.len(),
                                            lang.tr("帧", "frames")
                                        )
                                    })
                                    .collect();
                                let mut selected = editor.selected_variant;
                                egui::ComboBox::from_id_salt("variant_combo")
                                    .selected_text(
                                        labels.get(selected).cloned().unwrap_or_default(),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (index, label) in labels.iter().enumerate() {
                                            if ui
                                                .selectable_label(selected == index, label)
                                                .clicked()
                                            {
                                                selected = index;
                                            }
                                        }
                                    });
                                if selected != editor.selected_variant {
                                    editor.selected_variant = selected;
                                }
                                let variant_idx = editor.selected_variant.min(
                                    editor.theme.roles[&role].variants.len().saturating_sub(1),
                                );
                                let (max_x, max_y) = {
                                    let variant = &editor.theme.roles[&role].variants[variant_idx];
                                    let frame = &variant.frames[0];
                                    (
                                        frame.image.width.saturating_sub(1) as u16,
                                        frame.image.height.saturating_sub(1) as u16,
                                    )
                                };
                                let mut hotspot = editor.theme.roles[&role].variants[variant_idx].hotspot;
                                ui.label(RichText::new(lang.tr("热点 (x, y)", "Hotspot (x, y)")).size(11.5));
                                ui.horizontal(|ui| {
                                    let x_changed = ui
                                        .add(egui::DragValue::new(&mut hotspot.0).range(0..=max_x).speed(0.2))
                                        .changed();
                                    let y_changed = ui
                                        .add(egui::DragValue::new(&mut hotspot.1).range(0..=max_y).speed(0.2))
                                        .changed();
                                    if x_changed || y_changed {
                                        editor.theme.roles.get_mut(&role).unwrap().variants[variant_idx].hotspot = hotspot;
                                        editor.dirty = true;
                                    }
                                });
                                ui.add_space(4.0);
                                ui.label(RichText::new(lang.tr("帧与延迟", "Frames & delay")).size(11.5));
                                let frame_count = editor.theme.roles[&role].variants[variant_idx].frames.len();
                                if frame_count <= 1 {
                                    ui.label(
                                        RichText::new(lang.tr("静态帧（无动画）", "Static frame (no animation)"))
                                            .size(12.0)
                                            .color(ui.visuals().weak_text_color()),
                                    );
                                } else {
                                    let frames = &mut editor.theme.roles.get_mut(&role).unwrap().variants[variant_idx].frames;
                                    for (index, frame) in frames.iter_mut().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.label(format!("#{}", index + 1));
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut frame.delay_ms)
                                                        .range(10..=1000)
                                                        .speed(1.0)
                                                        .suffix(" ms"),
                                                )
                                                .changed()
                                            {
                                                editor.dirty = true;
                                            }
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}x{}",
                                                    frame.image.width, frame.image.height
                                                ))
                                                .size(11.0)
                                                .color(ui.visuals().weak_text_color()),
                                            );
                                        });
                                    }
                                }
                                ui.add_space(8.0);
                                if ui
                                    .button(format!("⇩ {}", lang.tr("导入图片替换", "Replace with image")))
                                    .clicked()
                                {
                                    action = Some(EditorAction::ReplaceImage);
                                }
                                if ui
                                    .button(format!("🗑 {}", lang.tr("移除该角色", "Remove role")))
                                    .clicked()
                                {
                                    action = Some(EditorAction::RemoveRole);
                                }
                            }
                        });
                },
            );
        });

        match action {
            Some(EditorAction::ReplaceImage) => self.open_dialog(DialogPurpose::RoleImage),
            Some(EditorAction::RemoveRole) => self.remove_selected_role(),
            None => {}
        }
    }

    fn import_view(&mut self, ui: &mut Ui) {
        ui.heading(self.lang.tr("导入主题", "Import Theme"));
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(
                RichText::new(self.lang.tr(
                    "支持 Windows .cur/.ani、Xcursor 主题目录/压缩包、.pforge 主题包，以及 PNG / GIF / SVG / JPG / WebP 图片。",
                    "Supports Windows .cur/.ani, Xcursor theme folders/archives, .pforge packages, and PNG / GIF / SVG / JPG / WebP images.",
                ))
                .strong(),
            );
            ui.add_space(4.0);
            ui.label(
                self.lang.tr(
                    "也可以直接把文件或文件夹拖进窗口。导入后会保存到本地主题库，不会自动修改系统指针。",
                    "You can also drag files or folders into the window. Imports are saved to the local library and never modify the system cursor automatically.",
                ),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(format!("⇩ {}", self.lang.tr("选择文件…", "Choose file…"))).clicked() {
                    self.open_dialog(DialogPurpose::Import);
                }
                if ui.button(format!("★ {}", self.lang.tr("创建示例主题", "Create sample theme"))).clicked() {
                    self.create_sample();
                }
            });
        });
        ui.add_space(10.0);

        if let Some(summary) = self.last_import.clone() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("✓ {}", self.lang.tr("最近导入", "Last import")))
                            .strong()
                            .color(SUCCESS),
                    );
                    ui.label(RichText::new(&summary.name).strong());
                    ui.label(
                        RichText::new(format!(
                            "{} · {} {} · {} {}",
                            summary.id,
                            summary.role_count,
                            self.lang.tr("个角色", "roles"),
                            summary.frame_count,
                            self.lang.tr("帧", "frames")
                        ))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                    );
                });
                if !self.last_import_warnings.is_empty() {
                    ui.add_space(4.0);
                    for warning in &self.last_import_warnings {
                        ui.label(
                            RichText::new(format!("⚠ {warning}"))
                                .color(WARNING)
                                .size(12.0),
                        );
                    }
                }
                ui.add_space(4.0);
                if ui
                    .button(format!("✎ {}", self.lang.tr("打开编辑", "Open in editor")))
                    .clicked()
                {
                    self.load_editor(&summary.id);
                }
            });
        }
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        ui.heading(self.lang.tr("设置", "Settings"));
        ui.add_space(6.0);
        ScrollArea::vertical()
            .id_salt("settings_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(self.lang.tr("外观与语言", "Appearance & language")).strong());
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(self.lang.tr("语言", "Language"));
                        let before = self.lang;
                        ui.radio_value(&mut self.lang, Lang::Zh, Lang::Zh.label());
                        ui.radio_value(&mut self.lang, Lang::En, Lang::En.label());
                        if before != self.lang {
                            self.save_settings();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.lang.tr("主题", "Theme"));
                        let before = self.dark_mode;
                        ui.radio_value(&mut self.dark_mode, true, self.lang.tr("深色", "Dark"));
                        ui.radio_value(&mut self.dark_mode, false, self.lang.tr("浅色", "Light"));
                        if before != self.dark_mode {
                            self.save_settings();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.lang.tr("应用尺寸", "Apply size"));
                        let mut selected = self.apply_size;
                        egui::ComboBox::from_id_salt("apply_size_combo")
                            .selected_text(match selected {
                                None => self.lang.tr("跟随系统", "Keep system size").to_string(),
                                Some(size) => format!("{size}px"),
                            })
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(selected.is_none(), self.lang.tr("跟随系统", "Keep system size"))
                                    .clicked()
                                {
                                    selected = None;
                                }
                                for size in [32u16, 48, 64, 96, 128] {
                                    if ui
                                        .selectable_label(selected == Some(size), format!("{size}px"))
                                        .clicked()
                                    {
                                        selected = Some(size);
                                    }
                                }
                            });
                        if selected != self.apply_size {
                            self.apply_size = selected;
                            self.save_settings();
                        }
                    });
                });
                ui.add_space(8.0);

                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(self.lang.tr("数据与备份", "Data & backups")).strong());
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{}: {}", self.lang.tr("数据目录", "Data directory"), self.paths.root().display())).monospace().size(11.5));
                    ui.label(RichText::new(format!("{}: {}", self.lang.tr("配置目录", "Config directory"), self.paths.config_root().display())).monospace().size(11.5));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button(self.lang.tr("打开数据目录", "Open data folder")).clicked() {
                            open_path(self.paths.root());
                        }
                        if ui
                            .add_enabled(
                                self.busy.is_none() && self.has_backups(),
                                egui::Button::new(format!("↩ {}", self.lang.tr("恢复最近备份", "Restore latest backup"))),
                            )
                            .clicked()
                        {
                            self.start_restore();
                        }
                    });
                    let backups = list_backups(&self.paths).unwrap_or_default();
                    if backups.is_empty() {
                        ui.label(
                            RichText::new(self.lang.tr("还没有备份。首次应用主题时会自动创建。", "No backups yet. One is created automatically before the first apply."))
                                .size(12.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    } else {
                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("{} ({})", self.lang.tr("最近备份", "Recent backups"), backups.len())).size(12.0));
                        for backup in backups.iter().rev().take(5) {
                            let name = backup.file_name().and_then(|name| name.to_str()).unwrap_or("backup");
                            ui.label(RichText::new(format!("• {name}")).monospace().size(11.0).color(ui.visuals().weak_text_color()));
                        }
                    }
                });
                ui.add_space(8.0);

                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(self.lang.tr("当前平台能力", "Platform capability")).strong());
                    ui.add_space(4.0);
                    ui.label(format!("{} · {} · {}", self.capability.platform.display_name(), self.capability.backend_name, self.capability.level.label()));
                    ui.label(RichText::new(&self.capability.details).size(12.0));
                    for limitation in &self.capability.limitations {
                        ui.label(RichText::new(format!("• {limitation}")).size(12.0).color(ui.visuals().weak_text_color()));
                    }
                });
                ui.add_space(8.0);

                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(self.lang.tr("关于", "About")).strong());
                    ui.label(format!("PointerForge {} · Rust + egui/eframe", env!("CARGO_PKG_VERSION")));
                    ui.label(
                        RichText::new(self.lang.tr(
                            "本地优先、可逆、跨平台的鼠标指针主题工作台。默认不联网；应用前自动备份，可随时恢复。",
                            "A local-first, reversible, cross-platform cursor theme studio. Offline by default; every apply is backed up and restorable.",
                        ))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                    );
                });
            });
    }
}

impl eframe::App for PointerForgeApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_task(&ctx);
        self.poll_file_dialog(&ctx);
        self.handle_dropped_files(&ctx);
        self.apply_visuals(&ctx);

        self.top_bar(ui);
        self.status_bar(ui);
        self.sidebar(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            self.pending_banner(ui);
            match self.view {
                View::Library => self.library_view(ui),
                View::Editor => self.editor_view(ui),
                View::Import => self.import_view(ui),
                View::Settings => self.settings_view(ui),
            }
        });
    }
}

fn level_color(level: SupportLevel) -> Color32 {
    match level {
        SupportLevel::L1 => SUCCESS,
        SupportLevel::L2 => WARNING,
        SupportLevel::L3 => Color32::from_gray(150),
        SupportLevel::Experimental => Color32::from_rgb(251, 146, 60),
    }
}

fn load_settings(paths: &AppPaths) -> UiSettings {
    let path = paths.config_root().join("ui.json");
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn load_active_theme(paths: &AppPaths) -> Option<String> {
    let path = paths.root().join("active_theme.json");
    let bytes = std::fs::read(path).ok()?;
    let active: ActiveThemeFile = serde_json::from_slice(&bytes).ok()?;
    if active.theme_id.is_empty() {
        None
    } else {
        Some(active.theme_id)
    }
}

fn save_active_theme(paths: &AppPaths, theme_id: &str) {
    let active = ActiveThemeFile {
        theme_id: theme_id.to_string(),
    };
    if let Ok(bytes) = serde_json::to_vec_pretty(&active) {
        let _ = std::fs::write(paths.root().join("active_theme.json"), bytes);
    }
}

fn clear_active_theme(paths: &AppPaths) {
    let _ = std::fs::remove_file(paths.root().join("active_theme.json"));
}

fn open_path(path: &Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

fn setup_fonts(ctx: &Context) {
    let Some(bytes) = load_cjk_font() else {
        return;
    };
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("cjk".to_string(), Arc::new(FontData::from_owned(bytes)));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "cjk".to_string());
    }
    ctx.set_fonts(fonts);
}

fn load_cjk_font() -> Option<Vec<u8>> {
    if let Some(path) = std::env::var_os("POINTERFORGE_FONT") {
        if let Ok(bytes) = std::fs::read(PathBuf::from(path)) {
            return Some(bytes);
        }
    }
    let candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts\\NotoSansSC-VF.ttf",
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts\\Deng.ttf",
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts\\msyh.ttc",
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts\\simhei.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/PingFang.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/STHeiti Medium.ttc",
        #[cfg(target_os = "macos")]
        "/Library/Fonts/Arial Unicode.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for candidate in candidates {
        if let Ok(bytes) = std::fs::read(candidate) {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }
    None
}
