// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

/// 仅在启用 `gui-slint` 时生成 Slint 模块。
/// build script 的 cfg 反映 host 而非依赖 feature，因此用 cargo 注入的
/// `CARGO_FEATURE_*` 判断，避免所有 feature 组合都去下载/编译 slint-build 产物。
fn main() {
    if std::env::var_os("CARGO_FEATURE_GUI_SLINT").is_some() {
        slint_build::compile("ui/jituan.slint").expect("slint compile failed");
        println!("cargo:rerun-if-changed=ui/jituan.slint");
    }
}
