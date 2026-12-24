// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use eframe::egui;
use jituan_core::core::ipc::client::IpcClient;
use jituan_core::core::ipc::protocol::{Command, Event, HashStatus};
use jituan_core::core::{CURRENT_VERSION, action, i18n::I18n, mirror, settings, sys, task};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static TASK_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 视觉与排版常量：所有界面元素共用同一套色板与节奏，避免散落的魔法数字。
mod theme {
    use eframe::egui::Color32;

    pub const BG: Color32 = Color32::from_rgb(24, 26, 30);
    pub const CARD: Color32 = Color32::from_rgb(32, 35, 40);
    pub const CARD_ALT: Color32 = Color32::from_rgb(40, 44, 51);
    pub const ACCENT: Color32 = Color32::from_rgb(0, 120, 215);
    pub const ACCENT_IDLE: Color32 = Color32::from_rgb(40, 40, 40);
    pub const SELECTION: Color32 = Color32::from_rgb(0, 100, 185);
    pub const TEXT_WEAK: Color32 = Color32::from_rgb(150, 155, 165);
    pub const OK: Color32 = Color32::from_rgb(90, 200, 130);
    pub const ERR: Color32 = Color32::from_rgb(235, 95, 95);
    pub const WARN: Color32 = Color32::from_rgb(235, 195, 90);
    pub const ERR_BG: Color32 = Color32::from_rgb(60, 26, 28);
    pub const NOTICE_BG: Color32 = Color32::from_rgb(46, 41, 28);

    pub const PAD: f32 = 14.0;
    pub const GAP_XS: f32 = 5.0;
    pub const GAP_SM: f32 = 10.0;
    pub const GAP_MD: f32 = 16.0;
    pub const GAP_LG: f32 = 20.0;
    pub const INPUT_H: f32 = 30.0;
    pub const BTN_H: f32 = 36.0;
    pub const BTN_W: f32 = 128.0;
    pub const LABEL_W: f32 = 76.0;
    pub const GRID_GAP: f32 = 10.0;
    pub const ROUND: f32 = 8.0;
    pub const BAR_H: f32 = 22.0;
}

#[derive(Clone, Default)]
struct TaskView {
    progress: f32,
    status: String,
    state: TaskUiState,
    path: Option<String>,
    error: Option<String>,
    hash_result: Option<HashStatus>,
}

#[derive(Clone, Default, PartialEq)]
enum TaskUiState {
    #[default]
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Default)]
struct SharedState {
    tasks: HashMap<String, TaskView>,
    fatal: Option<String>,
    action_message: Option<String>,
}

struct JituanApp {
    url: String,
    save_dir: String,
    file_name: String,
    hash_input: String,
    use_mirror: bool,
    is_editing_mirrors: bool,
    ui_mirrors: Vec<mirror::MirrorConfig>,
    is_settings_open: bool,
    i18n: I18n,
    custom_font_path: Option<String>,

    ipc_write: TcpStream,
    shared: Arc<StdMutex<SharedState>>,
    current_task_id: Option<String>,
}

/// 统一的卡片容器：分组边框、圆角与内边距由主题决定。
fn card_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::group(ui.style())
        .fill(theme::CARD)
        .inner_margin(egui::Margin::same(theme::PAD))
}

impl JituanApp {
    fn new(ipc_write: TcpStream, shared: Arc<StdMutex<SharedState>>) -> Self {
        let i18n = I18n::new();
        let app_settings = settings::load_settings();
        Self {
            url: "https://github.com/choked-up-now/JiTuan-win/releases/download/v0.4.2/JiTuan_v0.4.2_Setup.exe".to_string(),
            save_dir: sys::get_download_dir().to_string_lossy().to_string(),
            file_name: "JiTuan_v0.4.2_Setup.exe".to_string(),
            hash_input: String::new(),
            use_mirror: true,
            is_editing_mirrors: false,
            ui_mirrors: Vec::new(),
            is_settings_open: false,
            i18n,
            custom_font_path: app_settings.custom_font_path,
            ipc_write,
            shared,
            current_task_id: None,
        }
    }

    fn send(&mut self, cmd: &Command) -> anyhow::Result<()> {
        let line = serde_json::to_string(cmd)?;
        self.ipc_write.write_all(line.as_bytes())?;
        self.ipc_write.write_all(b"\n")?;
        self.ipc_write.flush()?;
        Ok(())
    }

    // ================== 顶部栏 ==================

    fn show_top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(
                egui::RichText::new(self.i18n.t("app.title"))
                    .size(24.0)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(self.i18n.t("btn.settings"))
                            .min_size(egui::vec2(80.0, 28.0)),
                    )
                    .clicked()
                {
                    self.is_settings_open = true;
                }
                ui.separator();
                ui.label(egui::RichText::new(format!("v{}", CURRENT_VERSION)).weak());
            });
        });

        // 副标题是默认语言文件自带的可选文案；自定义语言包缺键时不露出裸 key。
        let subtitle = self.i18n.t("app.subtitle");
        if subtitle != "app.subtitle" {
            ui.label(
                egui::RichText::new(subtitle)
                    .size(12.0)
                    .color(theme::TEXT_WEAK),
            );
        }
    }

    // ================== 设置窗口 ==================

    fn show_settings_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        egui::Window::new(self.i18n.t("btn.settings"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.add_space(theme::GAP_SM);
                ui.heading(self.i18n.t("settings.preferences"));
                ui.separator();
                ui.checkbox(&mut self.use_mirror, self.i18n.t("settings.mirror"));

                if ui.button("管理镜像规则").clicked() {
                    if mirror::use_internal_editor() {
                        self.ui_mirrors = mirror::get_mirrors();
                        self.is_editing_mirrors = true;
                    } else {
                        let _ = mirror::get_mirrors_raw();
                        let _ = sys::open_in_system(&mirror::get_config_path().to_string_lossy());
                    }
                }

                if ui.button("管理自动化规则").clicked() {
                    let _ = sys::open_in_system(
                        &action::ActionManager::get_config_path().to_string_lossy(),
                    );
                }

                ui.add_space(theme::GAP_MD);
                ui.heading(self.i18n.t("settings.language"));
                ui.separator();

                let mut selected_lang = self.i18n.current_lang.clone();
                let mut lang_to_set = None;

                egui::ComboBox::from_id_source("lang_combo")
                    .selected_text(&selected_lang)
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for lang in &self.i18n.available_langs {
                            if ui
                                .selectable_value(&mut selected_lang, lang.clone(), lang)
                                .clicked()
                            {
                                lang_to_set = Some(lang.clone());
                            }
                        }
                    });

                if let Some(lang) = lang_to_set {
                    self.i18n.set_language(&lang);
                    ctx.request_repaint();
                }

                ui.add_space(theme::GAP_MD);
                ui.heading("字体设置 (Font)");
                ui.separator();
                ui.label(match &self.custom_font_path {
                    Some(p) => format!("当前字体: {}", p),
                    None => "当前使用系统默认字体".to_string(),
                });
                if ui.button("选择自定义字体 (TTF/TTC)").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Font", &["ttf", "ttc", "otf"])
                        .pick_file()
                {
                    self.custom_font_path = Some(path.to_string_lossy().to_string());
                    let app_settings = settings::AppSettings {
                        custom_font_path: self.custom_font_path.clone(),
                    };
                    let _ = settings::save_settings(&app_settings);
                }
                ui.add_space(theme::GAP_SM);
            });
        if !open {
            self.is_settings_open = false;
        }
    }

    // ================== 镜像编辑窗口 ==================

    fn show_mirrors_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        egui::Window::new("智能镜像规则管理")
            .open(&mut open)
            .resizable(true)
            .default_size([600.0, 500.0])
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label("说明：不固定位置请用星号 * 占位。下载时会并发测速并选择最快的源。");
                ui.separator();

                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .show(ui, |ui| {
                        let mut to_remove = None;
                        for (i, m) in self.ui_mirrors.iter_mut().enumerate() {
                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(format!("序号: {}", i + 1));
                                    ui.label("名称:");
                                    ui.text_edit_singleline(&mut m.name);
                                    if ui.button("删除规则").clicked() {
                                        to_remove = Some(i);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("原链接:");
                                    ui.add_sized(
                                        [450.0, 20.0],
                                        egui::TextEdit::singleline(&mut m.target)
                                            .hint_text("例: https://github.com/*"),
                                    );
                                });
                                ui.label("镜像站分支 (点击右侧 + 添加):");
                                let mut to_remove_mirror = None;
                                let mut to_add_mirror = false;
                                let mirror_count = m.mirrors.len();
                                for (j, item) in m.mirrors.iter_mut().enumerate().take(mirror_count)
                                {
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [450.0, 20.0],
                                            egui::TextEdit::singleline(item).hint_text(
                                                "例: https://ghproxy.net/https://github.com/*",
                                            ),
                                        );
                                        if ui.button("+").clicked() {
                                            to_add_mirror = true;
                                        }
                                        if mirror_count > 1 && ui.button("-").clicked() {
                                            to_remove_mirror = Some(j);
                                        }
                                    });
                                }
                                if to_add_mirror {
                                    m.mirrors.push(String::new());
                                }
                                if let Some(j) = to_remove_mirror {
                                    m.mirrors.remove(j);
                                }
                            });
                            ui.add_space(theme::GAP_XS);
                        }
                        if let Some(i) = to_remove {
                            self.ui_mirrors.remove(i);
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("添加新规则").clicked() {
                        self.ui_mirrors.push(mirror::MirrorConfig {
                            name: "新规则".to_string(),
                            target: "https://".to_string(),
                            mirrors: vec!["https://".to_string()],
                        });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("保存并生效").clicked()
                            && let Ok(json) = serde_json::to_string_pretty(&self.ui_mirrors)
                            && mirror::save_mirrors(&json).is_ok()
                        {
                            self.is_editing_mirrors = false;
                        }
                    });
                });
            });
        if !open {
            self.is_editing_mirrors = false;
        }
    }

    // ================== 下载参数卡片 ==================

    fn show_input_card(&mut self, ui: &mut egui::Ui) {
        card_frame(ui).show(ui, |ui| {
            let input_width = ui.available_width() - theme::LABEL_W - theme::GRID_GAP * 3.0;

            egui::Grid::new("input_grid")
                .num_columns(2)
                .spacing([theme::GRID_GAP, 12.0])
                .show(ui, |ui| {
                    ui.label(self.i18n.t("label.download_url"));
                    let url_res = ui.add_sized(
                        [input_width, theme::INPUT_H],
                        egui::TextEdit::singleline(&mut self.url).hint_text("HTTP / Magnet / FTP"),
                    );
                    ui.end_row();
                    if url_res.changed()
                        && let Some(filename) = task::extract_filename_from_url(&self.url)
                    {
                        self.file_name = filename;
                    }

                    ui.label(self.i18n.t("label.save_to"));
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [input_width - 80.0, theme::INPUT_H],
                            egui::TextEdit::singleline(&mut self.save_dir),
                        );
                        if ui
                            .add(
                                egui::Button::new(self.i18n.t("btn.select"))
                                    .min_size(egui::vec2(70.0, 28.0)),
                            )
                            .clicked()
                        {
                            let mut dialog = rfd::FileDialog::new();
                            if Path::new(&self.save_dir).exists() {
                                dialog = dialog.set_directory(&self.save_dir);
                            }
                            if let Some(folder) = dialog.pick_folder() {
                                self.save_dir = folder.to_string_lossy().to_string();
                            }
                        }
                    });
                    ui.end_row();

                    ui.label(self.i18n.t("label.filename"));
                    ui.add_sized(
                        [input_width, theme::INPUT_H],
                        egui::TextEdit::singleline(&mut self.file_name),
                    );
                    ui.end_row();

                    ui.label("哈希校验");
                    ui.add_sized(
                        [input_width, theme::INPUT_H],
                        egui::TextEdit::singleline(&mut self.hash_input)
                            .hint_text("可选：MD5 / SHA-1 / SHA-256"),
                    );
                    ui.end_row();
                });
        });
    }

    // ================== 操作按钮 ==================

    fn show_actions(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, is_running: bool) {
        ui.horizontal(|ui| {
            let total_width = theme::BTN_W * 2.0 + theme::GRID_GAP;
            ui.add_space((ui.available_width() - total_width) / 2.0);

            let btn_text = if is_running {
                egui::RichText::new("正在下载...").color(egui::Color32::GRAY)
            } else {
                egui::RichText::new(self.i18n.t("btn.start_download")).strong()
            };

            let start_btn = egui::Button::new(btn_text)
                .fill(if is_running {
                    theme::ACCENT_IDLE
                } else {
                    theme::ACCENT
                })
                .min_size(egui::vec2(theme::BTN_W, theme::BTN_H));

            if ui.add_enabled(!is_running, start_btn).clicked() {
                self.start_download(ctx);
            }

            if ui
                .add(
                    egui::Button::new(self.i18n.t("btn.open_folder"))
                        .min_size(egui::vec2(theme::BTN_W, theme::BTN_H)),
                )
                .clicked()
            {
                let _ = sys::open_in_system(&self.save_dir);
            }
        });
    }

    fn start_download(&mut self, ctx: &egui::Context) {
        let raw_url = self.url.clone();
        if let Err(e) = task::validate_download_url(&raw_url) {
            let mut s = self.shared.lock().unwrap();
            s.fatal = Some(e.to_string());
            ctx.request_repaint();
            return;
        }

        let task_id = format!(
            "gui-{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            TASK_COUNTER.fetch_add(1, Ordering::Relaxed)
        );

        {
            let mut s = self.shared.lock().unwrap();
            s.tasks.insert(
                task_id.clone(),
                TaskView {
                    state: TaskUiState::Running,
                    status: self.i18n.t("status.connecting"),
                    ..Default::default()
                },
            );
            s.action_message = None;
        }

        let expected_hash = if self.hash_input.trim().is_empty() {
            None
        } else {
            Some(self.hash_input.trim().to_string())
        };

        let cmd = if let Some(eng) = task::determine_engine(&raw_url) {
            let mut use_mirror = None;
            let mut filename = None;

            if eng == "http" {
                use_mirror = Some(self.use_mirror);
                filename = Some(self.file_name.clone());
            }

            Command::StartPlugin {
                task_id: task_id.clone(),
                engine: eng.to_string(),
                url: raw_url,
                dir: self.save_dir.clone(),
                expected_hash,
                filename,
                use_mirror,
            }
        } else {
            Command::StartPlugin {
                task_id: task_id.clone(),
                engine: "http".to_string(),
                url: raw_url,
                dir: self.save_dir.clone(),
                expected_hash,
                filename: Some(self.file_name.clone()),
                use_mirror: Some(self.use_mirror),
            }
        };

        if let Err(e) = self.send(&cmd) {
            let mut s = self.shared.lock().unwrap();
            if let Some(t) = s.tasks.get_mut(&task_id) {
                t.state = TaskUiState::Failed;
                t.error = Some(format!("发送命令失败: {}", e));
            }
        }
        self.current_task_id = Some(task_id);
    }

    // ================== 状态卡片 ==================

    fn show_status_card(&mut self, ui: &mut egui::Ui, view: Option<TaskView>) {
        card_frame(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let Some(view) = view else {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(self.i18n.t("status.ready")).color(theme::TEXT_WEAK),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("填写下载地址后点击开始")
                                .size(11.0)
                                .color(theme::TEXT_WEAK),
                        );
                    });
                });
                return;
            };
            match view.state {
                TaskUiState::Failed => {
                    ui.horizontal(|ui| {
                        ui.colored_label(theme::ERR, self.i18n.t("status.failed"));
                        if let Some(e) = &view.error {
                            ui.label(egui::RichText::new(e).weak());
                        }
                        if ui.button("重试").clicked() {
                            self.current_task_id = None;
                        }
                    });
                }
                TaskUiState::Done => {
                    ui.horizontal(|ui| {
                        ui.colored_label(theme::OK, self.i18n.t("status.completed"));
                        if let Some(path) = &view.path {
                            let p = PathBuf::from(path);
                            let ext = p
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("file")
                                .to_uppercase();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(format!("智能执行 .{}", ext)).clicked() {
                                        let _ = self
                                            .send(&Command::RunPostAction { path: path.clone() });
                                    }
                                },
                            );
                        }
                    });

                    if let Some(ref hash_res) = view.hash_result {
                        ui.add_space(theme::GAP_XS);
                        match hash_res {
                            HashStatus::Verified { algorithm, hash } => {
                                ui.colored_label(
                                    theme::OK,
                                    format!("{} 校验通过: {}", algorithm, hash),
                                );
                            }
                            HashStatus::Mismatch { expected, actual } => {
                                ui.colored_label(
                                    theme::ERR,
                                    format!("校验失败!\n预期: {}\n实际: {}", expected, actual),
                                );
                            }
                            HashStatus::Unsupported { expected, error } => {
                                ui.colored_label(
                                    theme::WARN,
                                    format!("无法校验 {}: {}", expected, error),
                                );
                            }
                        }
                    }
                }
                _ => {
                    let progress_bar = egui::ProgressBar::new(view.progress)
                        .animate(true)
                        .show_percentage()
                        .desired_height(theme::BAR_H);
                    ui.add(progress_bar);
                    ui.add_space(theme::GAP_XS);
                    ui.label(&view.status);
                }
            }
        });
    }
}

impl eframe::App for JituanApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let (snapshot, fatal, action_msg) = {
            let s = self.shared.lock().unwrap();
            let snap = self
                .current_task_id
                .as_ref()
                .and_then(|tid| s.tasks.get(tid).cloned());
            (snap, s.fatal.clone(), s.action_message.clone())
        };

        let repaint_needed = snapshot
            .as_ref()
            .is_some_and(|t| t.state == TaskUiState::Running);

        if self.is_settings_open && fatal.is_none() {
            self.show_settings_window(ctx);
        }
        if self.is_editing_mirrors && fatal.is_none() {
            self.show_mirrors_window(ctx);
        }

        // ================== 主界面 ==================
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(theme::GAP_SM);
            self.show_top_bar(ui);
            ui.add_space(theme::GAP_SM);

            if let Some(err) = &fatal {
                egui::Frame::group(ui.style())
                    .fill(theme::ERR_BG)
                    .inner_margin(egui::Margin::same(theme::GAP_SM))
                    .show(ui, |ui| {
                        ui.colored_label(theme::ERR, err.to_string());
                    });
                ui.add_space(theme::GAP_SM);
            }

            if let Some(msg) = &action_msg {
                egui::Frame::group(ui.style())
                    .fill(theme::NOTICE_BG)
                    .inner_margin(egui::Margin::same(theme::GAP_SM))
                    .show(ui, |ui| {
                        ui.label(msg);
                    });
                ui.add_space(theme::GAP_SM);
            }

            self.show_input_card(ui);
            ui.add_space(theme::GAP_LG);

            let is_running = snapshot
                .as_ref()
                .is_some_and(|t| t.state == TaskUiState::Running);
            self.show_actions(ui, ctx, is_running);
            ui.add_space(theme::GAP_LG);

            self.show_status_card(ui, snapshot);
        });

        if repaint_needed {
            ctx.request_repaint();
        }
    }
}

fn apply_event(state: &mut SharedState, ev: Event) -> bool {
    match ev {
        Event::Progress {
            task_id,
            progress,
            status,
        } => {
            let t = state.tasks.entry(task_id).or_default();
            t.progress = progress;
            t.status = status;
            if t.state == TaskUiState::Idle {
                t.state = TaskUiState::Running;
            }
        }
        Event::Done {
            task_id,
            path,
            hash_status,
        } => {
            let t = state.tasks.entry(task_id).or_default();
            t.progress = 1.0;
            t.state = TaskUiState::Done;
            t.path = Some(path);
            t.hash_result = hash_status;
        }
        Event::Failed { task_id, error } => {
            let t = state.tasks.entry(task_id).or_default();
            t.state = TaskUiState::Failed;
            t.error = Some(error);
        }
        Event::ActionDone { ok, message } => {
            state.action_message =
                Some(format!("{} {}", if ok { "成功" } else { "失败" }, message));
        }
        Event::HelloAck { .. } => {}
        Event::Fatal { error } => {
            state.fatal = Some(error);
        }
    }
    false
}

fn show_fatal_error(msg: &str) {
    eprintln!("{}", msg);
    let _ = rfd::MessageDialog::new()
        .set_title("汲湍启动失败")
        .set_description(msg)
        .set_level(rfd::MessageLevel::Error)
        .show();
}

/// 统一暗色主题：色板、圆角与选中态在启动时一次性设定。
fn configure_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = theme::BG;
    visuals.extreme_bg_color = theme::CARD_ALT;
    visuals.window_fill = theme::CARD;
    visuals.window_rounding = egui::Rounding::same(theme::ROUND + 2.0);
    visuals.widgets.noninteractive.bg_fill = theme::CARD;
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(theme::ROUND);
    visuals.widgets.inactive.rounding = egui::Rounding::same(theme::ROUND);
    visuals.widgets.hovered.rounding = egui::Rounding::same(theme::ROUND);
    visuals.widgets.active.rounding = egui::Rounding::same(theme::ROUND);
    visuals.widgets.hovered.bg_fill = theme::CARD_ALT;
    visuals.selection.bg_fill = theme::SELECTION;
    ctx.set_visuals(visuals);
}

/// 字体优先级：用户自定义字体 > 各平台系统 CJK 字体。
fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let app_settings = settings::load_settings();
    let mut loaded = false;

    if let Some(custom_path) = app_settings.custom_font_path
        && let Ok(font_data) = std::fs::read(&custom_path)
    {
        fonts
            .font_data
            .insert("custom".to_owned(), egui::FontData::from_owned(font_data));
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .insert(0, "custom".to_owned());
        fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
            .unwrap()
            .insert(0, "custom".to_owned());
        loaded = true;
    }

    if !loaded {
        #[cfg(target_os = "windows")]
        let font_path = "C:\\Windows\\Fonts\\msyh.ttc";
        #[cfg(target_os = "macos")]
        let font_path = "/System/Library/Fonts/PingFang.ttc";
        #[cfg(target_os = "linux")]
        let font_path = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc";

        if let Ok(font_data) = std::fs::read(font_path) {
            fonts
                .font_data
                .insert("sys_font".to_owned(), egui::FontData::from_owned(font_data));
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .insert(0, "sys_font".to_owned());
            fonts
                .families
                .get_mut(&egui::FontFamily::Monospace)
                .unwrap()
                .insert(0, "sys_font".to_owned());
        }
    }

    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let client = match IpcClient::connect() {
        Ok(c) => c,
        Err(e) => {
            show_fatal_error(&format!("无法连接到汲湍主程序：{}", e));
            return Ok(());
        }
    };

    let read_stream = match client.get_cloned_read_stream() {
        Ok(s) => s,
        Err(e) => {
            show_fatal_error(&format!("无法建立读取通道：{}", e));
            return Ok(());
        }
    };

    let shared = Arc::new(StdMutex::new(SharedState::default()));
    let shared_clone = shared.clone();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([640.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "汲湍",
        options,
        Box::new(move |cc| {
            configure_visuals(&cc.egui_ctx);
            configure_fonts(&cc.egui_ctx);

            let ctx_clone = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(read_stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if let Ok(ev) = serde_json::from_str::<Event>(trimmed) {
                                let should_exit =
                                    apply_event(&mut shared_clone.lock().unwrap(), ev);
                                ctx_clone.request_repaint();
                                if should_exit {
                                    std::thread::sleep(Duration::from_millis(300));
                                    ctx_clone.send_viewport_cmd(egui::ViewportCommand::Close);
                                    return;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                shared_clone.lock().unwrap().fatal = Some("与主程序连接已断开".to_string());
                ctx_clone.request_repaint();
            });

            let stream = client.into_write_stream();
            Ok(Box::new(JituanApp::new(stream, shared)))
        }),
    )
}
