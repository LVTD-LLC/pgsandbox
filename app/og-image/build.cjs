// Generates every brand asset from one mark and one palette: the inline logo,
// favicon, app icons, logos for the media kit, link-preview and social images,
// and the downloadable ZIP.
// From repo root: NODE_PATH=$(npm root --prefix /tmp/pg-art) node app/og-image/build.cjs
// Install separately: npm install --prefix /tmp/pg-art fontkit@2.0.4 sharp@0.34.5 fflate@0.8.2
const fs = require("node:fs"),
  sharp = require("sharp"),
  fontkit = require("fontkit"),
  { zipSync } = require("fflate");
// The same two families the site uses (app/assets/fonts holds their web subsets).
const sans = fontkit.openSync("app/og-image/fonts/SchibstedGrotesk.ttf"),
  mono = fontkit.openSync("app/og-image/fonts/JetBrainsMono.ttf");
// Keep in step with the variables at the top of app/assets/style.css.
const ink = "#0c1512",
  paper = "#fbfbf8",
  mint = "#5af2c2",
  emerald = "#0a7a5e",
  amber = "#f3c04b",
  line = "#24312c",
  fog = "#8fa198",
  snow = "#e9f2ed";
// The mark: a database inside a countdown ring that has started to run down.
// Drawn on a 104 grid; `weight` thickens the ring for very small sizes.
const mark = (x, y, n, c, weight = 10.5) =>
  `<g transform="translate(${x} ${y}) scale(${n / 104})">` +
  `<path d="M52 11A41 41 0 1 1 13.5 38" fill="none" stroke="${c}" stroke-width="${weight}" stroke-linecap="round"/>` +
  `<g fill="${c}"><ellipse cx="52" cy="37" rx="20" ry="8"/>` +
  `<path d="M32 45Q52 54.5 72 45V53.5Q52 63 32 53.5Z"/><path d="M32 58.5Q52 68 72 58.5V67Q52 76.5 32 67Z"/></g></g>`;
const svg = (w, h, s) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${s}</svg>`;
const rect = (w, h, c, r = 0, x = 0, y = 0) =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${c}"/>`;
// Text as outlines, so no viewer needs the fonts. Returns [markup, width].
function set(font, t, x, y, size, c, weight, track) {
  const face = font.getVariation({ wght: weight }),
    run = face.layout(t),
    k = size / face.unitsPerEm,
    start = x;
  const paths = run.glyphs
    .map((g, i) => {
      const path = `<path transform="translate(${x} ${y}) scale(${k} ${-k})" fill="${c}" d="${g.path.toSVG()}"/>`;
      x += run.positions[i].xAdvance * k + size * track;
      return path;
    })
    .join("");
  return [paths, x - start];
}
const type = (t, x, y, size, c, weight = 800, track = -0.035) =>
  set(sans, t, x, y, size, c, weight, track)[0];
const code = (t, x, y, size, c, weight = 500) =>
  set(mono, t, x, y, size, c, weight, 0)[0];
// Mark and wordmark on one baseline. Returns [markup, width].
function logo(x, y, n, c, fg) {
  const [word, width] = set(sans, "PGSandbox", x + n * 1.2, y + n * 0.715, n * 0.62, fg, 750, -0.03);
  return [mark(x, y, n, c) + word, n * 1.2 + width];
}
// The lifetime bar: the one recurring signal that something will expire.
const lifetime = (x, y, w, h, part) =>
  rect(w, h, line, h / 2, x, y) + rect(w * part, h, amber, h / 2, x, y);
const art = {},
  png = (s, w) => sharp(Buffer.from(s)).resize(w).png().toBuffer();
async function build() {
  const write = (path, data) => fs.writeFileSync("app/assets/" + path, data);
  write("logo.svg", svg(104, 104, mark(0, 0, 104, "currentColor")));
  const icon = (weight) => svg(512, 512, rect(512, 512, ink, 112) + mark(72, 72, 368, mint, weight));
  write("favicon.svg", icon(11.5));
  // Small rasters get a heavier ring so it survives at 16 and 32 pixels.
  const small = await png(icon(14), 32);
  const header = Buffer.from([0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 22, 0, 0, 0]);
  header.writeUInt32LE(small.length, 14);
  write("kit/favicon.ico", Buffer.concat([header, small]));
  for (const size of [16, 32, 180, 192, 512])
    write("kit/icon-" + size + ".png", await png(icon(size <= 32 ? 14 : 11.5), size));
  for (const [name, c, fg] of [
    ["light", emerald, ink],
    ["dark", mint, snow],
    ["black", "#000", "#000"],
    ["white", "#fff", "#fff"],
  ]) {
    const [full, width] = logo(0, 0, 104, c, fg);
    for (const [kind, w, body] of [
      ["logo", Math.ceil(width) + 4, full],
      ["mark", 104, mark(0, 0, 104, c)],
    ]) {
      const s = svg(w, 104, body);
      write("kit/" + kind + "-" + name + ".svg", s);
      write("kit/" + kind + "-" + name + ".png", await png(s, w * 4));
    }
  }
  // The mark the generated per-page cards place in their corner (src/og.rs).
  write("kit/card-mark.png", await png(svg(104, 104, mark(0, 0, 104, mint)), 52));
  art.avatar = svg(1024, 1024, rect(1024, 1024, ink) + mark(172, 172, 680, mint));
  art.social = svg(
    1200,
    630,
    rect(1200, 630, ink) +
      mark(812, 150, 330, mint) +
      logo(64, 56, 58, mint, snow)[0] +
      type("A throwaway Postgres", 64, 290, 72, snow) +
      type("for every test run.", 64, 374, 72, mint) +
      lifetime(64, 438, 520, 10, 0.62) +
      code("for CI and coding agents", 64, 492, 23, fog) +
      code("pgsandbox.dev", 64, 572, 26, snow),
  );
  art.square = svg(
    1080,
    1080,
    rect(1080, 1080, ink) +
      logo(80, 72, 62, mint, snow)[0] +
      mark(330, 230, 420, mint) +
      type("A throwaway Postgres", 80, 808, 92, snow) +
      type("for every test run.", 80, 910, 92, mint) +
      lifetime(80, 962, 560, 10, 0.62) +
      code("pgsandbox.dev", 80, 1022, 26, fog),
  );
  for (const [name, w, h] of [
    ["x-cover", 1500, 500],
    ["linkedin-cover", 1584, 396],
    ["github-cover", 1280, 640],
  ]) {
    const n = h * 0.62,
      size = w * 0.058,
      left = w * 0.14,
      top = h * 0.5 - size * 0.95;
    art[name] = svg(
      w,
      h,
      rect(w, h, ink) +
        mark(w * 0.86 - n, h * 0.5 - n * 0.5, n, mint) +
        logo(left, top, size, mint, snow)[0] +
        type("Throwaway Postgres for CI and coding agents", left, top + size * 1.75, w * 0.021, snow, 560, -0.02) +
        lifetime(left, top + size * 2.2, w * 0.3, Math.max(6, h * 0.014), 0.62),
    );
  }
  for (const [name, s] of Object.entries(art))
    write(name === "social" ? "og-image.png" : "kit/" + name + ".png", await png(s));
  const files = {};
  for (const file of fs.readdirSync("app/assets/kit").sort().concat(["../favicon.svg", "../og-image.png"])) {
    if (file === "card-mark.png") continue;
    files[file.split("/").pop()] = new Uint8Array(fs.readFileSync("app/assets/kit/" + file));
  }
  files["README.txt"] = Buffer.from(
    "PGSandbox | https://pgsandbox.dev\n" +
      "Throwaway Postgres databases for CI and coding agents.\n\n" +
      "The mark is a database inside a countdown ring: every database deletes itself.\n" +
      "Use logo-light on light backgrounds and logo-dark on dark backgrounds.\n" +
      "Keep clear space equal to the thickness of the ring on every side.\n" +
      "Do not stretch, rotate, recolor or close the ring.\n\n" +
      `Ink ${ink} / Paper ${paper} / Mint ${mint} / Emerald ${emerald} / Amber ${amber}\n` +
      "Type: Schibsted Grotesk (headings and text), JetBrains Mono (code and labels). Both SIL Open Font License.\n" +
      "Contact: rasul@pgsandbox.dev\n",
  );
  write("pgsandbox-media.zip", zipSync(files, { mtime: new Date("2026-12-23T12:00:00Z") }));
}
build().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
