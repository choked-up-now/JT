// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

//! iced 版 GUI 插件（B 方案默认 GUI，`--features gui --bin jituan-gui`）。
//!
//! 与 Slint 版共用 `IpcClient`：连不上时由客户端自行拉起主程序并握手。
//! 读取线程把 `Event` 经 mpsc 送进 iced 的消息循环，写侧直接复用 TcpStream。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use iced::widget::{button, column, container, progress_bar, row, text, text_input};
use iced::{Element, Subscription, Task};

use jituan_core::core::ipc::client::IpcClient;
use jituan_core::core::ipc::protocol::{Command, Event};
use jituan_core::core::{sys, task};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

#[derive(Default)]
struct State {
    url: String,
    save_dir: String,
    file_name: String,
    progress: f32,
    status: String,
    error: Option<String>,
    writer: Option<TcpStream>,
    events: Option<Receiver<Event>>,
}

#[derive(Debug, Clone)]
enum Message {
    UrlChanged(String),
    DirChanged(String),
    NameChanged(String),
    Start,
    Poll,
}

fn connect(state: &mut State) {
    let client = match IpcClient::connect() {
        Ok(c) => c,
        Err(e) => {
            state.error = Some(format!("无法连接到汲湍主程序：{e}"));
            return;
        }
    };
    let reader = match client.get_cloned_read_stream() {
        Ok(s) => s,
        Err(e) => {
            state.error = Some(format!("无法建立读取通道：{e}"));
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
        state.error = Some("尚未连接到主程序".to_string());
        return;
    };
    match serde_json::to_string(cmd) {
        Ok(line) => {
            let r = w
                .write_all(line.as_bytes())
                .and_then(|_| w.write_all(b"\n"))
                .and_then(|_| w.flush());
            if let Err(e) = r {
                state.error = Some(format!("发送命令失败：{e}"));
            }
        }
        Err(e) => state.error = Some(e.to_string()),
    }
}

fn apply_event(state: &mut State, ev: Event) {
    match ev {
        Event::Progress {
            progress, status, ..
        } => {
            state.progress = progress;
            state.status = status;
        }
        Event::Done { path, .. } => {
            state.progress = 1.0;
            state.status = format!("已完成：{path}");
        }
        Event::Failed { error, .. } => state.error = Some(error),
        Event::Fatal { error } => state.error = Some(error),
        Event::ActionDone { message, .. } => state.status = message,
        _ => {}
    }
}

fn update(state: &mut State, msg: Message) -> Task<Message> {
    match msg {
        Message::UrlChanged(s) => state.url = s,
        Message::DirChanged(s) => state.save_dir = s,
        Message::NameChanged(s) => state.file_name = s,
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
        Message::Start => {
            if let Err(e) = task::validate_download_url(&state.url) {
                state.error = Some(e.to_string());
            } else {
                let id = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                send_command(
                    state,
                    &Command::StartPlugin {
                        task_id: format!("t{id}"),
                        engine: "http".to_string(),
                        url: state.url.clone(),
                        dir: state.save_dir.clone(),
                        expected_hash: None,
                        filename: Some(state.file_name.clone()),
                        use_mirror: Some(true),
                    },
                );
            }
        }
    }
    Task::none()
}

fn view(state: &State) -> Element<'_, Message> {
    let mut children: Vec<Element<'_, Message>> = vec![
        text("汲湍 (JiTuan)").size(24).into(),
        text("极致轻量、动态并发的桌面下载器").size(14).into(),
        text_input("下载地址", &state.url)
            .on_input(Message::UrlChanged)
            .into(),
        text_input("保存到", &state.save_dir)
            .on_input(Message::DirChanged)
            .into(),
        text_input("文件名", &state.file_name)
            .on_input(Message::NameChanged)
            .into(),
        row(vec![
            button("开始下载").on_press(Message::Start).into(),
            progress_bar(0.0..=1.0, state.progress).into(),
        ])
        .spacing(12)
        .into(),
        text(state.status.as_str()).size(14).into(),
    ];
    if let Some(e) = &state.error {
        children.push(text(e.as_str()).size(14).into());
    }
    container(column(children).spacing(10).padding(20))
        .width(iced::Fill)
        .into()
}

fn subscription(_: &State) -> Subscription<Message> {
    iced::time::every(Duration::from_millis(100)).map(|_| Message::Poll)
}

fn boot() -> State {
    let mut state = State {
        url: "https://github.com/choked-up-now/JT/releases/download/v0.4.2/JiTuan_v0.4.2_Setup.exe"
            .to_string(),
        save_dir: sys::get_download_dir().to_string_lossy().to_string(),
        file_name: "JiTuan_v0.4.2_Setup.exe".to_string(),
        ..Default::default()
    };
    connect(&mut state);
    state
}

pub fn main() -> iced::Result {
    iced::application(boot, update, view)
        .title("汲湍 (JiTuan)")
        .theme(|_: &State| iced::Theme::Dark)
        .subscription(subscription)
        .run()
}
