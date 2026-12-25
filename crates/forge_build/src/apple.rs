//! Папка .app: у Mac файлы игры лежат в Resources, у iPhone рядом с программой. Подписывает её уже codesign или Xcode.
use crate::export::{Folder, Job, Package, Source, file_name};
use crate::{NOTICE, xml};
use std::path::{Path, PathBuf};

pub fn pack(j: &Job, x: &Package, player: &Path) -> Result<PathBuf, String> {
    let phone = j.platform.id == "ios";
    let get = |k: &str, d: &str| xml(x.project.settings.get("apple").and_then(|v| v.get(k)).and_then(|v| v.as_str()).unwrap_or(d));
    let app = j.to.join(format!("{}.app", file_name(&x.project.name)));
    let (base, bin, data) = if phone { ("", "", "assets") } else { ("Contents/", "Contents/MacOS/", "Contents/Resources/game") };
    let mut d = Folder::open(&app)?;
    d.program(&format!("{bin}forge-player"), &player.join("forge-player"))?;
    for (f, s) in &x.files { d.add(&format!("{data}/{f}"), s)? }
    d.add(&format!("{data}/NOTICE.txt"), &Source::Text(NOTICE.into()))?;
    if phone { d.add("forge.pack.json", &Source::Text(x.pack()?))? }
    let more = if phone { "<key>MinimumOSVersion</key><string>16.0</string><key>LSRequiresIPhoneOS</key><true/><key>UILaunchScreen</key><dict/><key>UIRequiresFullScreen</key><true/><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array><key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>" } else { "<key>LSMinimumSystemVersion</key><string>13.0</string><key>NSHighResolutionCapable</key><true/>" };
    let (name, v) = (xml(&x.project.name), get("version", "1.0"));
    d.add(&format!("{base}Info.plist"), &Source::Text(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>CFBundleName</key><string>{name}</string><key>CFBundleDisplayName</key><string>{name}</string><key>CFBundleIdentifier</key><string>{}</string><key>CFBundleExecutable</key><string>forge-player</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>{v}</string><key>CFBundleVersion</key><string>{v}</string>{more}</dict></plist>\n", get("id", "dev.forge.game"))))?;
    d.close(None)
}

#[test]
fn an_apple_bundle_has_everything() {
    for (id, files) in [("macos", ["Contents/Info.plist", "Contents/MacOS/forge-player", "Contents/Resources/game/forge.project.json"]), ("ios", ["Info.plist", "forge.pack.json", "assets/main.scene.json"])] {
        let (dir, j, player) = crate::export::test::sample(id, id);
        let app = pack(&j, &crate::export::collect(&j.from, &j.platform, false, None).unwrap(), &player).unwrap();
        for f in files { assert!(app.join(f).exists(), "{f}") }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
