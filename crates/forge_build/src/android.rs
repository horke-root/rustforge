//! Один файл APK. Собирают его программы из Android SDK, движок только складывает части.
use crate::export::{Folder, Job, Package, Source};
use crate::{NOTICE, io, run, tools, xml};
use forge_core::Project;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Имя приложения из `settings.android.package`. После выхода в магазин менять нельзя.
pub fn id(p: &Project) -> Result<String, String> {
    let id = p.settings.get("android").and_then(|v| v.get("package")).and_then(|v| v.as_str()).unwrap_or("dev.forge.game");
    if id.split('.').count() < 2 || !id.split('.').all(|w| w.starts_with(|c: char| c.is_ascii_lowercase()) && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')) {
        return Err(format!("settings.android.package: «{id}», нужно вроде com.studio.game"));
    }
    Ok(id.into())
}
/// `settings.android`: package, version, code, orientation.
fn manifest(p: &Project) -> Result<String, String> {
    let s = p.settings.get("android");
    let get = |k: &str, d: &str| s.and_then(|v| v.get(k)).and_then(|v| v.as_str()).unwrap_or(d).to_string();
    let (id, code) = (id(p)?, s.and_then(|v| v.get("code")).and_then(|v| v.as_u64()).unwrap_or(1));
    Ok(format!(r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{id}" android:versionCode="{code}" android:versionName="{}">
  <uses-sdk android:minSdkVersion="30" android:targetSdkVersion="35"/>
  <uses-feature android:name="android.hardware.vulkan.version" android:version="0x401000" android:required="true"/>
  <uses-permission android:name="android.permission.INTERNET"/>
  <application android:label="{}" android:hasCode="false" android:extractNativeLibs="true" android:theme="@android:style/Theme.NoTitleBar.Fullscreen">
    <activity android:name="android.app.NativeActivity" android:exported="true" android:screenOrientation="{}" android:configChanges="orientation|screenSize|screenLayout|keyboardHidden|keyboard|density|uiMode">
      <meta-data android:name="android.app.lib_name" android:value="forge_game"/>
      <intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/></intent-filter>
    </activity>
  </application>
</manifest>"#, xml(&get("version", "1.0")), xml(&p.name), xml(&get("orientation", "sensorLandscape"))))
}

pub fn pack(j: &Job, x: &Package, player: &Path) -> Result<PathBuf, String> {
    let mut vars = tools::vars();
    tools::missing(&tools::find(&j.platform, &mut vars), "game")?;
    let exe = std::env::consts::EXE_SUFFIX;
    let java = |n: &str| Command::new(format!("{}/bin/{n}{exe}", vars["java"]));
    let sdk = |n: &str| Command::new(format!("{}/{n}{exe}", vars["buildtools"]));
    // Рабочая папка своя: содержимое папки человека не трогаем.
    let tmp = j.from.join(".forge/apk");
    let mut d = Folder::open(&tmp.join("files"))?;
    for (f, at) in crate::export::tree(&player.join("lib")) { d.add(&format!("lib/{f}"), &Source::File(at))? }
    for (f, s) in &x.files { d.add(&format!("assets/{f}"), s)? }
    d.add("assets/forge.pack.json", &Source::Text(x.pack()?))?;
    d.add("assets/NOTICE.txt", &Source::Text(NOTICE.into()))?;
    let files = d.close(None)?;
    let _ = std::fs::remove_file(files.join(crate::export::LIST));
    let page = tmp.join("AndroidManifest.xml");
    std::fs::write(&page, manifest(&x.project)?).map_err(io(&page))?;
    let (raw, flat, done) = (tmp.join("raw.apk"), tmp.join("flat.apk"), j.to.join("game.apk"));
    run(sdk("aapt2").arg("link").arg("-o").arg(&raw).arg("--manifest").arg(&page).arg("-I").arg(format!("{}/android.jar", vars["api"])))?;
    run(java("jar").arg("uMf").arg(&raw).arg("-C").arg(&files).arg("."))?;
    run(sdk("zipalign").args(["-f", "-P", "16", "4"]).arg(&raw).arg(&flat))?;
    // Свой ключ для магазина: FORGE_KEYSTORE и FORGE_KEYSTORE_PASS. Без него ключ для проверки, как у Android Studio.
    let own = std::env::var_os("FORGE_KEYSTORE").map(PathBuf::from);
    let key = own.clone().unwrap_or_else(|| j.from.join(".forge/android-debug.jks"));
    let pass = if own.is_some() { "env:FORGE_KEYSTORE_PASS" } else { "pass:android" };
    if own.is_none() && !key.exists() {
        run(java("keytool").args(["-genkeypair", "-storepass", "android", "-keypass", "android", "-alias", "debug", "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000", "-dname", "CN=Forge debug", "-keystore"]).arg(&key))?;
    }
    std::fs::create_dir_all(&j.to).map_err(io(&j.to))?;
    run(java("java").arg("-jar").arg(format!("{}/lib/apksigner.jar", vars["buildtools"])).args(["sign", "--ks-pass", pass, "--ks"]).arg(&key).arg("--out").arg(&done).arg(&flat))?;
    std::fs::remove_dir_all(&tmp).map_err(io(&tmp))?;
    if own.is_none() { println!("APK подписан ключом для проверки, в магазин нужен свой") }
    Ok(done)
}

#[test]
fn the_manifest_is_checked() {
    let with = |id: &str| manifest(&Project { name: "А & Б".into(), settings: serde_json::from_value(serde_json::json!({ "android": { "package": id } })).unwrap(), ..Default::default() });
    assert!(with("com.studio.game").unwrap().contains("А &amp; Б"));
    for bad in ["game", "com.Studio.game", "com.1a.b", "com..b", "a.b\" x=\""] { assert!(with(bad).is_err(), "{bad}") }
}
