// Renders every page into `dist`, adds the fonts the pages need, and stops when a link,
// an anchor or a picture leads nowhere. There is no framework: a page is a function that
// takes a language and returns HTML.
import { cp, mkdir, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { home } from "./pages/home.mjs";
import { privacy, terms } from "./pages/legal.mjs";
import { SITE, address, layout } from "./pages/layout.mjs";

const site = import.meta.dirname;
const dist = join(site, "dist");
const PAGES = { home, privacy, terms };

/** Width and height from the head of a WebP file. */
function size(bytes) {
  if (bytes.toString("latin1", 12, 16) === "VP8X") {
    return [bytes.readUIntLE(24, 3) + 1, bytes.readUIntLE(27, 3) + 1];
  }
  return [bytes.readUInt16LE(26) & 0x3fff, bytes.readUInt16LE(28) & 0x3fff];
}

/** The rules for the parts of the font that hold a letter of these pages. */
async function fonts(text) {
  const from = join(site, "node_modules/pretendard");
  const { version } = JSON.parse(await readFile(join(from, "package.json"), "utf8"));
  const css = await readFile(join(from, "dist/web/variable/pretendardvariable-dynamic-subset.css"), "utf8");
  const letters = new Set([...text].map((letter) => letter.codePointAt(0)));
  const folder = `fonts/pretendard-${version}`;
  await mkdir(join(dist, folder), { recursive: true });
  await cp(join(from, "dist/LICENSE.txt"), join(dist, folder, "LICENSE.txt"));
  const rules = [];
  for (const [rule] of css.matchAll(/@font-face \{[^}]+\}/g)) {
    const ranges = rule.match(/unicode-range: ([^;]+)/)[1].split(",").map((range) =>
      range.trim().slice(2).split("-").map((code) => parseInt(code, 16)));
    if (!ranges.some(([first, last = first]) => [...letters].some((code) => code >= first && code <= last))) continue;
    const file = rule.match(/[^/]+\.woff2/)[0];
    await cp(join(from, "dist/web/variable/woff2-dynamic-subset", file), join(dist, folder, file));
    rules.push(rule.replace(/url\([^)]+\)/, `url("/${folder}/${file}")`).replace(/\s+/g, " "));
  }
  return `/* Pretendard ${version}, SIL Open Font License 1.1: /${folder}/LICENSE.txt */\n${rules.join("\n")}\n`;
}

await rm(dist, { recursive: true, force: true });
await cp(join(site, "public"), dist, { recursive: true });

const pages = new Map();
for (const lang of ["en", "ko"]) {
  for (const [page, render] of Object.entries(PAGES)) pages.set(address(lang, page), render(lang));
}
pages.set("/404", layout({
  lang: "ko", page: "home", title: "페이지를 찾을 수 없습니다 · DopeDB", description: "", head: '<meta name="robots" content="noindex">\n',
  body: `<article class="text grid"><h1 class="left">페이지를 찾을 수 없습니다</h1>
<div class="right"><p>주소가 바뀌었거나 없는 페이지입니다.</p><p lang="en">This page does not exist.</p>
<p class="actions"><a class="button" href="/ko">첫 화면으로</a> <a class="quiet" href="/" lang="en">Front page</a></p></div></article>`,
}).replace('data-page="home"', 'data-page="missing"').replace(/<link rel="(canonical|alternate)".*\n/g, ""));

const files = new Set((await readdir(dist, { recursive: true, withFileTypes: true }))
  .filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name).slice(dist.length)));
const problems = [];
for (const [path, html] of pages) {
  for (const [, link] of html.matchAll(/(?:href|src|srcset|data-after)="([^"]*)"/g)) {
    if (/^(https:|mailto:)/.test(link)) {
      const [here, picture] = [link.startsWith(`${SITE}/`), link.slice(SITE.length)];
      if (here && !pages.has(picture) && !files.has(picture)) problems.push(`${path}: ${link}`);
      continue;
    }
    const [target, anchor] = link.split("#");
    const page = pages.get(target || path);
    if (!page && target !== "/site.css" && !files.has(target)) problems.push(`${path}: ${link}`);
    if (anchor && page && !page.includes(` id="${anchor}"`)) problems.push(`${path}: ${link}`);
  }
}
for (const lang of ["en", "ko"]) if (!files.has(`/share-${lang}.png`)) problems.push(`/share-${lang}.png is missing`);
if (problems.length) {
  console.error(`Broken links:\n${[...new Set(problems)].join("\n")}`);
  process.exit(1);
}

for (const [path, html] of pages) {
  const sized = await Promise.all([...html.matchAll(/src="(\/(?:shots|scenes)\/[^"]+)"/g)].map(async ([whole, file]) => {
    const [width, height] = size(await readFile(join(dist, file)));
    return [whole, `${whole} width="${width}" height="${height}"`];
  }));
  const file = join(dist, `${path === "/" ? "/index" : path}.html`);
  await mkdir(join(file, ".."), { recursive: true });
  await writeFile(file, sized.reduce((text, [from, to]) => text.replace(from, to), html));
}
const css = await readFile(join(site, "public/site.css"), "utf8");
// The scenes write with letters that are on no page.
const drawn = await readFile(join(site, "public/tables.js"), "utf8");
await writeFile(join(dist, "site.css"), (await fonts([...pages.values(), drawn].join(""))) + css);
const addresses = [...pages.keys()].filter((path) => path !== "/404").map((path) => `<url><loc>${SITE}${path}</loc></url>`);
await writeFile(join(dist, "sitemap.xml"), `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${addresses.join("")}</urlset>
`);
console.log(`${pages.size} pages in ${dist}`);
