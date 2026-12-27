// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

//! iced 版 GUI 插件（`--features gui --bin jituan-gui`）。
//!
//! 与 Slint 版共用 `IpcClient` 与 `Command`/`Event` 契约：连不上时由客户端
//! 自行拉起主程序并握手；读取线程把 `Event` 经 mpsc 送进 iced 消息循环。
//! 单窗口三页：主界面 / 设置 / 镜像规则。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use iced::widget::{button, checkbox, column, container, progress_bar, row, text, text_input};
use iced::{Element, Size, Subscription, Task};

use jituan_core::core::ipc::client::IpcClient;
use jituan_core::core::ipc::protocol::{Command, Event, HashStatus};
use jituan_core::core::{CURRENT_VERSION, action, i18n::I18n, mirror, settings, sys, task};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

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

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Main,
    Settings,
    Mirrors,
}

struct State {
    page: Page,
    url: String,
    save_dir: String,
    file_name: String,
    hash_input: String,
    use_mirror: bool,
    i18n: I18n,
    custom_font_path: Option<String>,
    font_input: String,
    ui_mirrors: Vec<mirror::MirrorConfig>,
    tasks: HashMap<String, TaskView>,
    order: Vec<String>,
    current_task_id: Option<String>,
    action_message: Option<String>,
    fatal: Option<String>,
    writer: Option<TcpStream>,
    events: Option<Receiver<Event>>,
}

#[derive(Debug, Clone)]
enum Message {
    UrlChanged(String),
    DirChanged(String),
    NameChanged(String),
    HashChanged(String),
    MirrorToggled(bool),
    OpenSettings,
    CloseSettings,
    SetLanguage(String),
    OpenMirrors,
    CloseMirrors,
    SaveMirrors,
    AddRule,
    RemoveRule(usize),
    RuleName(usize, String),
    RuleTarget(usize, String),
    RuleMirror(usize, usize, String),
    AddMirrorBranch(usize),
    RemoveMirrorBranch(usize, usize),
    OpenActionRules,
    FontInput(String),
    SaveFont,
    OpenFolder,
    Start,
    Retry,
    SelectTask(String),
    RunPostAction(String),
    ClearError,
    Poll,
}

fn connect(state: &mut State) {
    let client = match IpcClient::connect() {
        Ok(c) => c,
        Err(e) => {
            state.fatal = Some(format!("无法连接到汲湍主程序：{e}"));
            return;
        }
    };
    let reader = match client.get_cloned_read_stream() {
        Ok(s) => s,
        Err(e) => {
            state.fatal = Some(format!("无法建立读取通道：{e}"));
            return;
        }
    };
    let (tx, rx) = mpsc::channel();
    state.events = Some(rx);
    state.writer = Some(client.into_write_stream());
    std::thread::spawn(move || {
        let mut buf = BufReader::new(reader);
        let mut line = String::new();
        loop {
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if let Ok(ev) = serde_json::from_str::<Event>(line.trim())
                        && tx.send(ev).is_err()
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(Event::Fatal {
            error: "与主程序连接已断开".to_string(),
        });
    });
}

fn send_command(state: &mut State, cmd: &Command) {
    let Some(w) = &mut state.writer else {
        state.fatal = Some("尚未连接到主程序".to_string());
        return;
    };
    match serde_json::to_string(cmd) {
        Ok(line) => {
            let r = w
                .write_all(line.as_bytes())
                .and_then(|_| w.write_all(b"\n"))
                .and_then(|_| w.flush());
            if let Err(e) = r {
                state.fatal = Some(format!("发送命令失败：{e}"));
            }
        }
        Err(e) => state.fatal = Some(e.to_string()),
    }
}

fn apply_event(state: &mut State, ev: Event) {
    match ev {
        Event::Progress {
            task_id,
            progress,
            status,
        } => {
            let t = state.tasks.entry(task_id.clone()).or_default();
            t.progress = progress;
            t.status = status;
            if t.state == TaskUiState::Idle {
                t.state = TaskUiState::Running;
            }
            state.current_task_id = Some(task_id);
        }
        Event::Done {
            task_id,
            path,
            hash_status,
        } => {
            let t = state.tasks.entry(task_id.clone()).or_default();
            t.progress = 1.0;
            t.state = TaskUiState::Done;
            t.path = Some(path);
            t.hash_result = hash_status;
            state.current_task_id = Some(task_id);
        }
        Event::Failed { task_id, error } => {
            let t = state.tasks.entry(task_id.clone()).or_default();
            t.state = TaskUiState::Failed;
            t.error = Some(error);
            state.current_task_id = Some(task_id);
        }
        Event::ActionDone { ok, message } => {
            state.action_message =
                Some(format!("{} {}", if ok { "成功" } else { "失败" }, message));
        }
        Event::Fatal { error } => state.fatal = Some(error),
        _ => {}
    }
}

fn start_download(state: &mut State) {
    let raw_url = state.url.trim().to_string();
    if let Err(e) = task::validate_download_url(&raw_url) {
        state.fatal = Some(e.to_string());
        return;
    }
    state.fatal = None;
    state.action_message = None;

    let task_id = format!(
        "gui-{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default(),
        TASK_COUNTER.fetch_add(1, Ordering::Relaxed)
    );

    let file_name = if state.file_name.trim().is_empty() {
        task::extract_filename_from_url(&raw_url).unwrap_or_default()
    } else {
        state.file_name.trim().to_string()
    };
    state.file_name = file_name.clone();

    let status = state.i18n.t("status.connecting");
    state.tasks.insert(
        task_id.clone(),
        TaskView {
            state: TaskUiState::Running,
            status,
            url: raw_url.clone(),
            ..Default::default()
        },
    );
    state.order.push(task_id.clone());
    state.current_task_id = Some(task_id.clone());

    let expected_hash = if state.hash_input.trim().is_empty() {
        None
    } else {
        Some(state.hash_input.trim().to_string())
    };

    let cmd = match task::determine_engine(&raw_url) {
        Some(eng) if eng != "http" => Command::StartPlugin {
            task_id,
            engine: eng.to_string(),
            url: raw_url,
            dir: state.save_dir.clone(),
            expected_hash,
            filename: None,
            use_mirror: None,
        },
        _ => Command::StartPlugin {
            task_id,
            engine: "http".to_string(),
            url: raw_url,
            dir: state.save_dir.clone(),
            expected_hash,
            filename: Some(file_name),
            use_mirror: Some(state.use_mirror),
        },
    };
    send_command(state, &cmd);
}

fn update(state: &mut State, msg: Message) -> Task<Message> {
    match msg {
        Message::UrlChanged(s) => {
            state.url = s;
            if let Some(name) = task::extract_filename_from_url(&state.url) {
                state.file_name = name;
            }
        }
        Message::DirChanged(s) => state.save_dir = s,
        Message::NameChanged(s) => state.file_name = s,
        Message::HashChanged(s) => state.hash_input = s,
        Message::MirrorToggled(v) => state.use_mirror = v,
        Message::OpenSettings => state.page = Page::Settings,
        Message::CloseSettings => state.page = Page::Main,
        Message::SetLanguage(lang) => state.i18n.set_language(&lang),
        Message::OpenMirrors => {
            state.ui_mirrors = mirror::get_mirrors();
            state.page = Page::Mirrors;
        }
        Message::CloseMirrors => state.page = Page::Settings,
        Message::SaveMirrors => match serde_json::to_string_pretty(&state.ui_mirrors) {
            Ok(json) => {
                if let Err(e) = mirror::save_mirrors(&json) {
                    state.fatal = Some(format!("保存镜像规则失败：{e}"));
                } else {
                    state.page = Page::Settings;
                }
            }
            Err(e) => state.fatal = Some(e.to_string()),
        },
        Message::AddRule => state.ui_mirrors.push(mirror::MirrorConfig {
            name: "新规则".to_string(),
            target: "https://".to_string(),
            mirrors: vec!["https://".to_string()],
        }),
        Message::RemoveRule(i) => {
            if i < state.ui_mirrors.len() {
                state.ui_mirrors.remove(i);
            }
        }
        Message::RuleName(i, s) => {
            if let Some(m) = state.ui_mirrors.get_mut(i) {
                m.name = s;
            }
        }
        Message::RuleTarget(i, s) => {
            if let Some(m) = state.ui_mirrors.get_mut(i) {
                m.target = s;
            }
        }
        Message::RuleMirror(i, j, s) => {
            if let Some(m) = state.ui_mirrors.get_mut(i)
                && let Some(item) = m.mirrors.get_mut(j)
            {
                *item = s;
            }
        }
        Message::AddMirrorBranch(i) => {
            if let Some(m) = state.ui_mirrors.get_mut(i) {
                m.mirrors.push("https://".to_string());
            }
        }
        Message::RemoveMirrorBranch(i, j) => {
            if let Some(m) = state.ui_mirrors.get_mut(i)
                && m.mirrors.len() > 1
                && j < m.mirrors.len()
            {
                m.mirrors.remove(j);
            }
        }
        Message::OpenActionRules => {
            let _ =
                sys::open_in_system(&action::ActionManager::get_config_path().to_string_lossy());
        }
        Message::FontInput(s) => state.font_input = s,
        Message::SaveFont => {
            let path = if state.font_input.trim().is_empty() {
                None
            } else {
                Some(state.font_input.trim().to_string())
            };
            state.custom_font_path = path.clone();
            if let Err(e) = settings::save_settings(&settings::AppSettings {
                custom_font_path: path,
            }) {
                state.fatal = Some(format!("保存字体设置失败：{e}"));
            } else {
                state.action_message = Some("字体已保存，重启 GUI 后生效".to_string());
            }
        }
        Message::OpenFolder => {
            let _ = sys::open_in_system(&state.save_dir);
        }
        Message::Start => start_download(state),
        Message::Retry => state.current_task_id = None,
        Message::SelectTask(id) => state.current_task_id = Some(id),
        Message::RunPostAction(path) => send_command(state, &Command::RunPostAction { path }),
        Message::ClearError => {
            state.fatal = None;
            state.action_message = None;
            if let Some(id) = &state.current_task_id
                && let Some(t) = state.tasks.get_mut(id)
            {
                t.error = None;
            }
        }
        Message::Poll => {
            let evs: Vec<Event> = state
                .events
                .as_ref()
                .map(|rx| {
                    let mut v = Vec::new();
                    while let Ok(ev) = rx.try_recv() {
                        v.push(ev);
                    }
                    v
                })
                .unwrap_or_default();
            for ev in evs {
                apply_event(state, ev);
            }
        }
    }
    Task::none()
}

fn labeled(label: String, field: Element<'_, Message>) -> Element<'_, Message> {
    row(vec![text(label).width(90.0).into(), field])
        .spacing(10)
        .into()
}

fn banner<'a>(content: String, is_error: bool) -> Element<'a, Message> {
    let mark = if is_error { "❌ " } else { "ℹ " };
    container(
        row(vec![
            text(format!("{mark}{content}")).size(13).into(),
            button("清空").on_press(Message::ClearError).into(),
        ])
        .spacing(10),
    )
    .padding(10)
    .into()
}

fn main_view(state: &State) -> Element<'_, Message> {
    let mut children: Vec<Element<'_, Message>> = Vec::new();

    let subtitle = state.i18n.t("app.subtitle");
    children.push(
        row(vec![
            column(vec![
                text(state.i18n.t("app.title")).size(22).into(),
                text(subtitle).size(12).into(),
            ])
            .spacing(2)
            .into(),
            text(format!("v{CURRENT_VERSION}")).size(12).into(),
            button(text(state.i18n.t("btn.settings")))
                .on_press(Message::OpenSettings)
                .into(),
        ])
        .spacing(14)
        .into(),
    );

    if let Some(err) = &state.fatal {
        children.push(banner(err.clone(), true));
    }
    if let Some(msg) = &state.action_message {
        children.push(banner(msg.clone(), false));
    }

    let url_field: Element<'_, Message> = text_input("HTTP / Magnet / FTP", &state.url)
        .on_input(Message::UrlChanged)
        .into();
    children.push(labeled(state.i18n.t("label.download_url"), url_field));

    let dir_field: Element<'_, Message> = row(vec![
        text_input("保存目录", &state.save_dir)
            .on_input(Message::DirChanged)
            .into(),
        button(text(state.i18n.t("btn.select")))
            .on_press(Message::OpenFolder)
            .into(),
    ])
    .spacing(8)
    .into();
    children.push(labeled(state.i18n.t("label.save_to"), dir_field));

    let name_field: Element<'_, Message> = text_input("留空则从下载地址自动推导", &state.file_name)
        .on_input(Message::NameChanged)
        .into();
    children.push(labeled(state.i18n.t("label.filename"), name_field));

    let hash_field: Element<'_, Message> =
        text_input("可选：MD5 / SHA-1 / SHA-256", &state.hash_input)
            .on_input(Message::HashChanged)
            .into();
    children.push(labeled("哈希校验".to_string(), hash_field));

    let is_running = state
        .current_task_id
        .as_ref()
        .and_then(|id| state.tasks.get(id))
        .is_some_and(|t| t.state == TaskUiState::Running);
    let start: Element<'_, Message> = if is_running {
        button("正在下载...").into()
    } else {
        button(text(state.i18n.t("btn.start_download")))
            .on_press(Message::Start)
            .into()
    };
    children.push(
        row(vec![
            start,
            button(text(state.i18n.t("btn.open_folder")))
                .on_press(Message::OpenFolder)
                .into(),
            button("清空错误").on_press(Message::ClearError).into(),
        ])
        .spacing(10)
        .into(),
    );

    children.push(status_view(state));

    let mut recent: Vec<Element<'_, Message>> = Vec::new();
    for id in state.order.iter().rev().take(5) {
        if let Some(t) = state.tasks.get(id) {
            let flag = match t.state {
                TaskUiState::Done => "✅",
                TaskUiState::Failed => "❌",
                TaskUiState::Running => "⬇",
                TaskUiState::Idle => "·",
            };
            let label = format!("{flag} {}  {}", id, t.url);
            recent.push(
                button(text(label).size(12))
                    .on_press(Message::SelectTask(id.clone()))
                    .into(),
            );
        }
    }
    if !recent.is_empty() {
        children.push(text("最近任务").size(14).into());
        children.extend(recent);
    }

    column(children).spacing(10).into()
}

fn status_view(state: &State) -> Element<'_, Message> {
    let Some(id) = &state.current_task_id else {
        return row(vec![
            text(state.i18n.t("status.ready")).size(14).into(),
            text("填写下载地址后点击开始").size(12).into(),
        ])
        .spacing(12)
        .into();
    };
    let Some(t) = state.tasks.get(id) else {
        return text(state.i18n.t("status.ready")).size(14).into();
    };
    match t.state {
        TaskUiState::Failed => column(vec![
            text(state.i18n.t("status.failed")).size(15).into(),
            text(t.error.as_deref().unwrap_or("未知错误"))
                .size(13)
                .into(),
            button("重试").on_press(Message::Retry).into(),
        ])
        .spacing(6)
        .into(),
        TaskUiState::Done => {
            let mut v: Vec<Element<'_, Message>> = vec![
                text(state.i18n.t("status.completed")).size(15).into(),
                text(t.path.as_deref().unwrap_or("")).size(12).into(),
            ];
            if let Some(path) = &t.path {
                v.push(
                    button("智能执行")
                        .on_press(Message::RunPostAction(path.clone()))
                        .into(),
                );
            }
            if let Some(res) = &t.hash_result {
                let msg = match res {
                    HashStatus::Verified { algorithm, hash } => {
                        format!("{algorithm} 校验通过: {hash}")
                    }
                    HashStatus::Mismatch { expected, actual } => {
                        format!("校验失败！预期: {expected} 实际: {actual}")
                    }
                    HashStatus::Unsupported { expected, error } => {
                        format!("无法校验 {expected}: {error}")
                    }
                };
                v.push(text(msg).size(12).into());
            }
            column(v).spacing(6).into()
        }
        _ => column(vec![
            row(vec![
                progress_bar(0.0..=1.0, t.progress).into(),
                text(format!("{:.1}%", t.progress * 100.0)).size(13).into(),
            ])
            .spacing(10)
            .into(),
            text(t.status.as_str()).size(13).into(),
        ])
        .spacing(6)
        .into(),
    }
}

fn settings_view(state: &State) -> Element<'_, Message> {
    let mut v: Vec<Element<'_, Message>> = vec![
        text(state.i18n.t("settings.preferences")).size(20).into(),
        checkbox(state.use_mirror)
            .label(state.i18n.t("settings.mirror"))
            .on_toggle(Message::MirrorToggled)
            .into(),
        row(vec![
            button("管理镜像规则").on_press(Message::OpenMirrors).into(),
            button("管理自动化规则")
                .on_press(Message::OpenActionRules)
                .into(),
        ])
        .spacing(10)
        .into(),
        text(state.i18n.t("settings.language")).size(16).into(),
    ];
    let mut langs: Vec<Element<'_, Message>> = Vec::new();
    for lang in &state.i18n.available_langs {
        let mark = if *lang == state.i18n.current_lang {
            "● "
        } else {
            "○ "
        };
        langs.push(
            button(text(format!("{mark}{lang}")).size(13))
                .on_press(Message::SetLanguage(lang.clone()))
                .into(),
        );
    }
    if !langs.is_empty() {
        v.push(row(langs).spacing(8).into());
    }
    v.push(text("字体设置 (Font)").size(16).into());
    v.push(
        text(
            state
                .custom_font_path
                .as_deref()
                .map(|p| format!("当前字体: {p}"))
                .unwrap_or_else(|| "当前使用系统默认字体".to_string()),
        )
        .size(12)
        .into(),
    );
    v.push(
        row(vec![
            text_input("自定义字体路径 (TTF/TTC/OTF)", &state.font_input)
                .on_input(Message::FontInput)
                .into(),
            button("保存字体").on_press(Message::SaveFont).into(),
        ])
        .spacing(8)
        .into(),
    );
    v.push(button("返回").on_press(Message::CloseSettings).into());
    column(v).spacing(10).into()
}

fn mirrors_view(state: &State) -> Element<'_, Message> {
    let mut v: Vec<Element<'_, Message>> = vec![
        text("智能镜像规则管理").size(20).into(),
        text("不固定位置用星号 * 占位，下载时并发测速选择最快源")
            .size(12)
            .into(),
    ];
    for (i, m) in state.ui_mirrors.iter().enumerate() {
        let mut block: Vec<Element<'_, Message>> = vec![
            row(vec![
                text(format!("序号 {}", i + 1)).width(90.0).into(),
                text_input("名称", &m.name)
                    .on_input(move |s| Message::RuleName(i, s))
                    .into(),
                button("删除规则").on_press(Message::RemoveRule(i)).into(),
            ])
            .spacing(8)
            .into(),
            labeled(
                "原链接".to_string(),
                text_input("例: https://github.com/*", &m.target)
                    .on_input(move |s| Message::RuleTarget(i, s))
                    .into(),
            ),
            text("镜像站分支").size(13).into(),
        ];
        for (j, item) in m.mirrors.iter().enumerate() {
            block.push(labeled(
                format!("分支 {}", j + 1),
                row(vec![
                    text_input("例: https://ghproxy.net/https://github.com/*", item)
                        .on_input(move |s| Message::RuleMirror(i, j, s))
                        .into(),
                    button("+").on_press(Message::AddMirrorBranch(i)).into(),
                    button("-")
                        .on_press(Message::RemoveMirrorBranch(i, j))
                        .into(),
                ])
                .spacing(6)
                .into(),
            ));
        }
        v.push(container(column(block).spacing(6)).padding(10).into());
    }
    v.push(
        row(vec![
            button("添加新规则").on_press(Message::AddRule).into(),
            button("保存并生效").on_press(Message::SaveMirrors).into(),
            button("返回").on_press(Message::CloseMirrors).into(),
        ])
        .spacing(10)
        .into(),
    );
    column(v).spacing(10).into()
}

fn view(state: &State) -> Element<'_, Message> {
    let content = match state.page {
        Page::Main => main_view(state),
        Page::Settings => settings_view(state),
        Page::Mirrors => mirrors_view(state),
    };
    container(content).width(iced::Fill).padding(16).into()
}

fn subscription(_: &State) -> Subscription<Message> {
    iced::time::every(Duration::from_millis(100)).map(|_| Message::Poll)
}

fn boot() -> State {
    let app_settings = settings::load_settings();
    let mut state = State {
        page: Page::Main,
        url: String::new(),
        save_dir: sys::get_download_dir().to_string_lossy().to_string(),
        file_name: String::new(),
        hash_input: String::new(),
        use_mirror: true,
        i18n: I18n::new(),
        font_input: app_settings.custom_font_path.clone().unwrap_or_default(),
        custom_font_path: app_settings.custom_font_path,
        ui_mirrors: Vec::new(),
        tasks: HashMap::new(),
        order: Vec::new(),
        current_task_id: None,
        action_message: None,
        fatal: None,
        writer: None,
        events: None,
    };
    connect(&mut state);
    state
}

pub fn main() -> iced::Result {
    let app = iced::application(boot, update, view)
        .title("汲湍 (JiTuan)")
        .theme(|_: &State| iced::Theme::Dark)
        .subscription(subscription)
        .window_size(Size::new(820.0, 640.0))
        .centered();

    let app = match settings::load_settings().custom_font_path {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => app.font(bytes),
            Err(_) => app,
        },
        None => app,
    };
    app.run()
}
