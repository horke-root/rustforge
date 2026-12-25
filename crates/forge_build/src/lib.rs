//! Сборка игры под разные системы. Порядок работы взят у Open 3D Engine и переписан на Rust под Forge:
//! описание систем (`cmake/Platform`), проверка инструментов (`android_support.py`), упаковка (`export_project.py`),
//! установка на устройство (`android_deployment.py`).
//! Copyright (c) Contributors to the Open 3D Engine Project, SPDX-License-Identifier: Apache-2.0 OR MIT.
mod android;
mod apple;
pub mod device;
pub mod export;
pub mod make;
pub mod platform;
pub mod serve;
pub mod tools;

pub use export::{Job, Package};
pub use platform::Platform;

use std::path::Path;
use std::process::Command;

/// Лицензии чужих библиотек: кладутся в каждую игру.
pub const NOTICE: &str = include_str!("../../../NOTICE.md");

pub(crate) fn io(at: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", at.display())
}
/// Запускает программу и ждёт. Её вывод нужен, только если она не справилась.
pub(crate) fn run(c: &mut Command) -> Result<String, String> {
    forge_core::git::quiet(c);
    let name = c.get_program().to_string_lossy().into_owned();
    let o = c.output().map_err(|e| format!("{name}: {e}"))?;
    let (out, err) = (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned());
    if o.status.success() { Ok(out) } else { Err(format!("{name}: {}", [err.trim(), out.trim()].join("\n").trim())) }
}
pub(crate) fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}
