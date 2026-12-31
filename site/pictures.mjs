// Draws the pictures that stand in for the scenes where a browser cannot draw them, and the
// pictures that a link to the site shows. They are the pages themselves in a browser that
// nobody sees, so run this again after a change of the scenes or of the first headline:
//
//     CHROME=/path/to/a/chromium node pictures.mjs
//
// Needs any browser based on Chromium, `cwebp` and `dwebp`.
import { execFile } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { promisify } from "node:util";
import "./build.mjs";
import { address } from "./pages/layout.mjs";

const run = promisify(execFile);
const { CHROME } = process.env;
if (!CHROME) throw new Error("Set CHROME to the program of a browser based on Chromium.");

const [dist, open] = ["dist", "public"].map((folder) => join(import.meta.dirname, folder));
const TYPES = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".webp": "image/webp" };
// The scenes in a wide window, and in the widest one that still has everything in one column.
// The height decides how large a scene is, so a narrower window only shows less of the sides.
const WIDE = [1600, 1000];
const NARROW = { first: [999, 680], told: [1239, 720], last: [999, 900] };
// What a picture leaves of the page.
const alone = (act) => `main > :not(.${act}) { display: none } main > .${act} { margin: 0 }
  body * { visibility: hidden } canvas { visibility: visible }
  @media (max-width: 1239px) { .words { display: none } .pin { padding-top: 84px } .told .scene { top: 0 } }`;
const LEFT = {
  first: alone("first"), told: alone("told"), last: alone("last"),
  share: `nav, .get, .language, .words > :not(h1), .stand .note { visibility: hidden }
    .first { --side: 60px; --foot: 56px; --card: 500px; --card-size: 14.6px } .words > :not(h1) { display: none }
    .top { height: 116px } .logo { font-size: 26px; gap: 14px } .logo img { width: 40px; height: 40px }
    h1 { font-size: 72px }`,
};

const server = createServer(async ({ url }, answer) => {
  const { pathname, searchParams } = new URL(url, "http://localhost");
  const file = extname(pathname) ? pathname : `${pathname === "/" ? "/index" : pathname}.html`;
  const bytes = await readFile(join(dist, file)).catch(() => null);
  if (!bytes) return answer.writeHead(404).end();
  const left = LEFT[searchParams.get("only")];
  answer.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
  answer.end(left ? bytes.toString().replace("</head>", `<style>${left}</style></head>`) : bytes);
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const work = await mkdtemp(join(tmpdir(), "pictures-"));

/** What `only` leaves of the page as a PNG file. With less motion a scene is there at once. */
async function photograph(lang, only, [width, height], scale = 1) {
  const name = `${only}-${lang}-${width}`;
  const file = join(work, `${name}.png`);
  await run(CHROME, [
    "--headless", "--hide-scrollbars", "--force-prefers-reduced-motion", `--force-device-scale-factor=${scale}`,
    "--use-angle=metal", "--no-first-run", `--user-data-dir=${join(work, name)}`,
    `--window-size=${width},${height}`, "--virtual-time-budget=8000", `--screenshot=${file}`,
    `http://127.0.0.1:${server.address().port}${address(lang, "home")}?only=${only}`,
  ]);
  return file;
}

try {
  for (const lang of ["ko", "en"]) {
    for (const act of ["first", "told", "last"]) {
      for (const [name, picture] of [
        [`${act}-${lang}`, await photograph(lang, act, WIDE)],
        [`${act}-${lang}-narrow`, await photograph(lang, act, NARROW[act], 1.5)],
      ]) await run("cwebp", ["-quiet", "-q", "85", "-m", "6", picture, "-o", join(open, `scenes/${name}.webp`)]);
    }
    // Without the fine noise of the scene, a PNG file is half as large.
    const [share, smooth] = [await photograph(lang, "share", [1200, 630]), join(work, "share.webp")];
    await run("cwebp", ["-quiet", "-q", "90", "-m", "6", share, "-o", smooth]);
    await run("dwebp", ["-quiet", smooth, "-o", join(open, `share-${lang}.png`)]);
  }
} finally {
  server.close();
  await rm(work, { recursive: true, force: true });
}
