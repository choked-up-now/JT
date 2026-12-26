// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

//! Slint 版 GUI 插件（B 方案第二 GUI，`--features gui-slint --bin jituan-gui-slint`）。
//!
//! IPC 契约与 iced 版一致：共用 `IpcClient`，事件线程通过
//! `invoke_from_event_loop` 回到 UI 线程刷新属性。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

slint::include_modules!();

use jituan_core::core::ipc::client::IpcClient;
use jituan_core::core::ipc::protocol::{Command, Event};
use jituan_core::core::{sys, task};
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};

fn main() -> anyhow::Result<()> {
    let ui = MainWindow::new()?;

    let client = match IpcClient::connect() {
        Ok(c) => c,
        Err(e) => {
            ui.set_error(format!("无法连接到汲湍主程序：{e}").into());
            ui.run()?;
            return Ok(());
        }
    };
    let reader = client.get_cloned_read_stream()?;
    let writer = Arc::new(Mutex::new(client.into_write_stream()));

    let ui_weak = ui.as_weak();
    std::thread::spawn(move || {
        let mut buf = BufReader::new(reader);
        let mut line = String::new();
        loop {
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if let Ok(ev) = serde_json::from_str::<Event>(line.trim()) {
                        let w = ui_weak.clone();
                        let done = matches!(ev, Event::Fatal { .. });
                        let r = slint::invoke_from_event_loop(move || {
                            if let Some(u) = w.upgrade() {
                                apply_event(&u, ev);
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
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(u) = w.upgrade() {
                u.set_error("与主程序连接已断开".into());
            }
        });
    });

    ui.set_url(
        "https://github.com/choked-up-now/JT/releases/download/v0.4.2/JiTuan_v0.4.2_Setup.exe"
            .into(),
    );
    ui.set_save_dir(sys::get_download_dir().to_string_lossy().to_string().into());
    ui.set_file_name("JiTuan_v0.4.2_Setup.exe".into());

    let w = writer.clone();
    let ui_weak = ui.as_weak();
    ui.on_start_download(move || {
        let Some(u) = ui_weak.upgrade() else { return };
        let url = u.get_url().to_string();
        if let Err(e) = task::validate_download_url(&url) {
            u.set_error(e.to_string().into());
            return;
        }
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let cmd = Command::StartPlugin {
            task_id: format!("t{id}"),
            engine: "http".to_string(),
            url,
            dir: u.get_save_dir().to_string(),
            expected_hash: None,
            filename: Some(u.get_file_name().to_string()),
            use_mirror: Some(true),
        };
        if let Ok(line) = serde_json::to_string(&cmd)
            && let Ok(mut s) = w.lock()
        {
            let r = s
                .write_all(line.as_bytes())
                .and_then(|_| s.write_all(b"\n"))
                .and_then(|_| s.flush());
            if let Err(e) = r {
                u.set_error(format!("发送命令失败：{e}").into());
            }
        }
    });

    ui.run()?;
    Ok(())
}

fn apply_event(ui: &MainWindow, ev: Event) {
    match ev {
        Event::Progress {
            progress, status, ..
        } => {
            ui.set_progress(progress);
            ui.set_status(status.into());
        }
        Event::Done { path, .. } => {
            ui.set_progress(1.0);
            ui.set_status(format!("已完成：{path}").into());
        }
        Event::Failed { error, .. } => ui.set_error(error.into()),
        Event::Fatal { error } => ui.set_error(error.into()),
        Event::ActionDone { message, .. } => ui.set_status(message.into()),
        _ => {}
    }
}
