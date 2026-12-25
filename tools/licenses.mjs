// Собирает NOTICE.md из лицензий всех библиотек и падает, если появилась неразрешённая.
// Запуск: node tools/licenses.mjs
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
const root = join(dirname(process.argv[1]), "..");
// Все позволяют продавать закрытую игру без отчислений. GPL, LGPL и «только для некоммерческого» сюда не попадут.
const free = ["MIT", "MIT-0", "Apache-2.0", "Zlib", "BSD-2-Clause", "BSD-3-Clause", "ISC", "0BSD", "BSL-1.0", "CC0-1.0", "Unlicense", "Unicode-3.0", "OFL-1.1", "Ubuntu-font-1.0", "CDLA-Permissive-2.0", "Apache-2.0 WITH LLVM-exception"];
// «A OR B»: хватит одной разрешённой. «A AND B»: нужны все.
const ok = (e) => {
  e = e.trim();
  const split = (word) => { let d = 0, at = 0; const out = []; const re = new RegExp(`\\(|\\)|\\s${word}\\s`, "g"); for (let m; (m = re.exec(e)); ) { if (m[0] === "(") d++; else if (m[0] === ")") d--; else if (!d) { out.push(e.slice(at, m.index)); at = re.lastIndex; } } return at ? [...out, e.slice(at)] : null; };
  const or = split("OR"); if (or) return or.some(ok);
  const and = split("AND"); if (and) return and.every(ok);
  return e.startsWith("(") && e.endsWith(")") ? ok(e.slice(1, -1)) : free.includes(e);
};
const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--features", "forge_player/raytracing,forge_player/virtual_geometry"], { cwd: root, maxBuffer: 1 << 29 }));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n])), byId = new Map(meta.packages.map((p) => [p.id, p]));
// Только то, что попадает в программу: без инструментов сборки и тестов.
const seen = new Set(), queue = [...meta.workspace_members];
while (queue.length) { const id = queue.pop(); if (seen.has(id)) continue; seen.add(id); for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) queue.push(d.pkg); }
const list = [...seen].map((i) => byId.get(i)).filter((p) => p.source).sort((a, b) => a.name.localeCompare(b.name));
const norm = (l) => (l ?? "").replaceAll("/", " OR ").replace(/\s+/g, " ").trim();
const bad = list.filter((p) => !ok(norm(p.license)));
const texts = new Map(), none = [];
for (const p of list) {
  const dir = dirname(p.manifest_path);
  let files = readdirSync(dir).filter((f) => /^(licen[cs]e|copying|copyright|notice|unlicense)/i.test(f) && !/\.(rs|toml|html|json)$/i.test(f));
  const mit = files.filter((f) => /mit/i.test(f));
  if (mit.length && /\bMIT\b/.test(p.license) && !/AND/.test(p.license)) files = mit;
  let any = false;
  for (const f of files) try { const t = readFileSync(join(dir, f), "utf8").replaceAll("\r", "").trim(); (texts.get(t) ?? texts.set(t, []).get(t)).push(`${p.name} ${p.version}`); any = true; } catch {}
  if (!any) none.push(p);
}
const fence = "~~~";
writeFileSync(join(root, "NOTICE.md"), `# Чужая работа внутри Forge

Forge распространяется по лицензии MIT. В готовую игру входят библиотеки ниже. Все разрешают продавать игру, закрывать её код и не платить отчислений.
Обязанность одна: приложить этот файл к игре. \`forge export\` делает это сам.

Файл собирает \`node tools/licenses.mjs\`, руками не править.

| Библиотека | Версия | Лицензия |
| --- | --- | --- |
${list.map((p) => `| [${p.name}](https://crates.io/crates/${p.name}) | ${p.version} | ${norm(p.license)} |`).join("\n")}
| [O3DE](https://github.com/o3de/o3de): код сборки и звёзды, переписаны на Rust, данные каталога звёзд | 2610.0 | Apache-2.0 OR MIT, взято по MIT |
| [Roslyn](https://github.com/dotnet/roslyn), только для игр со скриптами C# | 4.14 | MIT |
| [FidelityFX FSR 1](https://github.com/GPUOpen-Effects/FidelityFX-FSR), фильтр увеличения | 1.0 | MIT |

## Без своего файла лицензии

У этих библиотек лицензия указана только в описании: ${none.map((p) => `${p.name} (${norm(p.license)}${p.authors.length ? ", " + p.authors.map((a) => a.replace(/\s*<.*?>/, "")).join(", ") : ""})`).join("; ")}.

## Тексты лицензий

O3DE: Copyright (c) Contributors to the Open 3D Engine Project. Roslyn: Copyright (c) .NET Foundation and Contributors. FSR: Copyright (c) 2021 Advanced Micro Devices, Inc. Все по лицензии MIT, её текст ниже.

${[...texts].map(([t, who]) => `### ${[...new Set(who)].join(", ")}\n\n${fence}\n${t}\n${fence}`).join("\n\n")}
`);
console.log(`Библиотек: ${list.length}, текстов: ${texts.size}, без текста: ${none.length}`);
if (bad.length) { console.error("Нельзя без решения владельца:\n" + bad.map((p) => `  ${p.name}: ${p.license}`).join("\n")); process.exit(1); }
