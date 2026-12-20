# 汲湍 (JiTuan) v0.23.1

发布日期：2026-12-20

## 行为变更

- **自动更新功能暂时移除（待重做）**：GUI 启动时的版本检查、手动检查按钮与
  下载安装流程，以及 IPC 中的更新相关命令/事件一并摘除。当前版本不带自动更新，
  请前往 Releases 页面手动获取新版；该功能将在重做后回归。

## 工程改进

- `rust-toolchain.toml` 改为裸 `channel = "stable"`，由各平台按自身 Default host
  解析（本机 gnullvm / WSL linux-gnu / macOS apple-darwin）；CI 增加「禁写死 host
  三元组」校验，macOS backfill 对历史 tag 的 checkout 由 `RUSTUP_TOOLCHAIN` 罩住。
- 仓库地址由 `choked-up-now/JTWin` 迁至 `choked-up-now/JT`，下载指引、安装包
  主页链接、issue 模板与发版管线同步更新。
- `gui` feature 去掉移除自动更新后冗余的 `reqwest` / `rustls` 依赖边，仅开 GUI
  时不再拉入完整 HTTP 栈。
- README 的「Windows 工具链注意事项」整节按当前配置重写。

## 安装

前往 Releases 页面下载 Windows 安装包 `JiTuan_v0.23.1_Setup.exe` 或 Linux 压缩包
`JiTuan-v0.23.1-Linux-x86_64.tar.gz`。Windows 安装向导支持中英双语，可按需勾选
核心、GUI、P2P、FTP、哈希校验、CLI 组件；macOS DMG 由构建流程自动补全。

## 已知问题

自动更新功能暂时不可用，需手动下载新版本。

## 开源协议

GNU Affero General Public License v3.0 (AGPL-3.0)。