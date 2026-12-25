// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

//! 独立的自动更新检查/安装工具。
//! 不依赖 GUI：由用户手动运行，或由外部调度触发。

use anyhow::{Context, Result};
use serde::Deserialize;
use std::io::Write;

#[derive(Deserialize)]
struct AtomGitRelease {
    tag_name: String,
    assets: Vec<AtomGitAsset>,
}

#[derive(Deserialize)]
struct AtomGitAsset {
    name: String,
    browser_download_url: String,
}

const UPDATE_API_URL: &str = "https://api.atomgit.com/api/v5/repos/choked-up-now/JT/releases";

/// 解析 `major.minor.patch`，并标记是否带预发布后缀。
fn parse_version(s: &str) -> Option<(u64, u64, u64, bool)> {
    let core = s.trim_start_matches('v');
    let (core, pre) = match core.split_once('-') {
        Some((c, p)) => (c, !p.is_empty()),
        None => (core, false),
    };
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next()?.parse().ok()?;
    let patch = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

async fn find_update(allow_alpha: bool) -> Result<Option<(String, String)>> {
    let current = parse_version(env!("CARGO_PKG_VERSION")).context("当前版本号无法解析")?;

    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let resp = client
        .get(UPDATE_API_URL)
        .header("User-Agent", "JiTuan-Updater")
        .header("Accept", "application/json")
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let releases: Vec<AtomGitRelease> = serde_json::from_str(&resp.text().await?)?;

    let mut best = current;
    let mut best_asset = None;
    for release in releases {
        let tag = release.tag_name.trim_start_matches('v').to_string();
        let Some(ver) = parse_version(&tag) else {
            continue;
        };
        if !allow_alpha && ver.3 {
            continue;
        }
        if (ver.0, ver.1, ver.2) <= (best.0, best.1, best.2) {
            continue;
        }
        if let Some(asset) = release.assets.iter().find(|a| a.name.ends_with(".exe")) {
            best = ver;
            best_asset = Some((tag, asset.browser_download_url.clone()));
        }
    }
    Ok(best_asset)
}

async fn download_and_install(url: &str) -> Result<()> {
    let bytes = reqwest::Client::new()
        .get(url)
        .send()
        .await?
        .bytes()
        .await?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let temp = std::env::temp_dir().join(format!("JiTuan_Update_{}.exe", stamp));
    {
        let mut f = std::fs::File::create(&temp)?;
        f.write_all(&bytes)?;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(&temp);
        cmd.arg("/S");
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
        cmd.stdin(std::process::Stdio::null());
        cmd.creation_flags(0x08000000);
        cmd.spawn()?;
        println!("安装程序已启动：{}", temp.display());
    }
    #[cfg(not(target_os = "windows"))]
    {
        println!("非 Windows 平台请手动运行：{}", temp.display());
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let allow_alpha = args.iter().any(|a| a == "--alpha");
    let install = args.iter().any(|a| a == "--install");

    match find_update(allow_alpha).await? {
        None => println!("已是最新版本 v{}", env!("CARGO_PKG_VERSION")),
        Some((ver, url)) => {
            println!("发现新版本 v{}", ver);
            println!("下载地址：{}", url);
            if install {
                download_and_install(&url).await?;
            } else {
                println!("追加 --install 可下载并静默安装。");
            }
        }
    }
    Ok(())
}
