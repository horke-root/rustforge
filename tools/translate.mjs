// Дописывает словарь переводом через Gemini. Ключ берётся только из переменной среды GEMINI_API_KEY и нигде не пишется.
// Запуск: node forge/tools/translate.mjs словарь.json [--with готовый_словарь.json] папка_или_файл…
// GEMINI_MODEL: имя модели, иначе берётся самая новая обычная flash. Готовое сохраняется после каждой пачки: прерванное можно продолжить.
import { readFileSync, writeFileSync, existsSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";
import { collect } from "./lang.mjs";

const key = process.env.GEMINI_API_KEY, host = process.env.GEMINI_URL ?? "https://generativelanguage.googleapis.com/v1beta";
if (!key) { console.error("Нет ключа: задайте GEMINI_API_KEY"); process.exit(2); }
const a = process.argv.slice(2), n = a.indexOf("--with"), extra = n < 0 ? {} : JSON.parse(readFileSync(a.splice(n, 2)[1], "utf8"));
const [dict, ...paths] = a, have = existsSync(dict) ? JSON.parse(readFileSync(dict, "utf8")) : {};
const wait = (s) => new Promise((r) => setTimeout(r, s * 1000));

async function call(path, body) {
  for (let t = 0; ; t++) {
    let r, text;
    try { r = await fetch(`${host}/${path}`, { method: body ? "POST" : "GET", headers: { "x-goog-api-key": key, "content-type": "application/json" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(180000) }); text = await r.text(); }
    catch (e) { if (t >= 4) throw new Error(`нет связи с Gemini: ${e.message}`); await wait(5 * (t + 1)); continue; }
    if (r.ok) return JSON.parse(text);
    let why = text, day = false;
    try { const e = JSON.parse(text).error; why = e.message; day = JSON.stringify(e.details ?? "").includes("PerDay"); } catch {}
    if (r.status === 429 && (day || t >= 6)) throw Object.assign(new Error(why.slice(0, 600)), { quota: true });
    if ((r.status === 429 || r.status >= 500) && t < 6) { const s = Math.min(65, +(/retry in ([\d.]+)s/i.exec(why)?.[1] ?? 10 * (t + 1)) + 1); console.log(`Gemini просит подождать ${Math.ceil(s)} с`); await wait(s); continue; }
    throw new Error(`Gemini ответил ${r.status}: ${why.slice(0, 300)}`);
  }
}
// У каждой модели своя дневная квота: кончилась у одной, берём следующую.
const version = (m) => +(/gemini-(\d+(?:\.\d+)?)-flash(-lite)?$/.exec(m)?.[1] ?? -1) - (m.endsWith("-lite") ? 100 : 0);
async function pick() {
  if (process.env.GEMINI_MODEL) return [process.env.GEMINI_MODEL];
  const list = (await call("models?pageSize=1000")).models.filter((m) => m.supportedGenerationMethods?.includes("generateContent")).map((m) => m.name.replace("models/", ""));
  const best = list.filter((m) => version(m) !== -1 && version(m) !== -101).sort((x, y) => version(y) - version(x));
  if (!best.length) throw new Error(`не выбрал модель, задайте GEMINI_MODEL. Есть: ${list.join(", ")}`);
  return best;
}

const rules = `You translate the interface of a game engine editor (RustForgeEngine) and of a space strategy game (Dominion) from Russian to English.
Each input line has a number, the source file and the text. Return every number once with its English text.
Rules:
- Short, natural interface English as in Unity or a good PC game. Sentence case. Names of ships, sectors and factions are translated as evocative proper names.
- {} is a value inserted by the program. Keep exactly as many {} as in the source. If the English order differs, number them by source order: {0}, {1}.
- Keep line breaks, markdown, keyboard keys, file names, code, commands, URLs and symbols as they are.
- Text inside «» uses "" in English. Do not add a final period: the program strips it from the source and puts it back.
- Lowercase stays lowercase when the text is a fragment of a sentence.
- Consistent terms: сущность entity, заготовка prefab, запись record, крепость fortress, руда ore, добытчик miner, разведчик scout, грузовик hauler, истребитель fighter, крейсер cruiser, врата gate, отмель shoal, ангар hangar, трюм cargo hold, отряд squad, ядро Core (the main AI speaking to the player), кредиты credits, кр cr, заявка order, справочник codex, запуск launch.`;
const schema = { type: "ARRAY", items: { type: "OBJECT", properties: { n: { type: "INTEGER" }, en: { type: "STRING" } }, required: ["n", "en"] } };
const holes = (s) => (s.match(/\{\d*\}/g) ?? []).length;
/** Что не так с переводом, или пусто. */
const wrong = (ru, en) => (typeof en !== "string" || !en.trim() ? "пусто" : holes(ru) !== holes(en) ? "вставок {} не столько" : /[а-яё]/i.test(en) && !/ru|рус/i.test(ru) ? "остался русский" : "");

// Клиент игры читает только свой словарь, поэтому общие строки в него копируются.
const all = [...collect(paths)];
for (const [k] of all) if (!(k in have) && k in extra) have[k] = extra[k];
const need = all.filter(([k]) => !(k in have));
console.log(`Перевести: ${need.length}`);
if (need.length) {
  const models = await pick();
  console.log(`Модель: ${models[0]}`);
  mkdirSync(dirname(dict), { recursive: true });
  // Словарь мог поправить человек, пока идёт перевод: его строки важнее.
  const save = () => writeFileSync(dict, JSON.stringify(Object.fromEntries(Object.entries(Object.assign(have, existsSync(dict) ? JSON.parse(readFileSync(dict, "utf8")) : {})).sort(([x], [y]) => (x < y ? -1 : 1))), null, 1) + "\n");
  const sample = Object.entries({ ...extra, ...have }).filter(([k]) => k.length < 60).slice(0, 60).map(([k, v]) => `${k} => ${v}`).join("\n");
  let left = need, done = 0;
  for (let round = 0; round < 3 && left.length; round++) {
    const bad = [], packs = [];
    for (let i = 0; i < left.length; i += 150) packs.push(left.slice(i, i + 150));
    const work = async () => {
      for (let p; (p = packs.shift()); ) {
        const text = p.map(([k, f], i) => JSON.stringify({ n: i + 1, file: f, ru: k })).join("\n");
        const ask = { systemInstruction: { parts: [{ text: rules + (sample ? `\nAlready translated, keep the style:\n${sample}` : "") }] }, contents: [{ role: "user", parts: [{ text }] }], generationConfig: { temperature: 0.2, maxOutputTokens: 65536, responseMimeType: "application/json", responseSchema: schema } };
        let r;
        while (!r) {
          try { r = await call(`models/${models[0]}:generateContent`, ask); }
          catch (e) {
            if (!e.quota) throw e;
            console.log(`Квота ${models.shift()} кончилась: ${e.message.split("\n")[0]}`);
            if (!models.length) { console.log(`Квоты кончились у всех моделей. Готово ${done} из ${need.length}, повторите команду завтра или с платным ключом.`); process.exit(1); }
            console.log(`Дальше: ${models[0]}`);
          }
        }
        let out = [];
        try { out = JSON.parse(r.candidates[0].content.parts.map((x) => x.text ?? "").join("")); } catch { console.log("ответ не разобрать, пачка пойдёт ещё раз"); }
        const by = new Map(out.map((x) => [x.n, x.en]));
        p.forEach(([k, f], i) => { const why = wrong(k, by.get(i + 1)); if (why) bad.push([k, f, why]); else { have[k] = by.get(i + 1); done++; } });
        save();
        console.log(`${done} из ${need.length}`);
      }
    };
    await work();
    left = bad;
  }
  for (const [k, f, why] of left) console.log(`не переведено (${why}): ${f}: ${k}`);
  if (left.length) console.log("Повторите команду: она возьмёт только недостающее.");
}
