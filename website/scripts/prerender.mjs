import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import vm from "node:vm";
import { render } from "../dist-ssr/prerender.js";
import { parseChangelogFile, renderChangelog, sortChangelogs } from "../src/changelog.ts";
import { COMPARISONS, renderComparison } from "../src/compare.ts";
import { PRERENDER_TARGETS, parseTargetString, renderBounceHtml } from "../src/deepLinks.ts";

const root = resolve(import.meta.dirname, "..");
const indexPath = join(root, "dist", "index.html");
let html = readFileSync(indexPath, "utf8");
const marker = '<div id="root"></div>';

if (!html.includes(marker)) {
  throw new Error(`dist/index.html is missing ${marker}`);
}

// the one small stylesheet goes inline, so the first paint needs only the page
const sheet = /<link rel="stylesheet"[^>]*href="[^"]*assets\/([^"]+\.css)"[^>]*>/;
const css = sheet.exec(html);
if (!css) throw new Error("dist/index.html has no stylesheet to inline");
const style = readFileSync(join(root, "dist", "assets", css[1]), "utf8").replaceAll("</style", "<\\/style");
html = html.replace(css[0], () => `<style>${style}</style>`);

writeFileSync(indexPath, html.replace(marker, () => `<div id="root">${render()}</div>`));

function assertValidInlineScript(html, label) {
  const match = /<script>([\s\S]*?)<\/script>/.exec(html);
  if (!match) throw new Error(`missing inline script in bounce page: ${label}`);
  new vm.Script(match[1], { filename: `bounce:${label}` });
}

// Emit static dark-mode deep-link bounce pages (/open/, /labs/<slug>, /features/<slug>, /settings/<pane>).
const defaultTarget = parseTargetString("settings");
if (!defaultTarget) throw new Error("failed to build default settings bounce target");
const openDir = join(root, "dist", "open");
mkdirSync(openDir, { recursive: true });
const openHtml = renderBounceHtml(defaultTarget, { allowQueryOverride: true });
assertValidInlineScript(openHtml, "/open/");
writeFileSync(join(openDir, "index.html"), openHtml);
for (const route of PRERENDER_TARGETS) {
  const target = parseTargetString(route.slice(1));
  if (!target) throw new Error(`invalid prerender deep-link route: ${route}`);
  const dir = join(root, "dist", ...route.slice(1).split("/"));
  mkdirSync(dir, { recursive: true });
  const pageHtml = renderBounceHtml(target);
  assertValidInlineScript(pageHtml, route);
  writeFileSync(join(dir, "index.html"), pageHtml);
}

// The comparison pages, served at /spaceman/<slug> from <slug>.html.
for (const comparison of COMPARISONS) {
  writeFileSync(join(root, "dist", `${comparison.slug}.html`), renderComparison(comparison));
}

// The changelog page, generated from ../changelog/*.md and served at /spaceman/changelog.
const changelogDir = join(root, "..", "changelog");
const changelogs = sortChangelogs(
  readdirSync(changelogDir)
    .filter((file) => /^\d+\.\d+\.\d+\.md$/.test(file))
    .map((file) => parseChangelogFile(file.replace(/\.md$/, ""), readFileSync(join(changelogDir, file), "utf8"))),
);
writeFileSync(join(root, "dist", "changelog.html"), renderChangelog(changelogs));
const latestDate = changelogs[0]?.date;
if (latestDate) {
  const smPath = join(root, "dist", "sitemap.xml");
  const stamp = (xml, loc) => {
    const escaped = loc.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    return xml.replace(
      new RegExp(`<url><loc>${escaped}</loc>(?:<lastmod>[^<]*</lastmod>)?</url>`),
      `<url><loc>${loc}</loc><lastmod>${latestDate}</lastmod></url>`,
    );
  };
  let sm = readFileSync(smPath, "utf8");
  sm = stamp(sm, "https://anoma.ly/spaceman/");
  sm = stamp(sm, "https://anoma.ly/spaceman/changelog");
  writeFileSync(smPath, sm);
}

rmSync(join(root, "dist-ssr"), { recursive: true, force: true });
