// Собирает русские надписи из кода и данных и показывает, чего нет в словаре.
// Запуск: node forge/tools/lang.mjs словарь.json папка_или_файл… [--write переводы.txt]
// Без --write печатает недостающее, по строке. С --write берёт переводы в том же порядке и дописывает словарь.
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { execFileSync } from "node:child_process";
const cyr = /[а-яё]/i;
/** Надпись без значков по краям: то же самое делает движок перед поиском в словаре. */
export const core = (s) => s.replace(/##.*$/s, "").replace(/^[^\p{L}\p{N}{(«"'\-+<]+/u, "").replace(/[\s:;,.…]+$/u, "");
const unesc = (s) => s.replace(/\\\r?\n\s*/g, "").replace(/\\(u\{?([0-9a-fA-F]{4,6})\}?|.)/gs, (_, c, h) => (h ? String.fromCodePoint(parseInt(h, 16)) : { n: "\n", t: "\t", r: "" }[c] ?? c));

function code(src, kind) {
  const out = [];
  function scan(i, end) {
    // end: до какой скобки читать (вставка внутри строки).
    let depth = 0;
    while (i < src.length) {
      const c = src[i], two = src.slice(i, i + 2);
      if (end && c === "{") depth++;
      if (end && c === "}" && depth-- === 0) return i;
      if (kind !== "py" && two === "//") { i = src.indexOf("\n", i); if (i < 0) return src.length; continue; }
      if (kind !== "py" && two === "/*") { i = src.indexOf("*/", i) + 2; continue; }
      if (kind === "py" && c === "#") { i = src.indexOf("\n", i); if (i < 0) return src.length; continue; }
      if (kind === "rs") {
        const raw = /^r(#*)"/.exec(src.slice(i, i + 6));
        if (raw && !/\w/.test(src[i - 1] ?? "")) { const close = '"' + raw[1], e = src.indexOf(close, i + raw[0].length); i = e + close.length; continue; }
        const ch = /^'(\\.[^']*|[^'\\])'/.exec(src.slice(i, i + 12)); if (ch) { i += ch[0].length; continue; }
      }
      if (kind === "cs" && c === "'") { i += src[i + 1] === "\\" ? src.indexOf("'", i + 3) - i + 1 : 3; continue; }
      const m = kind === "cs" ? /^(\$?@?\$?)("""|")/.exec(src.slice(i, i + 5)) : kind === "py" ? /^(f?)("""|"|')/.exec(src.slice(i, i + 4)) : c === '"' ? ["\"", "", '"'] : null;
      if (!m || (m[1] && /\w/.test(src[i - 1] ?? ""))) { i++; continue; }
      const q = m[2], fmt = m[1].includes("$") || m[1] === "f", verb = m[1].includes("@") || q === '"""' && kind === "cs";
      i += m[0].length;
      let s = "";
      while (i < src.length && !(src.startsWith(q, i) && !(verb && q === '"' && src[i + 1] === '"'))) {
        if (!verb && src[i] === "\\") { s += src.slice(i, i + 2); i += 2; continue; }
        if (verb && q === '"' && src.startsWith('""', i)) { s += '\\"'; i += 2; continue; }
        if (fmt && src[i] === "{" && src[i + 1] !== "{") { i = scan(i + 1, true) + 1; s += "{}"; continue; }
        if (fmt && (src.startsWith("{{", i) || src.startsWith("}}", i))) { s += src[i]; i += 2; continue; }
        s += src[i++];
      }
      i += q.length;
      s = unesc(s);
      if (kind === "rs") s = s.replaceAll("{{", "\u0001").replaceAll("}}", "\u0002").replace(/\{[^{}\n]*\}/g, "{}").replaceAll("\u0001", "{").replaceAll("\u0002", "}");
      if (cyr.test(s)) out.push(s);
    }
    return i;
  }
  scan(0, false);
  return out;
}
/** Поле also: русские названия для разбора приказов, на экран они не попадают. */
function values(v, out = []) {
  if (typeof v === "string") cyr.test(v) && out.push(v);
  else if (v && typeof v === "object") for (const [k, x] of Object.entries(v)) { if (k === "also") continue; if (!Array.isArray(v) && cyr.test(k)) out.push(k); values(x, out); }
  return out;
}
/** Не надписи: правила разбора приказов и подсказка для модели. Игрок их не видит. */
const hidden = (k, f) => /\(\?[<:]|[Ws]\*\(|^Обстановка:|^Справочник:\n/.test(k) || (f.endsWith("Dominion.Agent/Agent.cs") && !/^(пустой |ответ без)/.test(k)) || (f.endsWith("RulePlanner.cs") && !/^(Не понял|разбор)/.test(k));
/** Тесты внутри файлов на Rust не переводим. */
const cut = (s) => s.split(/\n#\[cfg\(test\)\]\nmod /)[0];
export function collect(paths) {
  const seen = new Map();
  const files = execFileSync("git", ["ls-files", "--", ...paths], { maxBuffer: 1 << 26 }).toString().trim().split("\n").filter((f) => /\.(rs|cs|py|json)$/.test(f) && !/(^|\/)(tests|lang)\//.test(f));
  for (const f of files) {
    const s = readFileSync(f, "utf8").replaceAll("\r", ""), ext = f.split(".").pop();
    // Имя и описание программы ОС стоят в её заголовке, то есть в комментарии.
    const head = ext === "py" ? [...s.matchAll(/^# (?:name|about): *(.*)$/gm)].map((m) => m[1]) : [];
    for (const t of ext === "json" ? values(JSON.parse(s.replace(/^\s*\/\/.*$/gm, ""))) : [...head, ...code(ext === "rs" ? cut(s) : s, ext)]) {
      const k = core(t);
      if (cyr.test(k) && !seen.has(k) && !hidden(k, f)) seen.set(k, f);
    }
  }
  return seen;
}
if (process.argv[1]?.endsWith("lang.mjs")) {
  const a = process.argv.slice(2), w = a.indexOf("--write"), from = w < 0 ? null : a.splice(w, 2)[1];
  const [dict, ...paths] = a, have = existsSync(dict) ? JSON.parse(readFileSync(dict, "utf8")) : {};
  const need = [...collect(paths)].filter(([k]) => !(k in have));
  if (!from) {
    let last = ""; let i = 0;
    for (const [k, f] of need) { if (f !== last) console.log(`@ ${(last = f)}`); console.log(`${++i} ${k.replaceAll("\n", "⏎")}`); }
    process.exitCode = need.length ? 1 : 0;
  } else {
    const t = readFileSync(from, "utf8").replaceAll("\r", "").split("\n").filter((l) => /^\d+ /.test(l)).map((l) => [+l.match(/^\d+/)[0], l.replace(/^\d+ /, "")]);
    for (const [i, text] of t) {
      const k = need[i - 1]?.[0]; if (k === undefined) throw new Error(`лишняя строка ${i}`);
      const holes = (s) => (s.match(/\{\d*\}/g) ?? []).length;
      if (text !== "-" && holes(k) !== holes(text)) console.log(`вставок не столько: ${i} ${k} => ${text}`);
      have[k] = text === "-" ? k : text.replaceAll("⏎", "\n");
    }
    writeFileSync(dict, JSON.stringify(Object.fromEntries(Object.entries(have).sort(([x], [y]) => (x < y ? -1 : 1))), null, 1) + "\n");
    console.log(`в словаре ${Object.keys(have).length}, было нужно ${need.length}, пришло ${t.length}`);
  }
}
