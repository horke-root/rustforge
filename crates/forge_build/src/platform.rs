//! Описание системы данными. У O3DE это `PAL_<система>.cmake`: что система умеет и чем для неё собирают.
//! Copyright (c) Contributors to the Open 3D Engine Project, SPDX-License-Identifier: Apache-2.0 OR MIT.
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Platform {
    pub id: String,
    pub title: String,
    /// Во что складывать игру: folder, web, apk, app.
    pub pack: String,
    /// Окончание программы в этой системе.
    pub exe: String,
    /// На каких системах можно собрать проигрыватель.
    pub hosts: Vec<String>,
    pub traits: Traits,
    /// Файлы проекта, которые этой системе не нужны.
    pub ignore: Vec<String>,
    /// Файл, по которому видно, что проигрыватель собран.
    pub ready: String,
    pub tools: Vec<Tool>,
    /// По процессорам.
    pub builds: BTreeMap<String, Build>,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Traits {
    pub editor: bool,
    pub server: bool,
    pub csharp: bool,
    pub plugins: bool,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Tool {
    pub id: String,
    pub title: String,
    /// Нужен только при сборке с другой системы.
    pub cross: bool,
    pub optional: bool,
    /// game: нужен для упаковки игры, а не для сборки проигрывателя.
    #[serde(rename = "for")]
    pub stage: String,
    /// Файл внутри папки инструмента: по нему видно, что папка та.
    pub file: String,
    pub env: Vec<String>,
    /// Искать и в PATH.
    pub path: bool,
    /// Обычные места. Звёздочка: любая папка, берётся самая новая.
    pub places: Vec<String>,
    /// Чем спросить версию: ключи программы, строка в файле или, если пусто, имя папки.
    pub run: Vec<String>,
    pub from: Option<From>,
    pub min: String,
    /// Версия обязана совпасть с библиотекой из Cargo.lock.
    pub lock: String,
    pub how: String,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct From {
    pub file: String,
    pub after: String,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Build {
    /// Всё, кроме triple, взять у другого процессора.
    pub same: String,
    pub triple: String,
    pub packages: Vec<String>,
    /// Профиль Cargo для готовой игры. Пусто: release.
    pub release: String,
    pub env: BTreeMap<String, String>,
    pub cross: Option<Cross>,
    pub after: Vec<Step>,
}
/// Добавка, когда собирают с другой системы.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Cross {
    pub command: String,
    pub glibc: String,
    pub env: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    /// Пропустить, если этого инструмента нет.
    pub need: String,
    pub release_only: bool,
    pub run: Vec<String>,
    pub copy: String,
    pub to: String,
}

const OWN: &[&str] = &[
    include_str!("../../../platforms/windows.json"), include_str!("../../../platforms/linux.json"), include_str!("../../../platforms/web.json"),
    include_str!("../../../platforms/android.json"), include_str!("../../../platforms/macos.json"), include_str!("../../../platforms/ios.json"),
];

/// Система, на которой работает движок.
pub fn host() -> &'static str {
    std::env::consts::OS
}
/// Встроенные системы и добавленные человеком в `<папка настроек>/platforms`. Закрытые системы, например приставки, описывают там.
pub fn all() -> Result<Vec<Platform>, String> {
    let mut list: Vec<Platform> = OWN.iter().map(|t| serde_json::from_str(t).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    let dir = crate::tools::home().join("platforms");
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "json")) {
        let p: Platform = std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())).map_err(|e| format!("{}: {e}", f.display()))?;
        list.retain(|x| x.id != p.id);
        list.push(p);
    }
    Ok(list)
}
/// Пусто: эта же система.
pub fn get(id: &str) -> Result<Platform, String> {
    let list = all()?;
    let id = if id.is_empty() { host() } else { id };
    let names = list.iter().map(|p| p.id.clone()).collect::<Vec<_>>().join(", ");
    list.into_iter().find(|p| p.id == id).ok_or(format!("системы «{id}» нет, есть: {names}"))
}
impl Platform {
    pub fn cross(&self) -> bool {
        self.id != host()
    }
    /// Процессор по умолчанию: первый по имени, у телефонов это arm64.
    pub fn build(&self, abi: &str) -> Result<(String, Build), String> {
        let abi = if abi.is_empty() { self.builds.keys().next().cloned().unwrap_or_default() } else { abi.into() };
        let b = self.builds.get(&abi).ok_or_else(|| format!("{}: процессора «{abi}» нет, есть: {}", self.title, self.builds.keys().cloned().collect::<Vec<_>>().join(", ")))?;
        let b = if b.same.is_empty() { b.clone() } else {
            let base = self.builds.get(&b.same).ok_or(format!("{}: нет «{}»", self.title, b.same))?;
            Build { triple: b.triple.clone(), ..base.clone() }
        };
        Ok((abi, b))
    }
    /// Файл, без которого проигрыватель не собран.
    pub fn ready(&self) -> String {
        if self.ready.is_empty() { format!("forge-player{}", self.exe) } else { self.ready.clone() }
    }
}

#[test]
fn every_platform_is_complete() {
    let list = all().unwrap();
    for p in &list {
        assert!(["folder", "web", "apk", "app"].contains(&p.pack.as_str()), "{}", p.id);
        for abi in p.builds.keys() {
            let (_, b) = p.build(abi).unwrap();
            assert!(!b.triple.is_empty() && !b.packages.is_empty() && !b.after.is_empty(), "{} {abi}", p.id);
            for s in &b.after { assert!(s.need.is_empty() || p.tools.iter().any(|t| t.id == s.need && t.optional)); }
        }
        for t in &p.tools { assert!(!t.how.is_empty() && !t.file.is_empty(), "{} {}", p.id, t.id) }
    }
    assert_eq!(get("android").unwrap().build("").unwrap().1.triple, "aarch64-linux-android");
    assert!(get("amiga").unwrap_err().contains("windows"));
}
