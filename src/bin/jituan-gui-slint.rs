// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

//! Slint 版 GUI 插件（`--features gui-slint --bin jituan-gui-slint`）。
//!
//! IPC 契约与 iced 版完全一致：共用 `IpcClient`，事件线程通过
//! `invoke_from_event_loop` 回到 UI 线程刷新属性。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

slint::include_modules!();

use jituan_core::core::ipc::client::IpcClient;
use jituan_core::core::ipc::protocol::{Command, Event, HashStatus};
use jituan_core::core::{CURRENT_VERSION, action, i18n::I18n, mirror, settings, sys, task};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static TASK_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default, PartialEq)]
enum TaskUiState {
    #[default]
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Default)]
struct TaskView {
    progress: f32,
    status: String,
    state: TaskUiState,
    path: Option<String>,
    error: Option<String>,
    hash_result: Option<HashStatus>,
    url: String,
}

struct Shared {
    tasks: HashMap<String, TaskView>,
    order: Vec<String>,
    current: Option<String>,
    fatal: Option<String>,
    action_message: Option<String>,
    i18n: I18n,
}

impl Shared {
    fn view(&self) -> Option<&TaskView> {
        self.current.as_ref().and_then(|id| self.tasks.get(id))
    }
}

fn hash_result_text(res: &HashStatus) -> String {
    match res {
        HashStatus::Verified { algorithm, hash } => format!("{algorithm} 校验通过: {hash}"),
        HashStatus::Mismatch { expected, actual } => {
            format!("校验失败！预期: {expected} 实际: {actual}")
        }
        HashStatus::Unsupported { expected, error } => format!("无法校验 {expected}: {error}"),
    }
}

fn sync_ui(ui: &MainWindow, sh: &Shared) {
    let t = |key: &str| sh.i18n.t(key);
    ui.set_version(CURRENT_VERSION.into());
    ui.set_subtitle(t("app.subtitle").into());
    ui.set_url_label(t("label.download_url").into());
    ui.set_dir_label(t("label.save_to").into());
    ui.set_name_label(t("label.filename").into());
    ui.set_hash_label("哈希校验".into());
    ui.set_start_label(t("btn.start_download").into());
    ui.set_folder_label(t("btn.open_folder").into());
    ui.set_settings_label(t("btn.settings").into());

    match sh.view() {
        Some(v) => {
            ui.set_status(v.status.as_str().into());
            ui.set_progress(v.progress);
            ui.set_failed(v.state == TaskUiState::Failed);
            ui.set_done(v.state == TaskUiState::Done);
            ui.set_task_path(v.path.as_deref().unwrap_or("").into());
            ui.set_hash_result(
                v.hash_result
                    .as_ref()
                    .map(hash_result_text)
                    .unwrap_or_default()
                    .into(),
            );
            ui.set_error(
                v.error
                    .clone()
                    .or_else(|| sh.fatal.clone())
                    .unwrap_or_default()
                    .into(),
            );
        }
        None => {
            ui.set_status(t("status.ready").into());
            ui.set_progress(0.0);
            ui.set_failed(false);
            ui.set_done(false);
            ui.set_task_path("".into());
            ui.set_hash_result("".into());
            ui.set_error(sh.fatal.clone().unwrap_or_default().into());
        }
    }
    ui.set_notice(sh.action_message.clone().unwrap_or_default().into());

    let mut recent = String::new();
    for id in sh.order.iter().rev().take(5) {
        if let Some(v) = sh.tasks.get(id) {
            let flag = match v.state {
                TaskUiState::Done => "✅",
                TaskUiState::Failed => "❌",
                TaskUiState::Running => "⬇",
                TaskUiState::Idle => "·",
            };
            recent.push_str(&format!("{flag} {id}  {}\n", v.url));
        }
    }
    ui.set_recent(recent.trim_end().into());
}

fn apply_event(sh: &mut Shared, ev: Event) {
    match ev {
        Event::Progress {
            task_id,
            progress,
            status,
        } => {
            let v = sh.tasks.entry(task_id.clone()).or_default();
            v.progress = progress;
            v.status = status;
            if v.state == TaskUiState::Idle {
                v.state = TaskUiState::Running;
            }
            sh.current = Some(task_id);
        }
        Event::Done {
            task_id,
            path,
            hash_status,
        } => {
            let v = sh.tasks.entry(task_id.clone()).or_default();
            v.progress = 1.0;
            v.state = TaskUiState::Done;
            v.path = Some(path);
            v.hash_result = hash_status;
            sh.current = Some(task_id);
        }
        Event::Failed { task_id, error } => {
            let v = sh.tasks.entry(task_id.clone()).or_default();
            v.state = TaskUiState::Failed;
            v.error = Some(error);
            sh.current = Some(task_id);
        }
        Event::ActionDone { ok, message } => {
            sh.action_message = Some(format!("{} {}", if ok { "成功" } else { "失败" }, message));
        }
        Event::Fatal { error } => sh.fatal = Some(error),
        _ => {}
    }
}

fn main() -> anyhow::Result<()> {
    let ui = MainWindow::new()?;
    let shared = Arc::new(Mutex::new(Shared {
        tasks: HashMap::new(),
        order: Vec::new(),
        current: None,
        fatal: None,
        action_message: None,
        i18n: I18n::new(),
    }));

    let app_settings = settings::load_settings();
    ui.set_save_dir(sys::get_download_dir().to_string_lossy().to_string().into());
    ui.set_font_path(app_settings.custom_font_path.unwrap_or_default().into());
    ui.set_use_mirror(true);
    sync_ui(&ui, &shared.lock().unwrap());

    let client = match IpcClient::connect() {
        Ok(c) => c,
        Err(e) => {
            shared.lock().unwrap().fatal = Some(format!("无法连接到汲湍主程序：{e}"));
            sync_ui(&ui, &shared.lock().unwrap());
            ui.run()?;
            return Ok(());
        }
    };
    let reader = client.get_cloned_read_stream()?;
    let writer = Arc::new(Mutex::new(client.into_write_stream()));

    let ui_weak = ui.as_weak();
    let sh_thread = shared.clone();
    std::thread::spawn(move || {
        let mut buf = BufReader::new(reader);
        let mut line = String::new();
        loop {
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if let Ok(ev) = serde_json::from_str::<Event>(line.trim()) {
                        let done = matches!(ev, Event::Fatal { .. });
                        {
                            let mut sh = sh_thread.lock().unwrap();
                            apply_event(&mut sh, ev);
                        }
                        let w = ui_weak.clone();
                        let sh = sh_thread.clone();
                        let r = slint::invoke_from_event_loop(move || {
                            if let Some(u) = w.upgrade() {
                                sync_ui(&u, &sh.lock().unwrap());
                            }
                        });
                        if r.is_err() || done {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        let w = ui_weak.clone();
        let sh = sh_thread.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(u) = w.upgrade() {
                sh.lock().unwrap().fatal = Some("与主程序连接已断开".to_string());
                sync_ui(&u, &sh.lock().unwrap());
            }
        });
    });

    let send = {
        let w = writer.clone();
        move |cmd: &Command| -> Result<(), String> {
            let line = serde_json::to_string(cmd).map_err(|e| e.to_string())?;
            let mut s = w.lock().map_err(|e| e.to_string())?;
            s.write_all(line.as_bytes())
                .and_then(|_| s.write_all(b"\n"))
                .and_then(|_| s.flush())
                .map_err(|e| e.to_string())
        }
    };

    {
        let w = ui.as_weak();
        ui.on_url_edited(move |v| {
            if let Some(u) = w.upgrade()
                && let Some(name) = task::extract_filename_from_url(v.as_str())
            {
                u.set_file_name(name.into());
            }
        });
    }

    {
        let sh = shared.clone();
        let w = ui.as_weak();
        let send = send.clone();
        ui.on_start_download(move || {
            let Some(u) = w.upgrade() else { return };
            let url = u.get_url().trim().to_string();
            if let Err(e) = task::validate_download_url(&url) {
                sh.lock().unwrap().fatal = Some(e.to_string());
                sync_ui(&u, &sh.lock().unwrap());
                return;
            }
            let name = {
                let n = u.get_file_name();
                let s = n.trim();
                if s.is_empty() {
                    task::extract_filename_from_url(&url).unwrap_or_default()
                } else {
                    s.to_string()
                }
            };
            u.set_file_name(name.as_str().into());

            let task_id = format!(
                "gui-{}-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or_default(),
                TASK_COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let expected_hash = {
                let h = u.get_hash_input();
                let s = h.trim();
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_string())
                }
            };
            let cmd = match task::determine_engine(&url) {
                Some(eng) if eng != "http" => Command::StartPlugin {
                    task_id: task_id.clone(),
                    engine: eng.to_string(),
                    url: url.clone(),
                    dir: u.get_save_dir().to_string(),
                    expected_hash,
                    filename: None,
                    use_mirror: None,
                },
                _ => Command::StartPlugin {
                    task_id: task_id.clone(),
                    engine: "http".to_string(),
                    url: url.clone(),
                    dir: u.get_save_dir().to_string(),
                    expected_hash,
                    filename: Some(name),
                    use_mirror: Some(u.get_use_mirror()),
                },
            };
            {
                let mut sh = sh.lock().unwrap();
                sh.fatal = None;
                sh.action_message = None;
                let status = sh.i18n.t("status.connecting");
                sh.tasks.insert(
                    task_id.clone(),
                    TaskView {
                        state: TaskUiState::Running,
                        status,
                        url,
                        ..Default::default()
                    },
                );
                sh.order.push(task_id.clone());
                sh.current = Some(task_id.clone());
            }
            if let Err(e) = send(&cmd) {
                let mut sh = sh.lock().unwrap();
                if let Some(v) = sh.tasks.get_mut(&task_id) {
                    v.state = TaskUiState::Failed;
                    v.error = Some(format!("发送命令失败: {e}"));
                }
            }
            sync_ui(&u, &sh.lock().unwrap());
        });
    }

    {
        let w = ui.as_weak();
        ui.on_open_folder(move || {
            if let Some(u) = w.upgrade() {
                let _ = sys::open_in_system(u.get_save_dir().as_ref());
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_open_mirrors(move || {
            if let Some(u) = w.upgrade() {
                u.set_mirrors_json(mirror::get_mirrors_raw().into());
                u.set_show_mirrors(true);
            }
        });
    }
    ui.on_open_settings({
        let w = ui.as_weak();
        move || {
            if let Some(u) = w.upgrade() {
                u.set_show_settings(true);
                u.set_show_mirrors(false);
            }
        }
    });
    ui.on_close_mirrors({
        let w = ui.as_weak();
        move || {
            if let Some(u) = w.upgrade() {
                u.set_show_mirrors(false);
            }
        }
    });
    ui.on_close_settings({
        let w = ui.as_weak();
        move || {
            if let Some(u) = w.upgrade() {
                u.set_show_settings(false);
            }
        }
    });
    {
        let sh = shared.clone();
        let w = ui.as_weak();
        ui.on_save_mirrors(move || {
            if let Some(u) = w.upgrade() {
                let json = u.get_mirrors_json().to_string();
                let mut sh = sh.lock().unwrap();
                match mirror::save_mirrors(&json) {
                    Ok(()) => {
                        sh.action_message = Some("镜像规则已保存并生效".to_string());
                        u.set_show_mirrors(false);
                    }
                    Err(e) => sh.fatal = Some(format!("保存镜像规则失败：{e}")),
                }
                sync_ui(&u, &sh);
            }
        });
    }
    {
        let sh = shared.clone();
        let w = ui.as_weak();
        ui.on_save_font(move || {
            if let Some(u) = w.upgrade() {
                let p = u.get_font_path().to_string();
                let path = if p.trim().is_empty() {
                    None
                } else {
                    Some(p.trim().to_string())
                };
                let mut sh = sh.lock().unwrap();
                match settings::save_settings(&settings::AppSettings {
                    custom_font_path: path,
                }) {
                    Ok(()) => sh.action_message = Some("字体已保存，重启 GUI 后生效".to_string()),
                    Err(e) => sh.fatal = Some(format!("保存字体设置失败：{e}")),
                }
                sync_ui(&u, &sh);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_open_action_rules(move || {
            let _ = w;
            let _ =
                sys::open_in_system(&action::ActionManager::get_config_path().to_string_lossy());
        });
    }
    {
        let sh = shared.clone();
        let w = ui.as_weak();
        ui.on_set_language(move |lang| {
            if let Some(u) = w.upgrade() {
                let mut sh = sh.lock().unwrap();
                sh.i18n.set_language(lang.as_str());
                sync_ui(&u, &sh);
            }
        });
    }
    {
        let sh = shared.clone();
        let w = ui.as_weak();
        ui.on_retry(move || {
            if let Some(u) = w.upgrade() {
                let mut sh = sh.lock().unwrap();
                sh.current = None;
                sh.fatal = None;
                sync_ui(&u, &sh);
            }
        });
    }
    {
        let sh = shared.clone();
        let w = ui.as_weak();
        let send = send.clone();
        ui.on_run_post_action(move || {
            if let Some(u) = w.upgrade() {
                let path = {
                    let sh = sh.lock().unwrap();
                    sh.view().and_then(|v| v.path.clone()).unwrap_or_default()
                };
                if !path.is_empty()
                    && let Err(e) = send(&Command::RunPostAction { path })
                {
                    let mut sh = sh.lock().unwrap();
                    sh.fatal = Some(format!("发送命令失败：{e}"));
                    sync_ui(&u, &sh);
                }
            }
        });
    }
    {
        let sh = shared.clone();
        let w = ui.as_weak();
        ui.on_clear_error(move || {
            if let Some(u) = w.upgrade() {
                let mut sh = sh.lock().unwrap();
                sh.fatal = None;
                sh.action_message = None;
                if let Some(id) = sh.current.clone()
                    && let Some(v) = sh.tasks.get_mut(&id)
                {
                    v.error = None;
                }
                sync_ui(&u, &sh);
            }
        });
    }

    ui.run()?;
    Ok(())
}
