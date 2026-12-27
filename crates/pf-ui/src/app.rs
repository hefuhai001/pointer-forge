use crate::i18n::Lang;
use crate::icons::{Icon, IconCache};
use crate::preview::{PreviewBackground, PreviewState};
use crate::theme::{
    ButtonStyle, Palette, badge, card, empty_state_icon, icon_button, icon_label_button,
    paint_icon, section_title, segmented, sidebar_item,
};
use egui::{
    Align, Align2, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Layout,
    RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use pf_ai::{AiConfig, PreparedImage};
use pf_backends::detect_backend;
use pf_core::{AppPaths, RoleId, Theme, ThemeSummary};
use pf_format::ThemeStore;
use pf_platform::{
    ApplyOptions, ApplyOutcome, BackendCapability, PendingApply, SupportLevel, SystemSnapshot,
    apply_theme, baseline_path, list_backups, now_unix_millis, pending_apply, restore_baseline,
    restore_latest,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const BUILTINS_VERSION: &str = "1";

const AI_STYLE_CHIPS: [(&str, &str, &str, &str); 9] = [
    (
        "二次元",
        "Anime",
        "二次元动漫风格，大眼睛、腮红、可爱表情、干净粗描边",
        "anime style, big sparkling eyes, blush, cute expression, clean thick outlines",
    ),
    (
        "趴箭头",
        "On arrow",
        "角色趴在箭头正上方，头部在箭头上方居中，爪子搭在箭头上",
        "character perched directly on top of the arrow, head centered above the arrow, paws resting on the arrow",
    ),
    (
        "角色",
        "Character",
        "把参考图中的卡通角色放在大箭头上，做成有表情的鼠标指针",
        "put the reference character on top of a large arrow as an expressive cursor",
    ),
    (
        "可爱",
        "Cute",
        "可爱、圆润、柔和配色",
        "cute, rounded, soft palette",
    ),
    (
        "科技",
        "Tech",
        "科技感、发光线条、深色高对比",
        "tech, glowing lines, high contrast on dark",
    ),
    (
        "极简",
        "Minimal",
        "极简、干净线条、少色",
        "minimal, clean lines, limited palette",
    ),
    (
        "像素",
        "Pixel",
        "像素风、清晰方块边缘",
        "pixel art, crisp blocky edges",
    ),
    (
        "手绘",
        "Hand-drawn",
        "手绘、水彩质感、自然笔触",
        "hand-drawn, watercolor texture, natural strokes",
    ),
    (
        "霓虹",
        "Neon",
        "霓虹赛博朋克、荧光撞色",
        "neon cyberpunk, fluorescent colors",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Library,
    Editor,
    Import,
    Ai,
    Settings,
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
    shown_at: Instant,
}

#[derive(Clone, Debug)]
enum ConfirmAction {
    DeleteTheme { id: String, name: String },
    RestoreDefault,
    RestoreLatest,
    RemoveRole { role: RoleId },
    LeaveEditor,
}

enum TaskResult {
    Apply(Result<ApplyOutcome, String>),
    Restore {
        result: Result<SystemSnapshot, String>,
        default: bool,
    },
    AiGenerate(Result<Theme, String>),
    AiTest(Result<String, String>),
}

struct AiReference {
    prepared: PreparedImage,
    texture: Option<TextureHandle>,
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

enum ThemeAction {
    Edit(String),
    Apply(String),
    Export(String),
    Delete(String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorHeaderAction {
    Back,
    Save,
    Export,
    Apply,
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
    icons: Arc<IconCache>,
    confirm: Option<ConfirmAction>,
    task_rx: Option<Receiver<TaskResult>>,
    busy: Option<String>,
    status: Option<StatusMessage>,
    preview: PreviewState,
    apply_size: Option<u16>,
    library_previews: HashMap<String, TextureHandle>,
    last_import: Option<ThemeSummary>,
    last_import_warnings: Vec<String>,
    ai_config: AiConfig,
    ai_prompt: String,
    ai_references: Vec<AiReference>,
    ai_error: Option<String>,
    ai_show_key: bool,
    ai_bold: bool,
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
        let builtins_marker = paths.config_root().join("builtins.version");
        let seeded_version = std::fs::read_to_string(&builtins_marker).unwrap_or_default();
        if seeded_version.trim() != BUILTINS_VERSION {
            let existing: HashSet<String> =
                summaries.iter().map(|summary| summary.id.clone()).collect();
            let mut changed = false;
            let mut all_saved = true;
            for theme in pf_render::builtin_themes() {
                if existing.contains(&theme.id) {
                    continue;
                }
                match store.save(&theme) {
                    Ok(_) => changed = true,
                    Err(_) => all_saved = false,
                }
            }
            if changed {
                summaries = store.list().unwrap_or_default();
            }
            if all_saved {
                let _ = std::fs::create_dir_all(paths.config_root());
                let _ = std::fs::write(&builtins_marker, BUILTINS_VERSION);
            }
        }
        let active_theme_id = load_active_theme(&paths);
        let pending = pending_apply(&paths).ok().flatten();
        let ai_config = load_ai_config(&paths);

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
            icons: Arc::new(IconCache::new()),
            confirm: None,
            task_rx: None,
            busy: None,
            status: None,
            preview: PreviewState::new(),
            apply_size,
            library_previews: HashMap::new(),
            last_import: None,
            last_import_warnings: Vec::new(),
            ai_config,
            ai_prompt: String::new(),
            ai_references: Vec::new(),
            ai_error: None,
            ai_show_key: false,
            ai_bold: true,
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

    fn palette(&self) -> Palette {
        Palette::new(self.dark_mode)
    }

    fn apply_visuals(&self, ctx: &Context) {
        let p = self.palette();
        ctx.set_theme(if self.dark_mode {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        let mut visuals = if self.dark_mode {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = p.bg;
        visuals.window_fill = p.card;
        visuals.extreme_bg_color = p.input_bg;
        visuals.text_edit_bg_color = Some(p.input_bg);
        visuals.faint_bg_color = p.sidebar;
        visuals.window_stroke = Stroke::new(1.0, p.border);
        visuals.window_corner_radius = egui::CornerRadius::same(12);
        visuals.menu_corner_radius = egui::CornerRadius::same(10);
        visuals.selection.bg_fill = p.accent;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.hyperlink_color = p.accent;
        visuals.override_text_color = Some(p.text);
        visuals.weak_text_color = Some(p.muted);
        visuals.warn_fg_color = p.warning;
        visuals.error_fg_color = p.danger;

        visuals.widgets.noninteractive.bg_fill = p.card;
        visuals.widgets.noninteractive.weak_bg_fill = p.card;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
        visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(10);

        visuals.widgets.inactive.bg_fill = p.control;
        visuals.widgets.inactive.weak_bg_fill = p.control;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
        visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);

        visuals.widgets.hovered.bg_fill = p.control_hover;
        visuals.widgets.hovered.weak_bg_fill = p.control_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
        visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);

        visuals.widgets.active.bg_fill = p.control_active;
        visuals.widgets.active.weak_bg_fill = p.control_active;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
        visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);

        visuals.widgets.open.bg_fill = p.control_hover;
        visuals.widgets.open.weak_bg_fill = p.control_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.border);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
        visuals.widgets.open.corner_radius = egui::CornerRadius::same(8);

        ctx.set_visuals(visuals);

        let mut style = (*ctx.global_style()).clone();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.scroll.floating = true;
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.floating_width = 3.0;
        style
            .text_styles
            .insert(egui::TextStyle::Heading, FontId::proportional(22.0));
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(13.5));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(11.5));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, FontId::monospace(12.0));
        ctx.set_global_style(style);
    }

    fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status = Some(StatusMessage {
            kind,
            text: text.into(),
            shown_at: Instant::now(),
        });
    }

    fn tick_status(&mut self, ctx: &Context) {
        let Some(status) = &self.status else {
            return;
        };
        let ttl = match status.kind {
            StatusKind::Info | StatusKind::Success => 4.0,
            StatusKind::Warning => 8.0,
            StatusKind::Error => 12.0,
        };
        let elapsed = status.shown_at.elapsed().as_secs_f32();
        if elapsed >= ttl {
            self.status = None;
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32(ttl - elapsed));
        }
    }

    fn request_restore_default(&mut self) {
        if self.busy.is_some() {
            return;
        }
        self.confirm = Some(ConfirmAction::RestoreDefault);
    }

    fn request_restore_latest(&mut self) {
        if self.busy.is_some() {
            return;
        }
        self.confirm = Some(ConfirmAction::RestoreLatest);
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

    fn has_baseline(&self) -> bool {
        baseline_path(&self.paths).is_file()
    }

    fn can_apply(&self) -> bool {
        self.capability.available && self.capability.level != SupportLevel::L3
    }

    fn pick_import_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(self.lang.tr("选择要导入的文件", "Choose a file to import"))
            .add_filter(
                "Cursor themes & images",
                &[
                    "pforge", "cur", "ani", "zip", "png", "gif", "svg", "jpg", "jpeg", "webp",
                ],
            )
            .add_filter("PointerForge package", &["pforge"])
            .add_filter("Windows cursors", &["cur", "ani"])
            .add_filter("Images", &["png", "gif", "svg", "jpg", "jpeg", "webp"])
            .add_filter("Archives", &["zip"])
            .pick_file()
        else {
            return;
        };
        self.import_path(&path);
    }

    fn pick_role_image(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(self.lang.tr("选择图片", "Choose an image"))
            .add_filter("Images", &["png", "gif", "svg", "jpg", "jpeg", "webp"])
            .pick_file()
        else {
            return;
        };
        self.replace_role_image(&path);
    }

    fn save_ai_config(&self) {
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.ai_config) {
            let _ = std::fs::create_dir_all(self.paths.config_root());
            let _ = std::fs::write(self.paths.config_root().join("ai.json"), bytes);
        }
    }

    fn pick_ai_reference(&mut self) {
        let Some(paths) = rfd::FileDialog::new()
            .set_title(self.lang.tr("选择参考图", "Choose reference images"))
            .add_filter("Images", &["png", "gif", "svg", "jpg", "jpeg", "webp"])
            .pick_files()
        else {
            return;
        };
        for path in paths {
            self.add_ai_reference(&path);
        }
    }

    fn add_ai_reference(&mut self, path: &Path) {
        if self.ai_references.len() >= 3 {
            self.set_status(
                StatusKind::Warning,
                self.lang.tr(
                    "最多添加 3 张参考图。",
                    "You can add up to 3 reference images.",
                ),
            );
            return;
        }
        match pf_ai::prepare_reference_image(path) {
            Ok(prepared) => {
                self.ai_references.push(AiReference {
                    prepared,
                    texture: None,
                });
                self.ai_error = None;
            }
            Err(err) => self.set_status(
                StatusKind::Error,
                format!(
                    "{}: {err}",
                    self.lang
                        .tr("无法读取参考图", "Could not read reference image")
                ),
            ),
        }
    }

    fn start_ai_generate(&mut self) {
        if self.busy.is_some() {
            return;
        }
        if !self.ai_config.is_configured() {
            self.ai_error = Some(
                self.lang
                    .tr(
                        "请先在设置中配置 AI 模型（API 地址、API Key、模型名称）。",
                        "Configure an AI model in Settings first (API base URL, API key, model).",
                    )
                    .to_string(),
            );
            self.set_status(
                StatusKind::Warning,
                self.lang
                    .tr("尚未配置 AI 模型。", "No AI model is configured."),
            );
            return;
        }
        let prompt = self.ai_prompt.trim().to_string();
        if prompt.is_empty() && self.ai_references.is_empty() {
            self.set_status(
                StatusKind::Warning,
                self.lang.tr(
                    "请填写风格描述或添加参考图。",
                    "Describe the style or add a reference image.",
                ),
            );
            return;
        }
        let config = self.ai_config.clone();
        let bold = self.ai_bold;
        let references: Vec<PreparedImage> = self
            .ai_references
            .iter()
            .map(|reference| reference.prepared.clone())
            .collect();
        let (tx, rx) = mpsc::channel();
        self.task_rx = Some(rx);
        self.busy = Some(
            self.lang
                .tr("AI 正在生成主题…", "AI is generating a theme…")
                .to_string(),
        );
        self.ai_error = None;
        self.status = None;
        std::thread::spawn(move || {
            let result = pf_ai::generate_theme(&config, &prompt, &references, bold)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(TaskResult::AiGenerate(result));
        });
    }

    fn start_ai_test(&mut self) {
        if self.busy.is_some() {
            return;
        }
        self.save_ai_config();
        let config = self.ai_config.clone();
        let (tx, rx) = mpsc::channel();
        self.task_rx = Some(rx);
        self.busy = Some(
            self.lang
                .tr("正在测试 AI 连接…", "Testing AI connection…")
                .to_string(),
        );
        self.status = None;
        std::thread::spawn(move || {
            let result = pf_ai::test_connection(&config).map_err(|err| format!("{err:#}"));
            let _ = tx.send(TaskResult::AiTest(result));
        });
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
            if self.view == View::Ai && is_image_path(&path) {
                self.add_ai_reference(&path);
            } else {
                self.import_path(&path);
            }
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
            TaskResult::Restore {
                result: Ok(_snapshot),
                default,
            } => {
                self.active_theme_id = None;
                clear_active_theme(&self.paths);
                self.pending = None;
                let message = if default {
                    self.lang.tr(
                        "已恢复系统默认光标。",
                        "Restored the system default cursors.",
                    )
                } else {
                    self.lang.tr(
                        "已恢复最近一次应用前的系统光标设置。",
                        "Restored the pre-apply cursor settings.",
                    )
                };
                self.set_status(StatusKind::Success, message);
            }
            TaskResult::Restore {
                result: Err(err), ..
            } => {
                self.pending = pending_apply(&self.paths).ok().flatten();
                self.set_status(
                    StatusKind::Error,
                    format!("{}: {err}", self.lang.tr("恢复失败", "Restore failed")),
                );
            }
            TaskResult::AiGenerate(Ok(mut theme)) => {
                let existing: HashSet<String> = self
                    .summaries
                    .iter()
                    .map(|summary| summary.id.clone())
                    .collect();
                let base = theme.id.clone();
                let mut candidate = base.clone();
                let mut suffix = 2;
                while existing.contains(&candidate) {
                    candidate = format!("{base}-{suffix}");
                    suffix += 1;
                }
                theme.id = candidate;
                match self.store.save(&theme) {
                    Ok(summary) => {
                        self.reload_summaries();
                        self.ai_error = None;
                        let id = summary.id.clone();
                        let name = summary.name.clone();
                        self.load_editor(&id);
                        self.set_status(
                            StatusKind::Success,
                            format!(
                                "{} '{}'",
                                self.lang
                                    .tr("AI 主题已生成并保存：", "AI theme generated and saved:"),
                                name
                            ),
                        );
                    }
                    Err(err) => {
                        self.ai_error = Some(format!("{err:#}"));
                        self.set_status(
                            StatusKind::Error,
                            format!(
                                "{}: {err}",
                                self.lang.tr("保存 AI 主题失败", "Could not save AI theme")
                            ),
                        );
                    }
                }
            }
            TaskResult::AiGenerate(Err(err)) => {
                self.ai_error = Some(err.clone());
                self.set_status(
                    StatusKind::Error,
                    format!(
                        "{}: {err}",
                        self.lang.tr("AI 生成失败", "AI generation failed")
                    ),
                );
            }
            TaskResult::AiTest(Ok(message)) => {
                self.set_status(
                    StatusKind::Success,
                    format!(
                        "{} {message}",
                        self.lang.tr("AI 连接成功：", "AI connection OK:")
                    ),
                );
            }
            TaskResult::AiTest(Err(err)) => {
                self.ai_error = Some(err.clone());
                self.set_status(
                    StatusKind::Error,
                    format!(
                        "{}: {err}",
                        self.lang.tr("AI 连接失败", "AI connection failed")
                    ),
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

    fn start_restore(&mut self, default: bool) {
        if self.busy.is_some() {
            return;
        }
        let paths = self.paths.clone();
        let (tx, rx) = mpsc::channel();
        self.task_rx = Some(rx);
        self.busy = Some(
            if default {
                self.lang
                    .tr("正在恢复系统默认光标…", "Restoring default cursors…")
            } else {
                self.lang
                    .tr("正在恢复最近备份…", "Restoring latest backup…")
            }
            .to_string(),
        );
        self.status = None;
        std::thread::spawn(move || {
            let backend = detect_backend(paths.clone());
            let result = if default {
                restore_baseline(backend.as_ref(), &paths)
            } else {
                restore_latest(backend.as_ref(), &paths)
            }
            .map_err(|err| format!("{err:#}"));
            let _ = tx.send(TaskResult::Restore { result, default });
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
        self.show_export_result(export_theme_files(&self.paths, &theme), false);
    }

    fn show_export_result(&mut self, result: Result<PathBuf, pf_format::FormatError>, dirty: bool) {
        match result {
            Ok(out_dir) => {
                let message = if dirty {
                    self.lang.tr(
                        "已导出当前编辑版本（未保存到主题库）到",
                        "Exported current edits (not saved to the library) to",
                    )
                } else {
                    self.lang.tr(
                        "已导出 .pforge、Windows 与 Xcursor 格式到",
                        "Exported .pforge, Windows, and Xcursor formats to",
                    )
                };
                self.set_status(
                    StatusKind::Success,
                    format!("{message}: {}", out_dir.display()),
                );
            }
            Err(err) => self.set_status(
                StatusKind::Error,
                format!("{}: {err}", self.lang.tr("导出失败", "Export failed")),
            ),
        }
    }

    fn delete_theme(&mut self, theme_id: &str, theme_name: &str) {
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
        self.confirm = Some(ConfirmAction::DeleteTheme {
            id: theme_id.to_string(),
            name: theme_name.to_string(),
        });
    }

    fn delete_theme_now(&mut self, theme_id: &str) {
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
            .best_variant(RoleId::Arrow, Some(64))
            .or_else(|| {
                theme
                    .roles
                    .values()
                    .next()
                    .and_then(|role| role.variants.first())
            })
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
        let p = self.palette();
        let icons = self.icons.clone();
        let mut restore = false;
        let mut toggle_theme = false;
        let mut toggle_lang = false;
        egui::Panel::top("top_bar")
            .exact_size(48.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.bg)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let (logo_rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    let painter = ui.painter_at(logo_rect);
                    painter.rect_filled(logo_rect, 7.0, p.accent);
                    paint_icon(
                        &icons,
                        &painter,
                        ui.ctx(),
                        logo_rect.shrink(4.0),
                        Icon::Cursor,
                        Color32::WHITE,
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("PointerForge")
                            .strong()
                            .size(15.5)
                            .color(p.text),
                    );
                    ui.add_space(10.0);
                    self.active_chip(ui);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, &icons, p, Icon::Globe, ButtonStyle::Ghost, true)
                            .on_hover_text(self.lang.tr("切换语言", "Switch language"))
                            .clicked()
                        {
                            toggle_lang = true;
                        }
                        if icon_button(
                            ui,
                            &icons,
                            p,
                            if self.dark_mode {
                                Icon::Sun
                            } else {
                                Icon::Moon
                            },
                            ButtonStyle::Ghost,
                            true,
                        )
                        .on_hover_text(self.lang.tr("切换浅色/深色", "Toggle light/dark"))
                        .clicked()
                        {
                            toggle_theme = true;
                        }
                        let can_restore = self.busy.is_none()
                            && (self.active_theme_id.is_some()
                                || self.has_baseline()
                                || self.has_backups());
                        if icon_button(
                            ui,
                            &icons,
                            p,
                            Icon::Restore,
                            ButtonStyle::Ghost,
                            can_restore,
                        )
                        .on_hover_text(self.lang.tr(
                            "恢复系统默认光标（首次应用前的状态）",
                            "Restore system default cursors (state before first apply)",
                        ))
                        .clicked()
                        {
                            restore = true;
                        }
                        let (busy_rect, _) =
                            ui.allocate_exact_size(vec2(24.0, 30.0), Sense::hover());
                        if self.busy.is_some() {
                            egui::Spinner::new()
                                .size(14.0)
                                .color(p.accent)
                                .paint_at(ui, busy_rect);
                        }
                    });
                });
            });
        if toggle_lang {
            self.lang = match self.lang {
                Lang::Zh => Lang::En,
                Lang::En => Lang::Zh,
            };
            self.save_settings();
        }
        if toggle_theme {
            self.dark_mode = !self.dark_mode;
            self.save_settings();
        }
        if restore {
            self.request_restore_default();
        }
    }

    fn active_chip(&self, ui: &mut Ui) {
        let p = self.palette();
        let (text, color, tip) = if let Some(active_id) = &self.active_theme_id {
            let name = self
                .summaries
                .iter()
                .find(|summary| &summary.id == active_id)
                .map(|summary| summary.name.clone())
                .unwrap_or_else(|| active_id.clone());
            (
                name,
                p.success,
                self.lang.tr("当前生效的主题", "Currently active theme"),
            )
        } else {
            (
                self.lang.tr("系统默认", "System default").to_string(),
                p.muted,
                self.lang
                    .tr("当前未应用自定义主题", "No custom theme applied"),
            )
        };
        let response = egui::Frame::NONE
            .fill(p.control)
            .corner_radius(12)
            .inner_margin(egui::Margin::symmetric(9, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, color);
                    ui.label(RichText::new(text).size(11.5).color(p.text));
                });
            });
        response.response.on_hover_text(tip);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let icons = self.icons.clone();
        let mut next_view = None;
        egui::Panel::left("sidebar")
            .exact_size(188.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::symmetric(10, 10)),
            )
            .show(ui, |ui| {
                ui.add_space(4.0);
                if sidebar_item(
                    ui,
                    &icons,
                    p,
                    Icon::Library,
                    self.lang.tr("主题库", "Library"),
                    self.view == View::Library,
                    true,
                )
                .clicked()
                {
                    next_view = Some(View::Library);
                }
                ui.add_space(2.0);
                let editor_enabled = self.editor.is_some();
                if sidebar_item(
                    ui,
                    &icons,
                    p,
                    Icon::Editor,
                    self.lang.tr("编辑器", "Editor"),
                    self.view == View::Editor,
                    editor_enabled,
                )
                .clicked()
                {
                    next_view = Some(View::Editor);
                }
                ui.add_space(2.0);
                if sidebar_item(
                    ui,
                    &icons,
                    p,
                    Icon::Import,
                    self.lang.tr("导入", "Import"),
                    self.view == View::Import,
                    true,
                )
                .clicked()
                {
                    next_view = Some(View::Import);
                }
                ui.add_space(2.0);
                if sidebar_item(
                    ui,
                    &icons,
                    p,
                    Icon::Sparkle,
                    self.lang.tr("AI 创作", "AI Studio"),
                    self.view == View::Ai,
                    true,
                )
                .clicked()
                {
                    next_view = Some(View::Ai);
                }
                ui.add_space(2.0);
                if sidebar_item(
                    ui,
                    &icons,
                    p,
                    Icon::Settings,
                    self.lang.tr("设置", "Settings"),
                    self.view == View::Settings,
                    true,
                )
                .clicked()
                {
                    next_view = Some(View::Settings);
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(p.muted),
                    );
                });
            });
        if let Some(view) = next_view {
            self.view = view;
        }
    }

    fn pending_banner(&mut self, ui: &mut Ui) {
        let Some(pending) = self.pending.clone() else {
            return;
        };
        let p = self.palette();
        let icons = self.icons.clone();
        let mut restore = false;
        egui::Frame::NONE
            .fill(p.warning.gamma_multiply(0.12))
            .stroke(Stroke::new(1.0, p.warning.gamma_multiply(0.35)))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    paint_icon(
                        &icons,
                        ui.painter(),
                        ui.ctx(),
                        rect,
                        Icon::Warning,
                        p.warning,
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} '{}'",
                            self.lang.tr("上次应用未完成：", "Unfinished apply:"),
                            pending.theme_name
                        ))
                        .size(12.5)
                        .color(p.text),
                    )
                    .on_hover_text(format!("{} · {}", pending.backend, pending.phase));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Restore,
                            self.lang.tr("恢复", "Restore"),
                            ButtonStyle::Secondary,
                            self.busy.is_none(),
                        )
                        .clicked()
                        {
                            restore = true;
                        }
                    });
                });
            });
        ui.add_space(8.0);
        if restore {
            self.request_restore_latest();
        }
    }

    fn discard_editor_changes(&mut self) {
        let id = self.editor.as_ref().map(|editor| editor.theme.id.clone());
        if let Some(id) = id {
            if let Ok(theme) = self.store.load(&id) {
                let selected_role = theme.roles.keys().next().copied().unwrap_or(RoleId::Arrow);
                self.editor = Some(EditorState {
                    theme,
                    selected_role,
                    selected_variant: 0,
                    dirty: false,
                });
            } else {
                self.editor = None;
            }
        }
        self.view = View::Library;
    }

    fn toast(&mut self, ctx: &Context) {
        let Some(status) = self.status.clone() else {
            return;
        };
        let p = self.palette();
        let icons = self.icons.clone();
        let (icon, color) = match status.kind {
            StatusKind::Info => (Icon::Info, p.accent),
            StatusKind::Success => (Icon::Check, p.success),
            StatusKind::Warning => (Icon::Warning, p.warning),
            StatusKind::Error => (Icon::Error, p.danger),
        };
        let mut dismiss = false;
        egui::Area::new(egui::Id::unique("pf_toast"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -18.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_black_alpha(if p.dark { 90 } else { 40 }),
                    })
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                            paint_icon(&icons, ui.painter(), ui.ctx(), rect, icon, color);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&status.text).size(12.5).color(p.text),
                                )
                                .wrap(),
                            );
                            if icon_button(ui, &icons, p, Icon::Close, ButtonStyle::Ghost, true)
                                .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
            });
        if dismiss {
            self.status = None;
        }
    }

    fn confirm_modal(&mut self, ctx: &Context) {
        let Some(action) = self.confirm.clone() else {
            return;
        };
        let p = self.palette();
        let icons = self.icons.clone();
        let mut result: Option<bool> = None;
        let mut save_and_leave = false;
        let (title, message, confirm_label, danger, allow_save) = match &action {
            ConfirmAction::DeleteTheme { name, .. } => (
                self.lang.tr("删除主题？", "Delete theme?").to_string(),
                format!(
                    "{} “{}” {}",
                    self.lang.tr("确定要删除", "Delete"),
                    name,
                    self.lang
                        .tr("吗？此操作无法撤销。", "? This cannot be undone.")
                ),
                self.lang.tr("删除", "Delete").to_string(),
                true,
                false,
            ),
            ConfirmAction::RestoreDefault => (
                self.lang
                    .tr("恢复系统默认光标？", "Restore default cursors?")
                    .to_string(),
                self.lang
                    .tr(
                        "将恢复到首次应用 PointerForge 之前的系统光标设置（默认样式）。",
                        "This restores the cursor settings from before PointerForge was first applied (system default).",
                    )
                    .to_string(),
                self.lang.tr("恢复默认", "Restore default").to_string(),
                false,
                false,
            ),
            ConfirmAction::RestoreLatest => (
                self.lang
                    .tr("恢复最近备份？", "Restore latest backup?")
                    .to_string(),
                self.lang
                    .tr(
                        "将恢复最近一次应用前的系统光标设置。",
                        "This restores the cursor settings from before the last apply.",
                    )
                    .to_string(),
                self.lang.tr("恢复", "Restore").to_string(),
                false,
                false,
            ),
            ConfirmAction::RemoveRole { role } => {
                let label = match self.lang {
                    Lang::Zh => role.label_zh(),
                    Lang::En => role.label_en(),
                };
                (
                    self.lang.tr("移除角色？", "Remove role?").to_string(),
                    format!(
                        "{} “{}” {}",
                        self.lang.tr("确定要移除", "Remove"),
                        label,
                        self.lang.tr("的素材吗？", " artwork?")
                    ),
                    self.lang.tr("移除", "Remove").to_string(),
                    true,
                    false,
                )
            }
            ConfirmAction::LeaveEditor => (
                self.lang
                    .tr("放弃未保存的更改？", "Discard unsaved changes?")
                    .to_string(),
                self.lang
                    .tr(
                        "当前主题有未保存的修改。",
                        "The current theme has unsaved changes.",
                    )
                    .to_string(),
                self.lang.tr("放弃更改", "Discard").to_string(),
                true,
                true,
            ),
        };
        let response = egui::Modal::new(egui::Id::unique("confirm_modal"))
            .backdrop_color(p.overlay)
            .frame(
                egui::Frame::NONE
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(14)
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new(title).strong().size(16.0).color(p.text));
                ui.add_space(6.0);
                ui.label(RichText::new(message).size(12.5).color(p.muted));
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if allow_save
                        && icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Save,
                            self.lang.tr("保存并返回", "Save & leave"),
                            ButtonStyle::Primary,
                            true,
                        )
                        .clicked()
                    {
                        save_and_leave = true;
                    }
                    if icon_label_button(
                        ui,
                        &icons,
                        p,
                        if danger { Icon::Trash } else { Icon::Check },
                        &confirm_label,
                        if danger {
                            ButtonStyle::Danger
                        } else {
                            ButtonStyle::Primary
                        },
                        true,
                    )
                    .clicked()
                    {
                        result = Some(true);
                    }
                    if icon_label_button(
                        ui,
                        &icons,
                        p,
                        Icon::Close,
                        self.lang.tr("取消", "Cancel"),
                        ButtonStyle::Secondary,
                        true,
                    )
                    .clicked()
                    {
                        result = Some(false);
                    }
                });
            });
        if response.should_close() && result.is_none() && !save_and_leave {
            result = Some(false);
        }
        if save_and_leave {
            if self.save_editor() {
                self.view = View::Library;
            }
            self.confirm = None;
            return;
        }
        match result {
            Some(true) => {
                self.confirm = None;
                match action {
                    ConfirmAction::DeleteTheme { id, .. } => self.delete_theme_now(&id),
                    ConfirmAction::RestoreDefault => self.start_restore(true),
                    ConfirmAction::RestoreLatest => self.start_restore(false),
                    ConfirmAction::RemoveRole { .. } => self.remove_selected_role(),
                    ConfirmAction::LeaveEditor => self.discard_editor_changes(),
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    fn library_view(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let icons = self.icons.clone();
        let mut new_theme = false;
        let mut import = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.lang.tr("主题库", "Theme Library"))
                    .strong()
                    .size(22.0)
                    .color(p.text),
            );
            ui.add_space(4.0);
            self.capability_chip(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_label_button(
                    ui,
                    &icons,
                    p,
                    Icon::Plus,
                    self.lang.tr("新建主题", "New theme"),
                    ButtonStyle::Primary,
                    true,
                )
                .clicked()
                {
                    new_theme = true;
                }
                if icon_label_button(
                    ui,
                    &icons,
                    p,
                    Icon::Import,
                    self.lang.tr("导入", "Import"),
                    ButtonStyle::Secondary,
                    true,
                )
                .clicked()
                {
                    import = true;
                }
            });
        });
        ui.add_space(10.0);
        if new_theme {
            self.new_theme();
            return;
        }
        if import {
            self.pick_import_file();
            return;
        }

        if self.summaries.is_empty() {
            card(ui, p, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    empty_state_icon(ui, &icons, p, Icon::Cursor, 40.0);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.lang.tr("主题库为空", "No themes yet"))
                            .strong()
                            .size(16.0)
                            .color(p.text),
                    );
                    ui.add_space(10.0);
                    if icon_label_button(
                        ui,
                        &icons,
                        p,
                        Icon::Plus,
                        self.lang.tr("新建主题", "New theme"),
                        ButtonStyle::Primary,
                        true,
                    )
                    .clicked()
                    {
                        new_theme = true;
                    }
                    ui.add_space(28.0);
                });
            });
            if new_theme {
                self.new_theme();
            }
            return;
        }

        let summaries = self.summaries.clone();
        ScrollArea::vertical()
            .id_salt("library_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for summary in summaries {
                    self.theme_card(ui, &summary);
                    ui.add_space(10.0);
                }
            });
    }

    fn capability_chip(&self, ui: &mut Ui) {
        let p = self.palette();
        let icons = self.icons.clone();
        let color = level_color(p, self.capability.level);
        let label = format!(
            "{} · {}",
            self.capability.level.label(),
            self.capability.platform.display_name()
        );
        let mut hover = format!(
            "{} · {}",
            self.capability.platform.display_name(),
            self.capability.backend_name
        );
        if !self.capability.details.is_empty() {
            hover.push('\n');
            hover.push_str(&self.capability.details);
        }
        for limitation in &self.capability.limitations {
            hover.push('\n');
            hover.push_str("• ");
            hover.push_str(limitation);
        }
        let response = egui::Frame::NONE
            .fill(color.gamma_multiply(0.14))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(&icons, ui.painter(), ui.ctx(), rect, Icon::Info, color);
                    ui.label(RichText::new(label).size(11.5).strong().color(color));
                });
            });
        response.response.on_hover_text(hover);
    }

    fn theme_card(&mut self, ui: &mut Ui, summary: &ThemeSummary) {
        let p = self.palette();
        let icons = self.icons.clone();
        let active = self.active_theme_id.as_deref() == Some(summary.id.as_str());
        let texture_id = self.library_preview(ui.ctx(), &summary.id);
        let mut action: Option<ThemeAction> = None;
        let border = if active { p.accent } else { p.border };
        egui::Frame::NONE
            .fill(p.card)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(12)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (thumb_rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                    let painter = ui.painter_at(thumb_rect);
                    painter.rect_filled(thumb_rect, 10.0, p.control);
                    painter.rect_stroke(
                        thumb_rect,
                        10.0,
                        Stroke::new(1.0, p.border),
                        egui::StrokeKind::Inside,
                    );
                    if let Some(texture_id) = texture_id {
                        painter.image(
                            texture_id,
                            thumb_rect.shrink(8.0),
                            egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        paint_icon(
                            &icons,
                            &painter,
                            ui.ctx(),
                            thumb_rect.shrink(18.0),
                            Icon::Cursor,
                            p.muted,
                        );
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&summary.name)
                                    .strong()
                                    .size(15.0)
                                    .color(p.text),
                            );
                            if active {
                                badge(ui, p, self.lang.tr("当前生效", "Active"), p.success);
                            }
                            if summary.animated {
                                badge(ui, p, self.lang.tr("动画", "Animated"), p.accent);
                            }
                        });
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!(
                                "{} {} · {} {}",
                                summary.role_count,
                                self.lang.tr("个角色", "roles"),
                                summary.frame_count,
                                self.lang.tr("帧", "frames")
                            ))
                            .size(12.0)
                            .color(p.muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, &icons, p, Icon::Trash, ButtonStyle::DangerGhost, true)
                            .on_hover_text(self.lang.tr("删除", "Delete"))
                            .clicked()
                        {
                            action = Some(ThemeAction::Delete(
                                summary.id.clone(),
                                summary.name.clone(),
                            ));
                        }
                        if icon_button(ui, &icons, p, Icon::Upload, ButtonStyle::Ghost, true)
                            .on_hover_text(self.lang.tr("导出", "Export"))
                            .clicked()
                        {
                            action = Some(ThemeAction::Export(summary.id.clone()));
                        }
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Play,
                            self.lang.tr("应用", "Apply"),
                            ButtonStyle::Primary,
                            self.can_apply(),
                        )
                        .on_hover_text(self.lang.tr("应用主题", "Apply theme"))
                        .clicked()
                        {
                            action = Some(ThemeAction::Apply(summary.id.clone()));
                        }
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Editor,
                            self.lang.tr("编辑", "Edit"),
                            ButtonStyle::Secondary,
                            true,
                        )
                        .clicked()
                        {
                            action = Some(ThemeAction::Edit(summary.id.clone()));
                        }
                    });
                });
            });
        match action {
            Some(ThemeAction::Edit(id)) => self.load_editor(&id),
            Some(ThemeAction::Apply(id)) => self.apply_from_library(&id),
            Some(ThemeAction::Export(id)) => self.export_theme(&id),
            Some(ThemeAction::Delete(id, name)) => self.delete_theme(&id, &name),
            None => {}
        }
    }

    fn editor_view(&mut self, ui: &mut Ui) {
        if self.editor.is_none() {
            let p = self.palette();
            let icons = self.icons.clone();
            let mut back = false;
            card(ui, p, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(40.0);
                    empty_state_icon(ui, &icons, p, Icon::Editor, 36.0);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.lang.tr("还没有打开的主题", "No theme is open"))
                            .strong()
                            .size(16.0)
                            .color(p.text),
                    );
                    ui.add_space(10.0);
                    if icon_label_button(
                        ui,
                        &icons,
                        p,
                        Icon::Back,
                        self.lang.tr("返回主题库", "Back to library"),
                        ButtonStyle::Secondary,
                        true,
                    )
                    .clicked()
                    {
                        back = true;
                    }
                    ui.add_space(40.0);
                });
            });
            if back {
                self.view = View::Library;
            }
            return;
        }

        let p = self.palette();
        let icons = self.icons.clone();
        let (theme_name, dirty) = {
            let editor = self.editor.as_ref().unwrap();
            (editor.theme.name.clone(), editor.dirty)
        };
        let can_apply = self.can_apply();
        let mut header_action: Option<EditorHeaderAction> = None;
        ui.horizontal(|ui| {
            if icon_button(ui, &icons, p, Icon::Back, ButtonStyle::Ghost, true)
                .on_hover_text(self.lang.tr("返回主题库", "Back to library"))
                .clicked()
            {
                header_action = Some(EditorHeaderAction::Back);
            }
            ui.label(RichText::new(&theme_name).strong().size(20.0).color(p.text));
            if dirty {
                badge(ui, p, self.lang.tr("未保存", "Unsaved"), p.warning);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_label_button(
                    ui,
                    &icons,
                    p,
                    Icon::Play,
                    self.lang.tr("应用", "Apply"),
                    ButtonStyle::Primary,
                    can_apply,
                )
                .on_hover_text(self.lang.tr("应用主题", "Apply theme"))
                .clicked()
                {
                    header_action = Some(EditorHeaderAction::Apply);
                }
                if icon_label_button(
                    ui,
                    &icons,
                    p,
                    Icon::Upload,
                    self.lang.tr("导出", "Export"),
                    ButtonStyle::Secondary,
                    true,
                )
                .clicked()
                {
                    header_action = Some(EditorHeaderAction::Export);
                }
                if icon_label_button(
                    ui,
                    &icons,
                    p,
                    Icon::Save,
                    self.lang.tr("保存", "Save"),
                    ButtonStyle::Secondary,
                    true,
                )
                .clicked()
                {
                    header_action = Some(EditorHeaderAction::Save);
                }
            });
        });
        ui.add_space(6.0);
        match header_action {
            Some(EditorHeaderAction::Back) => {
                if dirty {
                    self.confirm = Some(ConfirmAction::LeaveEditor);
                } else {
                    self.view = View::Library;
                }
                return;
            }
            Some(EditorHeaderAction::Save) => {
                self.save_editor();
            }
            Some(EditorHeaderAction::Export) => {
                if let Some(editor) = &self.editor {
                    let result = export_theme_files(&self.paths, &editor.theme);
                    self.show_export_result(result, editor.dirty);
                }
            }
            Some(EditorHeaderAction::Apply) => {
                self.apply_from_editor();
            }
            None => {}
        }

        let lang = self.lang;
        let preview = &mut self.preview;
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut action: Option<EditorAction> = None;
        let available = ui.available_size();
        let role_width = 190.0;
        let inspector_width = 270.0;
        let gap = 12.0;
        let center_width = (available.x - role_width - inspector_width - gap * 2.0).max(280.0);

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(role_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    section_title(ui, p, lang.tr("角色", "Roles"));
                    ui.add_space(2.0);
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
                                let (rect, response) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 32.0),
                                    Sense::click(),
                                );
                                let hovered = response.hovered();
                                let painter = ui.painter_at(rect);
                                if selected {
                                    painter.rect_filled(rect, 7.0, p.accent);
                                } else if hovered {
                                    painter.rect_filled(rect, 7.0, p.control_hover);
                                }
                                let fg = if selected { Color32::WHITE } else { p.text };
                                let galley = ui.painter().layout_no_wrap(
                                    label.to_string(),
                                    FontId::proportional(13.0),
                                    fg,
                                );
                                painter.galley(
                                    pos2(
                                        rect.left() + 10.0,
                                        rect.center().y - galley.size().y / 2.0,
                                    ),
                                    galley,
                                    fg,
                                );
                                if custom {
                                    let dot_color =
                                        if selected { Color32::WHITE } else { p.accent };
                                    painter.circle_filled(
                                        pos2(rect.right() - 12.0, rect.center().y),
                                        3.0,
                                        dot_color,
                                    );
                                }
                                if response.clicked() {
                                    editor.selected_role = role;
                                    editor.selected_variant = 0;
                                }
                                response.on_hover_text(role.as_str());
                            }
                        });
                },
            );
            ui.add_space(gap);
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
                        ui.label(RichText::new(role_label).strong().size(15.0).color(p.text));
                        ui.label(
                            RichText::new(role.as_str())
                                .monospace()
                                .size(11.5)
                                .color(p.muted),
                        );
                    });
                    ui.add_space(4.0);
                    if !editor.theme.roles.contains_key(&role) {
                        card(ui, p, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(48.0);
                                empty_state_icon(ui, &icons, p, Icon::Image, 36.0);
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(lang.tr("未自定义", "Not customized"))
                                        .strong()
                                        .size(15.0)
                                        .color(p.text),
                                );
                                ui.label(
                                    RichText::new(
                                        lang.tr("将继承系统默认指针", "Inherits the system cursor"),
                                    )
                                    .size(12.0)
                                    .color(p.muted),
                                );
                                ui.add_space(10.0);
                                if icon_label_button(
                                    ui,
                                    &icons,
                                    p,
                                    Icon::Image,
                                    lang.tr("导入图片", "Import image"),
                                    ButtonStyle::Primary,
                                    true,
                                )
                                .clicked()
                                {
                                    action = Some(EditorAction::ReplaceImage);
                                }
                                ui.add_space(48.0);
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
                            PreviewState::current_frame(
                                variant,
                                preview.playing,
                                ui.input(|i| i.time),
                            )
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
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            let mut bg = preview.background;
                            if segmented(
                                ui,
                                p,
                                &[
                                    (PreviewBackground::Checker, lang.tr("棋盘", "Checker")),
                                    (PreviewBackground::Light, lang.tr("浅色", "Light")),
                                    (PreviewBackground::Dark, lang.tr("深色", "Dark")),
                                ],
                                &mut bg,
                            ) {
                                preview.background = bg;
                            }
                            ui.add_space(4.0);
                            let mut zoom = preview.zoom;
                            if segmented(
                                ui,
                                p,
                                &[(1.0f32, "1x"), (2.0, "2x"), (4.0, "4x")],
                                &mut zoom,
                            ) {
                                preview.zoom = zoom;
                            }
                            ui.add_space(4.0);
                            if icon_button(
                                ui,
                                &icons,
                                p,
                                if preview.playing {
                                    Icon::Pause
                                } else {
                                    Icon::Play
                                },
                                ButtonStyle::Secondary,
                                true,
                            )
                            .on_hover_text(if preview.playing {
                                lang.tr("暂停", "Pause")
                            } else {
                                lang.tr("播放", "Play")
                            })
                            .clicked()
                            {
                                preview.playing = !preview.playing;
                            }
                            if icon_button(
                                ui,
                                &icons,
                                p,
                                Icon::Hotspot,
                                if preview.show_hotspot {
                                    ButtonStyle::Secondary
                                } else {
                                    ButtonStyle::Ghost
                                },
                                true,
                            )
                            .on_hover_text(lang.tr("显示热点", "Show hotspot"))
                            .clicked()
                            {
                                preview.show_hotspot = !preview.show_hotspot;
                            }
                        });
                        ui.add_space(4.0);
                        let variant = &editor.theme.roles[&role].variants[variant_idx];
                        let total_ms: u32 = variant
                            .frames
                            .iter()
                            .map(|frame| frame.delay_ms as u32)
                            .sum();
                        ui.label(
                            RichText::new(format!(
                                "{}px · {} ({}, {}) · {} {} · {}ms",
                                variant.size_px,
                                lang.tr("热点", "Hotspot"),
                                variant.hotspot.0,
                                variant.hotspot.1,
                                variant.frames.len(),
                                lang.tr("帧", "frames"),
                                total_ms
                            ))
                            .size(11.5)
                            .color(p.muted),
                        );
                    }
                },
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                vec2(inspector_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt("inspector")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            section_title(ui, p, lang.tr("主题信息", "Theme"));
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(lang.tr("名称", "Name"))
                                    .size(11.0)
                                    .color(p.muted),
                            );
                            if ui.text_edit_singleline(&mut editor.theme.name).changed() {
                                editor.dirty = true;
                            }
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(lang.tr("作者", "Author"))
                                    .size(11.0)
                                    .color(p.muted),
                            );
                            let mut author = editor.theme.author.clone().unwrap_or_default();
                            if ui.text_edit_singleline(&mut author).changed() {
                                editor.theme.author = if author.trim().is_empty() {
                                    None
                                } else {
                                    Some(author)
                                };
                                editor.dirty = true;
                            }
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(lang.tr("许可", "License"))
                                    .size(11.0)
                                    .color(p.muted),
                            );
                            let mut license = editor.theme.license.clone().unwrap_or_default();
                            if ui.text_edit_singleline(&mut license).changed() {
                                editor.theme.license = if license.trim().is_empty() {
                                    None
                                } else {
                                    Some(license)
                                };
                                editor.dirty = true;
                            }
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("ID: {}", editor.theme.id))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.muted),
                            );
                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);
                            let role = editor.selected_role;
                            section_title(
                                ui,
                                p,
                                &format!("{} · {}", lang.tr("角色属性", "Role"), role.as_str()),
                            );
                            ui.add_space(2.0);
                            if !editor.theme.roles.contains_key(&role) {
                                ui.label(
                                    RichText::new(lang.tr("未自定义", "Not customized"))
                                        .size(12.0)
                                        .color(p.muted),
                                );
                                ui.add_space(6.0);
                                if icon_label_button(
                                    ui,
                                    &icons,
                                    p,
                                    Icon::Image,
                                    lang.tr("导入图片", "Import image"),
                                    ButtonStyle::Secondary,
                                    true,
                                )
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
                                let mut hotspot =
                                    editor.theme.roles[&role].variants[variant_idx].hotspot;
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(lang.tr("热点 (x, y)", "Hotspot (x, y)"))
                                        .size(11.0)
                                        .color(p.muted),
                                );
                                ui.horizontal(|ui| {
                                    let x_changed = ui
                                        .add(
                                            egui::DragValue::new(&mut hotspot.0)
                                                .range(0..=max_x)
                                                .speed(0.2),
                                        )
                                        .changed();
                                    let y_changed = ui
                                        .add(
                                            egui::DragValue::new(&mut hotspot.1)
                                                .range(0..=max_y)
                                                .speed(0.2),
                                        )
                                        .changed();
                                    if x_changed || y_changed {
                                        editor.theme.roles.get_mut(&role).unwrap().variants
                                            [variant_idx]
                                            .hotspot = hotspot;
                                        editor.dirty = true;
                                    }
                                });
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(lang.tr("帧与延迟", "Frames & delay"))
                                        .size(11.0)
                                        .color(p.muted),
                                );
                                let frame_count =
                                    editor.theme.roles[&role].variants[variant_idx].frames.len();
                                if frame_count <= 1 {
                                    ui.label(
                                        RichText::new(lang.tr("静态帧", "Static frame"))
                                            .size(12.0)
                                            .color(p.muted),
                                    );
                                } else {
                                    let frames =
                                        &mut editor.theme.roles.get_mut(&role).unwrap().variants
                                            [variant_idx]
                                            .frames;
                                    for (index, frame) in frames.iter_mut().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("#{}", index + 1))
                                                    .size(11.5)
                                                    .color(p.muted),
                                            );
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
                                                .size(10.5)
                                                .color(p.muted),
                                            );
                                        });
                                    }
                                }
                                ui.add_space(10.0);
                                if icon_label_button(
                                    ui,
                                    &icons,
                                    p,
                                    Icon::Image,
                                    lang.tr("替换图片", "Replace image"),
                                    ButtonStyle::Secondary,
                                    true,
                                )
                                .clicked()
                                {
                                    action = Some(EditorAction::ReplaceImage);
                                }
                                ui.add_space(4.0);
                                if icon_label_button(
                                    ui,
                                    &icons,
                                    p,
                                    Icon::Trash,
                                    lang.tr("移除角色", "Remove role"),
                                    ButtonStyle::DangerGhost,
                                    true,
                                )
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
            Some(EditorAction::ReplaceImage) => self.pick_role_image(),
            Some(EditorAction::RemoveRole) => {
                let role = self.editor.as_ref().map(|editor| editor.selected_role);
                if let Some(role) = role {
                    self.confirm = Some(ConfirmAction::RemoveRole { role });
                }
            }
            None => {}
        }
    }

    fn import_view(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let icons = self.icons.clone();
        let mut choose = false;
        let mut open_editor: Option<String> = None;
        ui.label(
            RichText::new(self.lang.tr("导入", "Import"))
                .strong()
                .size(22.0)
                .color(p.text),
        );
        ui.add_space(10.0);
        card(ui, p, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                empty_state_icon(ui, &icons, p, Icon::Download, 40.0);
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        self.lang
                            .tr("选择文件或拖入窗口", "Choose a file or drop it here"),
                    )
                    .strong()
                    .size(15.0)
                    .color(p.text),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(".pforge · .cur · .ani · .zip · PNG / GIF / SVG / JPG / WebP")
                        .size(11.5)
                        .color(p.muted),
                );
                ui.add_space(12.0);
                if icon_label_button(
                    ui,
                    &icons,
                    p,
                    Icon::Folder,
                    self.lang.tr("选择文件…", "Choose file…"),
                    ButtonStyle::Primary,
                    true,
                )
                .clicked()
                {
                    choose = true;
                }
                ui.add_space(20.0);
            });
        });
        if choose {
            self.pick_import_file();
        }
        ui.add_space(10.0);
        if let Some(summary) = self.last_import.clone() {
            card(ui, p, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    let ok = self.last_import_warnings.is_empty();
                    paint_icon(
                        &icons,
                        ui.painter(),
                        ui.ctx(),
                        rect,
                        if ok { Icon::Check } else { Icon::Warning },
                        if ok { p.success } else { p.warning },
                    );
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&summary.name)
                                    .strong()
                                    .size(14.0)
                                    .color(p.text),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} {} · {} {}",
                                    summary.role_count,
                                    self.lang.tr("个角色", "roles"),
                                    summary.frame_count,
                                    self.lang.tr("帧", "frames")
                                ))
                                .size(11.5)
                                .color(p.muted),
                            );
                        });
                        for warning in &self.last_import_warnings {
                            ui.label(
                                RichText::new(format!("• {warning}"))
                                    .size(11.5)
                                    .color(p.warning),
                            );
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Editor,
                            self.lang.tr("打开编辑", "Open in editor"),
                            ButtonStyle::Secondary,
                            true,
                        )
                        .clicked()
                        {
                            open_editor = Some(summary.id.clone());
                        }
                    });
                });
            });
        }
        if let Some(id) = open_editor {
            self.load_editor(&id);
        }
    }

    fn ai_view(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let icons = self.icons.clone();
        let mut pick_reference = false;
        let mut remove_reference: Option<usize> = None;
        let mut generate = false;
        let mut go_settings = false;
        let mut append_style: Option<&'static str> = None;

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.lang.tr("AI 创作", "AI Studio"))
                    .strong()
                    .size(22.0)
                    .color(p.text),
            );
            ui.add_space(6.0);
            badge(
                ui,
                p,
                self.lang.tr("OpenAI 兼容", "OpenAI-compatible"),
                p.accent,
            );
        });
        ui.add_space(10.0);
        ScrollArea::vertical()
            .id_salt("ai_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                card(ui, p, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        paint_icon(
                            &icons,
                            ui.painter(),
                            ui.ctx(),
                            rect,
                            Icon::Sparkle,
                            p.accent,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(self.lang.tr("AI 模型", "AI model"))
                                    .size(11.5)
                                    .strong()
                                    .color(p.muted),
                            );
                            if self.ai_config.is_configured() {
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        self.ai_config.model.trim(),
                                        self.ai_config.base_url.trim()
                                    ))
                                    .size(13.0)
                                    .color(p.text),
                                );
                            } else {
                                ui.label(
                                    RichText::new(self.lang.tr(
                                        "尚未配置 AI 模型",
                                        "No AI model configured",
                                    ))
                                    .size(13.0)
                                    .color(p.warning),
                                );
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_label_button(
                                ui,
                                &icons,
                                p,
                                Icon::Settings,
                                self.lang.tr("配置模型", "Configure"),
                                ButtonStyle::Secondary,
                                true,
                            )
                            .clicked()
                            {
                                go_settings = true;
                            }
                        });
                    });
                });
                ui.add_space(10.0);
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("参考图", "Reference images"));
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for index in 0..self.ai_references.len() {
                            let reference = &mut self.ai_references[index];
                            if reference.texture.is_none() {
                                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                                    [
                                        reference.prepared.width as usize,
                                        reference.prepared.height as usize,
                                    ],
                                    &reference.prepared.rgba,
                                );
                                reference.texture = Some(ui.ctx().load_texture(
                                    format!("ai-reference-{index}"),
                                    color_image,
                                    TextureOptions::LINEAR,
                                ));
                            }
                            let texture_id =
                                reference.texture.as_ref().map(|texture| texture.id());
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
                            let painter = ui.painter_at(rect);
                            painter.rect_filled(rect, 10.0, p.control);
                            painter.rect_stroke(
                                rect,
                                10.0,
                                Stroke::new(1.0, p.border),
                                egui::StrokeKind::Inside,
                            );
                            if let Some(texture_id) = texture_id {
                                painter.image(
                                    texture_id,
                                    rect.shrink(4.0),
                                    egui::Rect::from_min_max(
                                        pos2(0.0, 0.0),
                                        pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                            }
                            let remove_rect = egui::Rect::from_min_size(
                                pos2(rect.right() - 24.0, rect.top() + 4.0),
                                vec2(20.0, 20.0),
                            );
                            let remove_response = ui.interact(
                                remove_rect,
                                ui.scope_id().with(("ai-ref-remove", index)),
                                Sense::click(),
                            );
                            let remove_painter = ui.painter_at(remove_rect);
                            remove_painter.circle_filled(remove_rect.center(), 9.0, p.card);
                            remove_painter.circle_stroke(
                                remove_rect.center(),
                                9.0,
                                Stroke::new(1.0, p.border),
                            );
                            paint_icon(
                                &icons,
                                &remove_painter,
                                ui.ctx(),
                                remove_rect.shrink(4.0),
                                Icon::Close,
                                p.text,
                            );
                            if remove_response.clicked() {
                                remove_reference = Some(index);
                            }
                            response.on_hover_text(&reference.prepared.name);
                        }
                        if self.ai_references.len() < 3 {
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(96.0, 96.0), Sense::click());
                            let painter = ui.painter_at(rect);
                            painter.rect_filled(rect, 10.0, p.control);
                            painter.rect_stroke(
                                rect,
                                10.0,
                                Stroke::new(1.0, p.border),
                                egui::StrokeKind::Inside,
                            );
                            paint_icon(
                                &icons,
                                &painter,
                                ui.ctx(),
                                egui::Rect::from_center_size(
                                    rect.center() - vec2(0.0, 9.0),
                                    vec2(22.0, 22.0),
                                ),
                                Icon::Plus,
                                p.accent,
                            );
                            let galley = ui.painter().layout_no_wrap(
                                self.lang.tr("添加参考图", "Add image").to_string(),
                                FontId::proportional(11.0),
                                Color32::PLACEHOLDER,
                            );
                            painter.galley(
                                pos2(
                                    rect.center().x - galley.size().x / 2.0,
                                    rect.center().y + 10.0,
                                ),
                                galley,
                                p.muted,
                            );
                            if response.clicked() {
                                pick_reference = true;
                            }
                        }
                    });
                    if self.ai_references.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(self.lang.tr(
                                "可选：上传 1–3 张参考图，AI 会参考配色与风格。",
                                "Optional: add 1–3 reference images for palette and style.",
                            ))
                            .size(11.5)
                            .color(p.muted),
                        );
                    }
                });
                ui.add_space(10.0);
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("风格描述", "Style description"));
                    ui.add_space(8.0);
                    let hint = self.lang.tr(
                        "例如：一只圆润可爱的橘猫，奶油色高光，适合浅色和深色桌面…",
                        "e.g. A round, cute orange cat with cream highlights, readable on light and dark desktops…",
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut self.ai_prompt)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .hint_text(hint)
                            .font(FontId::proportional(13.0)),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for (label_zh, label_en, keyword_zh, keyword_en) in AI_STYLE_CHIPS {
                            let label = self.lang.tr(label_zh, label_en);
                            let button = egui::Button::new(
                                RichText::new(label).size(11.5).color(p.text),
                            )
                            .fill(p.control)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(6)
                            .min_size(vec2(0.0, 24.0));
                            if ui.add(button).clicked() {
                                append_style = Some(if self.lang == Lang::Zh {
                                    keyword_zh
                                } else {
                                    keyword_en
                                });
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.ai_bold,
                        self.lang
                            .tr("大胆创意（角色 + 大箭头）", "Bold & playful (character + big arrow)"),
                    )
                    .on_hover_text(self.lang.tr(
                        "让 AI 把参考角色画在箭头上，使用更大的轮廓和更有表现力的造型。",
                        "Ask the AI to put the reference character on a larger, more expressive arrow.",
                    ));
                });
                ui.add_space(10.0);
                let can_generate = self.busy.is_none()
                    && self.ai_config.is_configured()
                    && (!self.ai_prompt.trim().is_empty() || !self.ai_references.is_empty());
                ui.horizontal(|ui| {
                    if icon_label_button(
                        ui,
                        &icons,
                        p,
                        Icon::Sparkle,
                        self.lang.tr("生成主题", "Generate theme"),
                        ButtonStyle::Primary,
                        can_generate,
                    )
                    .clicked()
                    {
                        generate = true;
                    }
                    if self.busy.is_some() {
                        ui.spinner();
                        if let Some(busy) = &self.busy {
                            ui.label(RichText::new(busy).size(12.0).color(p.muted));
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(self.lang.tr(
                        "生成后会自动保存到主题库并打开编辑器，可继续调整热点、帧延迟或替换图片。",
                        "Generated themes are saved to the library and opened in the editor, where you can refine hotspots, delays, or artwork.",
                    ))
                    .size(11.5)
                    .color(p.muted),
                );
                if let Some(error) = &self.ai_error {
                    ui.add_space(10.0);
                    egui::Frame::NONE
                        .fill(p.danger.gamma_multiply(0.10))
                        .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.35)))
                        .corner_radius(10)
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    vec2(16.0, 16.0),
                                    Sense::hover(),
                                );
                                paint_icon(
                                    &icons,
                                    ui.painter(),
                                    ui.ctx(),
                                    rect,
                                    Icon::Error,
                                    p.danger,
                                );
                                ui.label(RichText::new(error).size(12.0).color(p.text));
                            });
                        });
                }
            });
        if let Some(index) = remove_reference {
            if index < self.ai_references.len() {
                self.ai_references.remove(index);
            }
        }
        if let Some(keyword) = append_style {
            if !self.ai_prompt.trim().is_empty() {
                self.ai_prompt.push_str("，");
            }
            self.ai_prompt.push_str(keyword);
            self.ai_error = None;
        }
        if pick_reference {
            self.pick_ai_reference();
        }
        if generate {
            self.start_ai_generate();
        }
        if go_settings {
            self.view = View::Settings;
        }
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let icons = self.icons.clone();
        let mut restore = false;
        let mut open_data = false;
        let mut save_ai = false;
        let mut test_ai = false;
        ui.label(
            RichText::new(self.lang.tr("设置", "Settings"))
                .strong()
                .size(22.0)
                .color(p.text),
        );
        ui.add_space(10.0);
        ScrollArea::vertical()
            .id_salt("settings_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("外观", "Appearance"));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(self.lang.tr("语言", "Language"))
                                .size(12.5)
                                .color(p.text),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut lang = self.lang;
                            if segmented(
                                ui,
                                p,
                                &[(Lang::Zh, Lang::Zh.label()), (Lang::En, Lang::En.label())],
                                &mut lang,
                            ) {
                                self.lang = lang;
                                self.save_settings();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(self.lang.tr("主题", "Theme"))
                                .size(12.5)
                                .color(p.text),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut dark = self.dark_mode;
                            if segmented(
                                ui,
                                p,
                                &[
                                    (false, self.lang.tr("浅色", "Light")),
                                    (true, self.lang.tr("深色", "Dark")),
                                ],
                                &mut dark,
                            ) {
                                self.dark_mode = dark;
                                self.save_settings();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(self.lang.tr("应用尺寸", "Apply size"))
                                .size(12.5)
                                .color(p.text),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut selected = self.apply_size;
                            egui::ComboBox::from_id_salt("apply_size_combo")
                                .selected_text(match selected {
                                    None => {
                                        self.lang.tr("跟随系统", "Keep system size").to_string()
                                    }
                                    Some(size) => format!("{size}px"),
                                })
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            selected.is_none(),
                                            self.lang.tr("跟随系统", "Keep system size"),
                                        )
                                        .clicked()
                                    {
                                        selected = None;
                                    }
                                    for size in [32u16, 48, 64, 96, 128] {
                                        if ui
                                            .selectable_label(
                                                selected == Some(size),
                                                format!("{size}px"),
                                            )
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
                });
                ui.add_space(10.0);
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("AI 模型", "AI model"));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.lang.tr("API 地址", "API base URL"))
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ai_config.base_url)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://api.openai.com/v1"),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(self.lang.tr("API Key", "API key"))
                                .size(12.0)
                                .color(p.muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.checkbox(
                                &mut self.ai_show_key,
                                self.lang.tr("显示", "Show"),
                            );
                        });
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ai_config.api_key)
                            .password(!self.ai_show_key)
                            .desired_width(f32::INFINITY)
                            .hint_text("sk-..."),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.lang.tr("模型名称", "Model"))
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ai_config.model)
                            .desired_width(f32::INFINITY)
                            .hint_text("gpt-4o-mini"),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(self.lang.tr(
                            "支持 OpenAI 兼容的 Chat Completions 接口；API Key 仅保存在本机 config/ai.json。",
                            "Works with OpenAI-compatible Chat Completions APIs; the API key is stored locally in config/ai.json.",
                        ))
                        .size(11.0)
                        .color(p.muted),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Save,
                            self.lang.tr("保存配置", "Save config"),
                            ButtonStyle::Primary,
                            self.busy.is_none(),
                        )
                        .clicked()
                        {
                            save_ai = true;
                        }
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Sparkle,
                            self.lang.tr("测试连接", "Test connection"),
                            ButtonStyle::Secondary,
                            self.busy.is_none(),
                        )
                        .clicked()
                        {
                            test_ai = true;
                        }
                    });
                });
                ui.add_space(10.0);
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("数据", "Data"));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(self.paths.root().display().to_string())
                            .monospace()
                            .size(11.0)
                            .color(p.muted),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Folder,
                            self.lang.tr("打开数据目录", "Open data folder"),
                            ButtonStyle::Secondary,
                            true,
                        )
                        .clicked()
                        {
                            open_data = true;
                        }
                        if icon_label_button(
                            ui,
                            &icons,
                            p,
                            Icon::Restore,
                            self.lang.tr("恢复最近备份", "Restore latest backup"),
                            ButtonStyle::Secondary,
                            self.busy.is_none() && self.has_backups(),
                        )
                        .clicked()
                        {
                            restore = true;
                        }
                    });
                    let backups = list_backups(&self.paths).unwrap_or_default();
                    if !backups.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "{} ({})",
                                self.lang.tr("最近备份", "Recent backups"),
                                backups.len()
                            ))
                            .size(11.0)
                            .color(p.muted),
                        );
                        for backup in backups.iter().rev().take(3) {
                            let name = backup
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("backup");
                            ui.label(
                                RichText::new(format!("• {name}"))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.muted),
                            );
                        }
                    }
                });
                ui.add_space(10.0);
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("平台", "Platform"));
                    ui.add_space(6.0);
                    let color = level_color(p, self.capability.level);
                    ui.horizontal(|ui| {
                        badge(ui, p, self.capability.level.label(), color);
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                self.capability.platform.display_name(),
                                self.capability.backend_name
                            ))
                            .size(12.5)
                            .color(p.text),
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&self.capability.details)
                            .size(11.5)
                            .color(p.muted),
                    );
                    for limitation in &self.capability.limitations {
                        ui.label(
                            RichText::new(format!("• {limitation}"))
                                .size(11.0)
                                .color(p.muted),
                        );
                    }
                });
                ui.add_space(10.0);
                card(ui, p, |ui| {
                    section_title(ui, p, self.lang.tr("关于", "About"));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("PointerForge {}", env!("CARGO_PKG_VERSION")))
                            .strong()
                            .size(13.0)
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(self.lang.tr(
                            "本地优先、可逆的鼠标指针主题工作台。",
                            "A local-first, reversible cursor theme studio.",
                        ))
                        .size(11.5)
                        .color(p.muted),
                    );
                });
                ui.add_space(10.0);
            });
        if open_data {
            open_path(self.paths.root());
        }
        if restore {
            self.request_restore_latest();
        }
        if save_ai {
            self.save_ai_config();
            self.set_status(
                StatusKind::Success,
                self.lang.tr("AI 配置已保存。", "AI configuration saved."),
            );
        }
        if test_ai {
            self.start_ai_test();
        }
    }
}

impl eframe::App for PointerForgeApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_task(&ctx);
        self.handle_dropped_files(&ctx);
        self.apply_visuals(&ctx);
        self.tick_status(&ctx);

        self.top_bar(ui);
        self.sidebar(ui);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(self.palette().bg)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                self.pending_banner(ui);
                match self.view {
                    View::Library => self.library_view(ui),
                    View::Editor => self.editor_view(ui),
                    View::Import => self.import_view(ui),
                    View::Ai => self.ai_view(ui),
                    View::Settings => self.settings_view(ui),
                }
            });
        self.toast(&ctx);
        self.confirm_modal(&ctx);
    }
}

fn level_color(p: Palette, level: SupportLevel) -> Color32 {
    match level {
        SupportLevel::L1 => p.success,
        SupportLevel::L2 => p.warning,
        SupportLevel::L3 => p.muted,
        SupportLevel::Experimental => Color32::from_rgb(255, 149, 0),
    }
}

fn load_ai_config(paths: &AppPaths) -> AiConfig {
    let path = paths.config_root().join("ai.json");
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn is_image_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "svg")
    )
}

fn export_theme_files(paths: &AppPaths, theme: &Theme) -> Result<PathBuf, pf_format::FormatError> {
    theme.validate()?;
    let out_dir = paths.root().join("exports").join(&theme.id);
    pf_format::export_pforge(theme, &out_dir.join("theme.pforge"))?;
    pf_format::export_cur_ani(theme, &out_dir.join("win"))?;
    let name = format!("pforge-{}", theme.id.replace('.', "-"));
    pf_format::export_xcursor_theme(theme, &out_dir.join("xcursor"), &name)?;
    Ok(out_dir)
}

#[test]
fn exports_unsaved_edits_without_changing_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(dir.path());
    let store = ThemeStore::open(paths.clone()).unwrap();
    let mut theme = pf_render::sample_theme();
    store.save(&theme).unwrap();
    let original = theme.roles[&RoleId::Arrow].variants[0].hotspot;
    let hotspot = (9, 8);
    assert_ne!(original, hotspot);
    theme.roles.get_mut(&RoleId::Arrow).unwrap().variants[0].hotspot = hotspot;
    theme.roles.get_mut(&RoleId::Busy).unwrap().variants[0].frames[0].delay_ms = 200;

    let out = export_theme_files(&paths, &theme).unwrap();
    let package = pf_format::read_pforge(&out.join("theme.pforge")).unwrap();
    assert_eq!(package.roles[&RoleId::Arrow].variants[0].hotspot, hotspot);
    let cur = pf_format::parse_cur(&std::fs::read(out.join("win/arrow.cur")).unwrap()).unwrap();
    assert_eq!(cur[0].hotspot, hotspot);
    let ani = pf_format::parse_ani(&std::fs::read(out.join("win/busy.ani")).unwrap()).unwrap();
    assert_eq!(ani.frames[0].delay_ms, 200);
    let xcursor =
        pf_format::parse_xcursor(&std::fs::read(out.join("xcursor/cursors/left_ptr")).unwrap())
            .unwrap();
    assert_eq!(xcursor[0].hotspot, hotspot);
    assert_eq!(
        store.load(&theme.id).unwrap().roles[&RoleId::Arrow].variants[0].hotspot,
        original
    );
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
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = load_ui_font() {
        fonts
            .font_data
            .insert("ui".to_string(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".to_string());
    }
    if let Some(bytes) = load_cjk_font() {
        fonts
            .font_data
            .insert("cjk".to_string(), Arc::new(FontData::from_owned(bytes)));
        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        let index = if proportional
            .first()
            .map(|name| name == "ui")
            .unwrap_or(false)
        {
            1
        } else {
            0
        };
        proportional.insert(index.min(proportional.len()), "cjk".to_string());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("cjk".to_string());
    }
    ctx.set_fonts(fonts);
}

fn load_ui_font() -> Option<Vec<u8>> {
    if let Some(path) = std::env::var_os("POINTERFORGE_UI_FONT") {
        if let Ok(bytes) = std::fs::read(PathBuf::from(path)) {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }
    let candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts\\segoeui.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/SFNS.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Helvetica.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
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
