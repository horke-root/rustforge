// Проверка кода под macOS и iOS с любой системы: node tools/check-apple.mjs mac|ios. Zig ищет в FORGE_TOOLS/zig.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
const root = resolve(dirname(process.argv[1]), ".."), what = process.argv[2];
const tools = process.env.FORGE_TOOLS ?? join(root, "tools", "bin"), target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const win = process.platform === "win32", exe = win ? ".exe" : "";
const die = (t) => { console.error(t); process.exit(1); };
if (!["mac", "ios"].includes(what)) die("mac или ios");
const only = (d, need) => { const all = existsSync(d) ? readdirSync(d).filter((x) => existsSync(join(d, x, need))) : []; return all.length ? join(d, all.sort().at(-1)).replaceAll("\\", "/") : die(`Нет ${join(d, "*", need)}: docs/platforms.md`); };
// Собрать готовую программу можно только на Mac: библиотеки Apple раздаются только с Xcode.
// Отсюда проверяется весь код на Rust под эту систему: типы, вызовы Metal, окна. Код на C проверяет Zig.
const triple = what === "mac" ? "aarch64-apple-darwin" : "aarch64-apple-ios", id = triple.replaceAll("-", "_"), env = {};
if (process.platform !== "darwin") {
  const dir = join(target, "apple-cc"), zig = only(join(tools, "zig"), "zig" + exe) + "/zig" + exe, sh = win ? ".cmd" : "";
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "cc.mjs"), `import { spawnSync } from "node:child_process";
import { writeFileSync } from "node:fs";
const [tool, ...raw] = process.argv.slice(2), a = [];
for (let i = 0; i < raw.length; i++) { if (["-arch", "-isysroot", "-target"].includes(raw[i])) i++; else if (!/^(--target=|-m(macosx|ios|iphoneos|targetos)|-fembed|-miphone)/.test(raw[i])) a.push(raw[i]); }
// Одному файлу (журнал iOS) нужны заголовки Apple: его проверит только Mac.
if (a.at(-1) === "wrapper.c" && raw.some((x) => x.includes("ios"))) { writeFileSync("empty.c", ""); a[a.length - 1] = "empty.c"; }
process.exit(spawnSync("${zig}", tool === "ar" ? ["ar", ...a] : [tool, "-target", "aarch64-macos", ...a], { stdio: "inherit" }).status ?? 1);`);
  for (const t of ["cc", "c++", "ar"]) writeFileSync(join(dir, t + sh), win ? `@node "%~dp0cc.mjs" ${t} %*\r\n` : `#!/bin/sh\nexec node "$(dirname "$0")/cc.mjs" ${t} "$@"\n`, { mode: 0o755 });
  Object.assign(env, { ["CC_" + id]: join(dir, "cc" + sh), ["CXX_" + id]: join(dir, "c++" + sh), ["AR_" + id]: join(dir, "ar" + sh), SDKROOT: dir });
}
const r = spawnSync("cargo", ["check", "-p", "forge_player", "--lib", "--bins", ...(what === "mac" ? ["-p", "forge_editor"] : []), "--target", triple], { cwd: root, stdio: "inherit", env: { ...process.env, ...env } });
if (r.status) process.exit(r.status);
console.log("Код подходит");
