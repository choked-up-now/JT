# 汲湍 (JiTuan) v0.23.2

发布日期：2026-12-26

## 行为变更

- **双图形界面**：新增两套可分别勾选的 GUI 插件——`jituan-gui`（iced）与
  `jituan-gui-slint`（Slint），均通过既有 IPC 协议与核心通信。主程序按候选顺序
  探测可用 GUI；安装向导、快捷方式、卸载清理与 macOS 产物已同步接入两套实现。
- **自动更新以独立形态回归**：不再嵌入 GUI，改为独立 `jituan-update` 可执行文件，
  支持 `--alpha`（允许预发布）与 `--install`（下载后静默安装）。版本检查改查
  `choked-up-now/JT` 的 Release 列表，复用现有 `reqwest` / `rustls` 网络栈，
  不引入 `semver`。更新逻辑与 GUI 完全解耦。

## 工程改进

- `full` feature 保持不含 `gui-slint`：Slint 编译在发版脚本、macOS backfill 与
  本地构建脚本里各单列一条，避免其渲染后端与 MSRV 要求扩散到所有 CI 组合。
- CI 矩阵、`Clippy (bins, full)` 与 `installer-target` 补入 `gui-slint` 覆盖；
  macOS backfill 在切到历史 tag 后仅在 `Cargo.toml` 含该 feature 时才补编。
- `rust-toolchain.toml` 保持裸 `channel = "stable"`，由各平台 Default host 自解析；
  仓库地址、下载指引与发版管线均指向 `choked-up-now/JT`。

## 安装

前往 Releases 页面下载 Windows 安装包 `JiTuan_v0.23.2_Setup.exe` 或 Linux 压缩包
`JiTuan-v0.23.2-Linux-x86_64.tar.gz`；macOS DMG 由构建流程自动补全。

Windows 安装向导支持中英双语，可按需勾选核心（必选）、GUI（iced）、GUI（Slint）、
CLI、HTTP 引擎（标准 / 实验性 Lite）、P2P、FTP 与哈希校验组件。

## 已知问题

`jituan-update` 的源码与 feature 已就绪，但尚未随安装包或 macOS DMG 分发；
当前版本仍需前往 Releases 页面手动获取新版。

## 开源协议

GNU Affero General Public License v3.0 (AGPL-3.0)。
