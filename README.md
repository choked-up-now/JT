# 汲湍 (JiTuan)

[![Version](https://img.shields.io/badge/version-0.23.1-blue.svg)](https://atomgit.com/choked-up-now/JT/releases)
[![License](https://img.shields.io/badge/license-AGPL--3.0-green.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey.svg)]()
[![Language](https://img.shields.io/badge/language-Rust-orange.svg)](https://www.rust-lang.org/)
[![Architecture](https://img.shields.io/badge/architecture-Microkernel%20%2B%20Plugins-brightgreen.svg)]()

极致轻量、多线程并发的现代化下载引擎。基于 Rust 编写，采用“微内核 + 进程级插件”架构：主程序只做任务调度与 IPC 通信，所有网络协议（GUI、P2P、FTP 等）全部下沉为独立插件进程。

## 核心特性

- **极限微内核**：`jituan.exe` 剥离了一切非必要依赖，移除了正则引擎、跨平台路径探测等第三方库，直接调用系统原生 API。主程序体积被极限压缩至仅 **0.64 MB**（无任何外部运行时）。
- **多协议插件化**：P2P、FTP、哈希校验、甚至图形界面（GUI）统统作为独立进程运行。主程序只负责拉起它们，并通过标准输入输出（stdout）和本地 TCP 解析 JSON 协议。
- **原生哈希校验**：内置 `jituan-hash` 独立插件，智能调用 Windows 底层 `certutil` 进行极速哈希计算（支持 MD5, SHA-1, SHA-256, SHA-512），体积仅 0.54 MB。
- **绝对的崩溃隔离**：任何插件发生崩溃，都不会影响主程序在后台默默下载。
- **后台驻留**：关掉 GUI 窗口不会中断下载，主程序会在后台继续工作，并在无 GUI 连接 30 秒后自动安全退出。
- **智能线程动态调节 (AIMD)**：基于微块任务队列动态调整并发，带宽充足且无错误时探增线程，出现失败时并发减半并进入冷却期。
- **断点续传**：HTTP 下载按秒持久化 `.jtdl` 进度文件，FTP 原生支持 REST 续传，任意时刻中断均可无缝恢复。
- **按需定制安装**：采用 NSIS 打包，安装向导支持中英双语，可自由勾选所需插件，体积极致轻量。

## 安装指南

请前往 [Releases](https://atomgit.com/choked-up-now/JT/releases) 页面下载最新的安装包（`JiTuan_vX.Y.Z_Setup.exe`）。

安装向导中提供以下可选组件：
- **核心 (Core)**：必选。汲湍的调度引擎。
- **图形界面 (GUI Plugin)**：可选，两套实现可分别勾选——`jituan-gui`（iced）与
  `jituan-gui-slint`（Slint），均通过 IPC 与核心通信。
- **P2P 插件**：可选。用于下载磁力链接或种子文件。
- **FTP 插件**：可选。用于下载标准 FTP 或 FTPS 资源。
- **哈希校验 (Hash Plugin)**：可选。用于下载完成后的文件完整性校验。
- **命令行版 (CLI)**：可选。自动加入系统环境变量 `PATH`。

## 从源码构建

本项目使用标准的 Rust 工具链，确保已安装 Rust 环境以及 NSIS 打包工具。

```bash
# 1. 编译微内核主程序
cargo build --release --bin jituan
# 2. 编译 GUI 插件
cargo build --release --features gui --bin jituan-gui
# 2b. 编译 Slint GUI 插件
cargo build --release --features gui-slint --bin jituan-gui-slint
# 3. 编译 CLI 前端
cargo build --release --features cli --bin jituan-cli
# 4. 编译 P2P 插件
cargo build --release --features p2p --bin jituan-p2p
# 5. 编译 FTP 插件
cargo build --release --features ftp --bin jituan-ftp
# 6. 编译 Hash 插件
cargo build --release --features hash --bin jituan-hash
```

### Windows 工具链注意事项

`rust-toolchain.toml` 只声明平台无关的部分：裸 `channel = "stable"`、
`clippy` / `rustfmt` 组件、`minimal` profile。rustup 按各平台自己的
Default host 补全，不写死 host 三元组——否则 WSL 的 Linux host 与
macOS backfill runner 都会报 `target tuple in channel name`。

本机 Windows 用 `rustup set default-host x86_64-pc-windows-gnullvm`
钉住 host，并给该工具链装 `rust-mingw` 组件；`.cargo/config.toml` 已把
gnullvm target 的 linker / ar / CC / CXX 指向 `D:\llvm-mingw\bin\clang.exe`
等，链接走 `lld` 并启用 `+crt-static`，产物无外部运行时。该段含本机绝对
路径，仅在 Windows 本机有效；CI 上编 gnullvm target 需自备 clang 环境。

CI 的 Windows runner 由 action 显式指定 msvc 工具链（`RUSTUP_TOOLCHAIN`
优先级高于 toolchain 文件），toolchain 文件不再干预 host 选择。

下载慢或卡住时：rustup 的 `RUSTUP_DIST_SERVER` / `RUSTUP_UPDATE_ROOT`
已永久指向 rsproxy，crates 索引走用户级 cargo 配置的 `rsproxy-sparse`；
三者均无需在每次会话中重设。

rustup 更新失败回滚常见 `os error 145`（目录不是空的）。清理时只删
`<rustup home>/toolchains/<半损坏工具链>` 与 `downloads/*.partial`，
不要删整个 `.rustup`。

守门命令一律用 `cargo ...`，不带 `+stable` 前缀。

## 开源协议
本项目采用 [GNU Affero General Public License v3.0 (AGPL-3.0)](LICENSE) 开源协议。
这意味着你可以自由修改和分发代码，但如果将其部署为网络服务，或者修改后分发，必须开源你修改后的全部代码，以此杜绝任何未经授权的闭源“换皮”与商业白嫖。

