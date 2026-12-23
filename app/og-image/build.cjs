// From repo root: NODE_PATH=$(npm root --prefix /tmp/pg-art) node app/og-image/build.cjs
// Install separately: npm install --prefix /tmp/pg-art fontkit@2.0.4 sharp@0.34.5 fflate@0.8.2
const fs = require("node:fs"),
  sharp = require("sharp"),
  { zipSync } = require("fflate");
const font = require("fontkit").openSync("crates/core/fonts/InterVariable.ttf");
const ink = "#072932",
  mint = "#5AF2C2",
  teal = "#007562",
  ice = "#EDFFF9";
const elephant =
  "M4 35Q4 10 30 10H51Q78 10 78 39V63A6 6 0 0 0 90 63V58H100V64A17 17 0 0 1 66 64V55H55V86H36V68H23V86H4Z M54 34a5 5 0 1 0 10 0a5 5 0 1 0-10 0 M14 29a16 7 0 1 0 32 0a16 7 0 1 0-32 0 M14 36Q30 45 46 36V44Q30 54 14 44Z M14 49Q30 59 46 49V56Q30 67 14 56Z";
const mark = (x, y, n, c, stroke = "") =>
  `<path transform="translate(${x} ${y}) scale(${n / 104})" fill="${c}" fill-rule="evenodd" d="${elephant}" ${stroke}/>`;
const svg = (w, h, s) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${s}</svg>`;
const rect = (w, h, c, r = 0) =>
  `<rect width="${w}" height="${h}" rx="${r}" fill="${c}"/>`;
function type(t, x, y, size, c, weight = 740, track = -0.045) {
  const face = font.getVariation({ wght: weight }),
    run = face.layout(t),
    k = size / face.unitsPerEm;
  return run.glyphs
    .map((g, i) => {
      const path = `<path transform="translate(${x} ${y}) scale(${k} ${-k})" fill="${c}" d="${g.path.toSVG()}"/>`;
      x += run.positions[i].xAdvance * k + size * track;
      return path;
    })
    .join("");
}
const logo = (x, y, n, c, fg) =>
  mark(x, y, n, c) +
  type("PGSandbox", x + n * 1.12, y + n * 0.73, n * 0.72, fg);
function clones(x, y, n) {
  return (
    Array.from({ length: 11 }, (_, i) =>
      mark(
        x + (10 - i) * n * 0.052,
        y - (10 - i) * n * 0.037,
        n,
        ink,
        `stroke="${mint}" stroke-width=".48" opacity="${0.22 + 0.075 * i}"`,
      ),
    ).join("") +
    mark(x, y, n, ink).replace(elephant, elephant.split(" M")[0]) +
    mark(x, y, n, mint)
  );
}
const art = {},
  png = (s, w) => sharp(Buffer.from(s)).resize(w).png().toBuffer();
async function build() {
  const write = (path, data) => fs.writeFileSync("app/assets/" + path, data);
  write("logo.svg", svg(104, 104, mark(0, 4, 104, "currentColor")));
  const icon = svg(512, 512, rect(512, 512, ink, 96) + mark(40, 56, 432, mint));
  write("favicon.svg", icon);
  const small = await png(icon, 32);
  const header = Buffer.from([
    0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 22, 0, 0, 0,
  ]);
  header.writeUInt32LE(small.length, 14);
  write("kit/favicon.ico", Buffer.concat([header, small]));
  for (const size of [16, 32, 180, 192, 512])
    write("kit/icon-" + size + ".png", await png(icon, size));
  for (const [name, c, fg] of [
    ["light", teal, ink],
    ["dark", mint, ice],
    ["black", "#000", "#000"],
    ["white", "#fff", "#fff"],
  ]) {
    for (const [kind, w, body] of [
      ["logo", 500, logo(0, 0, 100, c, fg)],
      ["mark", 104, mark(0, 4, 104, c)],
    ]) {
      const s = svg(w, 104, body);
      write("kit/" + kind + "-" + name + ".svg", s);
      write("kit/" + kind + "-" + name + ".png", await png(s, w * 4));
    }
  }
  write(
    "kit/card-mark.png",
    await png(svg(104, 104, mark(0, 4, 104, mint)), 52),
  );
  const square = (w) => rect(w, w, ink);
  art.avatar = svg(1024, 1024, square(1024) + mark(136, 165, 752, mint));
  art.social = svg(
    1200,
    630,
    rect(1200, 630, ink) +
      clones(696, 206, 340) +
      logo(64, 58, 68, mint, ice) +
      type("Fresh Postgres", 64, 305, 86, ice) +
      type("for every test.", 64, 403, 86, mint) +
      type("pgsandbox.dev", 68, 560, 31, ice, 550, -0.02),
  );
  art.square = svg(
    1080,
    1080,
    square(1080) +
      clones(305, 239, 460) +
      type("Fresh Postgres", 95, 835, 118, ice) +
      type("for every test.", 95, 955, 118, mint) +
      logo(75, 47, 63, mint, ice),
  );
  for (const [name, w, h] of [
    ["x-cover", 1500, 500],
    ["linkedin-cover", 1584, 396],
    ["github-cover", 1280, 640],
  ]) {
    const n = Math.min(w * 0.23, h * 0.66);
    art[name] = svg(
      w,
      h,
      rect(w, h, ink) +
        clones(w * 0.715, h * 0.5 - n * 0.35, n) +
        logo(w * 0.19, h * 0.47 - w * 0.055, w * 0.091, mint, ice) +
        type(
          "Disposable Postgres for CI and agents",
          w * 0.2,
          h * 0.47 + w * 0.071,
          w * 0.023,
          ice,
          510,
          -0.02,
        ),
    );
  }
  for (const [name, s] of Object.entries(art))
    write(
      name === "social" ? "og-image.png" : "kit/" + name + ".png",
      await png(s),
    );
  const files = {};
  for (const file of fs
    .readdirSync("app/assets/kit")
    .sort()
    .concat(["../favicon.svg", "../og-image.png"])) {
    if (file === "card-mark.png") continue;
    files[file.split("/").pop()] = new Uint8Array(
      fs.readFileSync("app/assets/kit/" + file),
    );
  }
  files["README.txt"] = Buffer.from(
    "PGSandbox | https://pgsandbox.dev\nFresh Postgres for every test.\nUse logo-light on light backgrounds and logo-dark on dark backgrounds. Keep one eye diameter of clear space. Do not stretch or recolor.\nInk " +
      ink +
      " / Mint " +
      mint +
      " / Teal " +
      teal +
      "\n",
  );
  write(
    "pgsandbox-media.zip",
    zipSync(files, { mtime: new Date("2026-12-17T12:00:00Z") }),
  );
}
build().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
