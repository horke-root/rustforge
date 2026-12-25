//! Поставить и запустить собранную игру: на этом компьютере, в браузере, на подключённом телефоне.
//! Часть про телефон из `android_deployment.py` движка O3DE.
//! Copyright (c) Contributors to the Open 3D Engine Project, SPDX-License-Identifier: Apache-2.0 OR MIT.
use crate::export::{Job, Package, file_name};
use crate::{android, run, tools};
use std::path::Path;
use std::process::Command;

/// Подключённые телефоны и чем плохи остальные.
fn devices(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut good, mut bad) = (vec![], vec![]);
    for l in text.lines().filter(|l| !l.starts_with("List") && !l.starts_with('*')) {
        match l.split_whitespace().collect::<Vec<_>>()[..] {
            [id, "device", ..] => good.push(id.into()),
            [id, "unauthorized", ..] => bad.push(format!("{id}: разрешите отладку на экране телефона")),
            [id, state, ..] => bad.push(format!("{id}: {state}")),
            _ => {}
        }
    }
    (good, bad)
}

pub fn start(j: &Job, x: &Package, done: &Path) -> Result<(), String> {
    match j.platform.pack.as_str() {
        "web" => crate::serve::run(&j.to, 8080),
        "apk" => phone(j, x, done),
        "folder" if !j.platform.cross() => {
            let name = j.to.join(format!("{}{}", file_name(&x.project.name), j.platform.exe));
            let s = Command::new(&name).current_dir(&j.to).status().map_err(|e| format!("{}: {e}", name.display()))?;
            if s.success() { Ok(()) } else { Err(format!("игра закрылась с кодом {}", s.code().unwrap_or(-1))) }
        }
        _ => Err(format!("запустить игру для {} отсюда нельзя", j.platform.title)),
    }
}
fn phone(j: &Job, x: &Package, apk: &Path) -> Result<(), String> {
    let mut vars = tools::vars();
    tools::find(&j.platform, &mut vars);
    let adb = format!("{}/adb{}", vars.get("adb").ok_or("нет adb: поставьте Android SDK Platform-Tools")?, std::env::consts::EXE_SUFFIX);
    let (good, bad) = devices(&run(Command::new(&adb).arg("devices"))?);
    for b in &bad { println!("Внимание: {b}") }
    if good.is_empty() { return Err("нет подключённого телефона с включённой отладкой по USB".into()) }
    let id = android::id(&x.project)?;
    for d in good {
        println!("{d}: ставлю");
        run(Command::new(&adb).args(["-s", &d, "install", "-r"]).arg(apk)).map_err(|e| {
            // Старую копию не удаляем сами: с ней пропали бы сохранения.
            if e.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") { format!("на телефоне {d} стоит {id} с другой подписью. Удалите её сами: сохранения пропадут") } else { e }
        })?;
        run(Command::new(&adb).args(["-s", &d, "shell", "am", "start", "-n", &format!("{id}/android.app.NativeActivity")]))?;
        println!("{d}: запущено");
    }
    Ok(())
}

#[test]
fn only_allowed_phones_are_used() {
    let (good, bad) = devices("* daemon started\nList of devices attached\nA1\tdevice\nB2\tunauthorized\nC3\toffline\n\n");
    assert_eq!(good, ["A1"]);
    assert_eq!(bad.len(), 2);
}
