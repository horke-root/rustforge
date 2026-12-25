// Собирает гайды одной страницей: docs/index.html (английский) и docs/ru.html (русский).
// Запуск: node tools/docs.mjs
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, posix } from "node:path";
import { fileURLToPath } from "node:url";
const docs = join(dirname(fileURLToPath(import.meta.url)), "../docs"), read = (f) => readFileSync(join(docs, f), "utf8").replaceAll("\r", "");
const esc = (s) => s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
const slug = (s) => s.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, "").trim().replace(/\s/g, "-");

const english = { transform: "Place, rotation and size", stream: "A prefab that appears near the camera and vanishes far away: for big worlds", tag: "Words for search from scripts", mesh: "A simple shape: box, sphere, plane and others", material: "Physically based material", model: "A glTF file with its materials and animation", lod: "Simplified shape at a distance, made automatically", scatter: "Many copies in a volume: asteroids, a forest, debris", light: "Sun, lamp, spotlight or glowing panel", camera: "The eyes of the game, 3D or 2D", environment: "Background, ambient light and fog, one per scene", sky: "A sphere around the camera with your shader", sprite: "A picture for 2D games, with frames in a grid", label: "Text in the world, for 2D", body: "An object that obeys physics", collider: "Something to bump into", character: "Walks, jumps and climbs steps", body2d: "Physics body in 2D", collider2d: "Collisions in 2D", script: "Code in Python, C# or a graph", navmap: "The area where agents look for a path, built from colliders", agent: "Walks over the navigation map and avoids others", mind: "An agent driven by a language model", animator: "Plays a clip from a model file with smooth transitions", ik: "Pulls the end of a bone chain to a goal", motion: "Moves, spins or swings without code", terrain: "Endless land from a seed, loaded around the camera", stars: "The real night sky", particles: "Fire, smoke, sparks, engine trails", audio: "Plays a file, in space or everywhere", ui: "A screen element; nested ones go inside the parent" };
// Поля берутся из справочника, который движок пишет сам.
function components() {
  return read("api.md").split("\n### `").slice(1).map((part) => {
    const id = part.slice(0, part.indexOf("`"));
    if (!english[id]) throw new Error(`нет английского описания компонента ${id}`);
    const fields = [...part.split("\n## ")[0].matchAll(/^\| `(\w+)` \| [^|]* \| `(.*?)` \|/gm)].map((m) => (/[А-Яа-я]/.test(m[2]) ? `\`${m[1]}\`` : `\`${m[1]}\` ${m[2]}`));
    return `| \`${id}\` | ${english[id]} | ${fields.join(", ")} |`;
  }).join("\n").replace(/^/, "| Component | What it is | Fields and defaults |\n| --- | --- | --- |\n");
}

/** Простой Markdown: заголовки, списки, таблицы, код, ссылки, картинки. */
function html(md, link) {
  const line = (s) => {
    const code = [];
    s = s.replace(/`([^`]+)`/g, (_, c) => `\u0001${code.push(c) - 1}\u0001`);
    s = esc(s).replace(/!\[([^\]]*)\]\(([^)]+)\)/g, (_, a, u) => `<img src="${u.replace("../", "")}" alt="${a}" loading="lazy">`)
      .replace(/\[([^\]]+)\]\(([^)]+)\)/g, (_, t, u) => `<a href="${link(u)}">${t}</a>`)
      .replace(/\*\*([^*]+)\*\*/g, "<b>$1</b>").replace(/(^|[\s(])\*([^*]+)\*/g, "$1<i>$2</i>");
    return s.replace(/\u0001(\d+)\u0001/g, (_, i) => `<code>${esc(code[i].replaceAll("\\|", "|"))}</code>`);
  };
  const cells = (l) => l.trim().slice(1, -1).split(/(?<!\\)\|/).map((c) => line(c.trim()));
  const out = [], toc = [], used = new Set(), l = md.split("\n");
  for (let i = 0; i < l.length; i++) {
    const s = l[i];
    let m;
    if (s.startsWith("```")) { const c = []; while (!l[++i].startsWith("```")) c.push(l[i]); out.push(`<pre><code>${esc(c.join("\n"))}</code></pre>`); }
    else if ((m = s.match(/^(#{1,4}) (.*)/))) {
      let id = slug(m[2].replaceAll("`", "")); while (used.has(id)) id += "-1"; used.add(id);
      if (m[1].length === 2) toc.push([id, m[2]]);
      out.push(`<h${m[1].length} id="${id}">${line(m[2])}</h${m[1].length}>`);
    } else if (s.startsWith("|")) {
      const head = cells(s), rows = []; i++;
      while (l[i + 1]?.startsWith("|")) rows.push(cells(l[++i]));
      out.push(`<div class="wide"><table>${head.some(Boolean) ? `<thead><tr>${head.map((c) => `<th>${c}</th>`).join("")}</tr></thead>` : ""}<tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`);
    } else if ((m = s.match(/^(-|\d+\.) /))) {
      const tag = m[1] === "-" ? "ul" : "ol", re = tag === "ul" ? /^- (.*)/ : /^\d+\. (.*)/, items = [];
      const start = tag === "ol" ? parseInt(m[1]) : 1;
      i--; while ((m = l[i + 1]?.match(re))) { items.push(`<li>${line(m[1])}</li>`); i++; }
      out.push(`<${tag}${start > 1 ? ` start="${start}"` : ""}>${items.join("")}</${tag}>`);
    } else if (s.trim()) { const p = [s]; while (l[i + 1]?.trim() && !/^(#|\||```|- |\d+\. )/.test(l[i + 1])) p.push(l[++i]); out.push(`<p>${line(p.join(" "))}</p>`); }
  }
  return { body: out.join("\n"), toc };
}

const page = ({ lang, title, lead, other, body, toc, contents, caption }) => `<!DOCTYPE html>
<html lang="${lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
<meta name="description" content="${lead}">
<link rel="stylesheet" href="guide.css">
</head>
<body>
<header>
<div><b>RustForgeEngine</b><nav>${other}</nav></div>
<h1>${title}</h1>
<p>${lead}</p>
<figure><img src="img/economy-dark.png" alt="${caption}" width="1600" height="950"><figcaption>${caption}</figcaption></figure>
</header>
<div class="page">
<details class="toc" open><summary>${contents}</summary>${toc.map(([id, t]) => `<a href="#${id}">${esc(t)}</a>`).join("")}</details>
<main>
${body}
</main>
</div>
<script>if (matchMedia("(max-width: 900px)").matches) document.querySelector(".toc").open = false</script>
</body>
</html>
`;
const git = '<a href="https://github.com/horke-root/rustforge">GitHub</a>';
{
  const md = read("en/guide.md").replace("{{components}}", () => components()).split("\n## ");
  const r = html("## " + md.slice(1).join("\n## "), (u) => u);
  writeFileSync(join(docs, "index.html"), page({ lang: "en", title: "RustForgeEngine guide", contents: "Contents", ...r, other: `<a href="ru.html">Русский</a>${git}`,
    lead: "An open-source engine for games with a deep economy and a dedicated server. From the first launch to your own modules.",
    caption: "Several values of a trade tax compared on the game server, with conclusions in words." }));
}
{
  // Русский гайд складывается из отдельных документов: заголовки опускаются на уровень.
  const files = ["editor", "project", "scripting", "live", "economy", "jobs", "ai", "platforms", "upscaling", "modules", "architecture", "status", "api"];
  const names = new Map(files.map((f) => [f, read(f + ".md").match(/^# (.*)/)[1]]));
  let start = readFileSync(join(docs, "../README.ru.md"), "utf8").replaceAll("\r", "");
  start = "## Начало\n" + start.slice(start.indexOf("Открытый игровой движок"), start.indexOf("## Документы")).replace("## Начать", "### Установка");
  const all = files.map((f) => { let code = false; return read(f + ".md").split("\n").map((l) => { if (l.startsWith("```")) code = !code; return !code && /^#+ /.test(l) ? "#" + l : l; }).join("\n"); });
  const link = (u) => {
    if (/^(https?:|#)/.test(u)) return u;
    const [f, at] = u.split("#"), n = posix.basename(f, ".md");
    return at ? "#" + at : names.has(n) ? "#" + slug(names.get(n)) : u;
  };
  const r = html([start, ...all].join("\n\n"), link);
  writeFileSync(join(docs, "ru.html"), page({ lang: "ru", title: "Гайд по RustForgeEngine", contents: "Содержание", ...r, other: `<a href="index.html">English</a>${git}`,
    lead: "Открытый движок для игр с глубокой экономикой и отдельным сервером. От первого запуска до своих модулей.",
    caption: "Два варианта торгового налога, сравнённые на сервере игры, и выводы словами." }));
}
