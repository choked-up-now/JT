# 汲湍 (JiTuan) v0.23.0

发布日期：2026-12-19

## 行为变更

- **AIMD 并发判据统一为「带宽充足时探增」**：`adjust_target` 的加性增条件由
  `speed < SPEED_STEP` 改为 `speed >= SPEED_STEP`。此前策略为「速度偏低就加并发」，
  与文档描述相反；现在为「带宽充足且无错误时探增线程，出现失败时并发减半并进入
  冷却期」。HTTP 与极简引擎共用同一决策，两者调度表现会一并变化。速度阈值仍为
  100 KiB / 2s，冷却 3 个控制周期，减半下限 1，上限 `max` 不变。

## 已修复

- **极简引擎 `BufReader::into_inner()` 丢弃已缓冲 body**：`engine_lite` 合并响应头
  与正文时，若 `BufReader` 内部已预读到响应体数据，`into_inner()` 会连同缓冲区一起
  丢弃，导致内容缺失、文件不完整。现改为返回缓冲区中已读部分，保证合并后内容完整。

## 工程改进

- 工具链由根目录 `rust-toolchain.toml` 钉死为 `stable-x86_64-pc-windows-msvc`
  + clippy/rustfmt + `x86_64-pc-windows-gnullvm` target，与 CI 同版本同 host。
- CI 增加「工具链文件同步校验」与 gnullvm 发版路径构建；测试矩阵覆盖
  默认 / cli / http / http-lite / full 五组组合。
- 修复 clippy 1.100 的 `needless_range_loop`（GUI 镜像编辑循环改为 `iter_mut().enumerate()`）。

## 安装

前往 Releases 页面下载 Windows 安装包 `JiTuan_v0.23.0_Setup.exe` 或 Linux 压缩包
`JiTuan-v0.23.0-Linux-x86_64.tar.gz`。Windows 安装向导支持中英双语，可按需勾选核心、GUI、P2P、FTP、哈希校验、CLI 组件。

## 已知问题

无。v0.22.0 说明中列出的「极简引擎可能丢失响应体」「AIMD 判据与文档不一致」两项
均已在本次发布中解决。

## 开源协议

GNU Affero General Public License v3.0 (AGPL-3.0)。