// The site's search surface: the header that keeps dev.anoma.ly out of the index, the comparison
// pages, the agent files, and the brand mark and favicon on every prerendered route. Run after
// `bun run build` (scripts/check does), since the parity check reads dist/.
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { Glob } from "bun";
import worker from "./src/worker.ts";
import { CHANGELOG_DESCRIPTION, CHANGELOG_TITLE, CHANGELOG_URL, parseChangelogFile, renderChangelog, sortChangelogs } from "./src/changelog.ts";
import { CHECKED, COMPARISONS, comparisonUrl, renderComparison } from "./src/compare.ts";
import { resolveBounceRoute } from "./src/deepLinks.ts";
import { RELEASE_VERSION } from "./src/release.ts";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const dist = new URL("./dist/", import.meta.url).pathname;

type Env = Parameters<typeof worker.fetch>[1];
const page = (body: string, contentType = "text/html; charset=utf-8") =>
  ({ ASSETS: { fetch: () => Promise.resolve(new Response(body, { headers: { "Content-Type": contentType } })) } }) as Env;

const text = (html: string) =>
  html
    .replace(/<\/?(code|a|strong|span)\b[^>]*>/g, "")
    .replace(/<[^>]+>/g, " ")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/\s+/g, " ")
    .trim();

test("dev.anoma.ly and other preview hosts answer noindex on every response", async () => {
  for (const url of ["https://dev.anoma.ly/spaceman/", "https://dev.anoma.ly/spaceman/vs-magnet", "https://spaceman-production-site.example.workers.dev/spaceman/"]) {
    const response = await worker.fetch(new Request(url), page("<!doctype html>"));
    expect([url, response.headers.get("X-Robots-Tag")]).toEqual([url, "noindex, nofollow"]);
  }
  const redirect = await worker.fetch(new Request("https://dev.anoma.ly/spaceman"), page(""));
  expect(redirect.status).toBe(301);
  expect(redirect.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
  const production = await worker.fetch(new Request("https://anoma.ly/spaceman/"), page("<!doctype html>"));
  expect(production.status).toBe(200);
  expect(production.headers.get("X-Robots-Tag")).toBeNull();
});

test("the Worker bundles to one file, since Deploy uploads only worker.ts and dist/", async () => {
  const build = await Bun.build({ entrypoints: [new URL("./src/worker.ts", import.meta.url).pathname], target: "browser", format: "esm" });
  expect(build.success).toBe(true);
  expect(build.outputs).toHaveLength(1);
  expect(await build.outputs[0].text()).not.toMatch(/^\s*import\b|\bfrom\s*["']\.{1,2}\//m);
});

test("bare /spaceman redirects 301 to /spaceman/ preserving query parameters", async () => {
  const response = await worker.fetch(new Request("https://anoma.ly/spaceman?utm_source=test"), page(""));
  expect(response.status).toBe(301);
  expect(response.headers.get("Location")).toBe("https://anoma.ly/spaceman/?utm_source=test");
});

test("comparison and changelog pages are checked on every visit, like the home page", async () => {
  for (const url of ["https://anoma.ly/spaceman/vs-rectangle-pro", "https://anoma.ly/spaceman/changelog"]) {
    const response = await worker.fetch(new Request(url), page("<!doctype html>"));
    expect([url, response.headers.get("Cache-Control")]).toEqual([url, "public, max-age=0, must-revalidate"]);
  }
});

for (const comparison of COMPARISONS) {
  test(`${comparison.slug} is complete, cited and honest`, () => {
    const html = renderComparison(comparison);
    const url = comparisonUrl(comparison);
    expect(url).toBe(`https://anoma.ly/spaceman/${comparison.slug}`);
    expect(html).toContain(`<link rel="canonical" href="${url}" />`);
    expect(html).toContain(`<title>${comparison.title}</title>`);
    expect(html).toContain(`<h1>Spaceman <span class="vs">vs</span> ${comparison.name}</h1>`);
    // the shaded column carries the real mark
    expect(html).toContain('<th scope="col" class="ours"><span class="compare__brand"><img src="/spaceman/mark.svg"');
    expect(html.match(/<td class="ours"/g)).toHaveLength(comparison.rows.length);
    // every claim about the other manager is dated and linked to its source
    expect(html).toContain(`read on ${CHECKED}`);
    for (const [, href] of comparison.sources) expect(html).toContain(`href="${href}"`);
    expect(html).toContain(`<h2>When ${comparison.name} may fit better</h2>`);
    // every row is a difference Spaceman wins; ties and trade-offs go in the fits list
    for (const [label, ours, other] of comparison.rows) {
      expect([label, ours === other]).toEqual([label, false]);
      expect([label, /requirement|^source$|^status$|license/i.test(label)]).toEqual([label, false]);
      expect([label, /not on homebrew|experimental|public preview|or later/i.test(ours)]).toEqual([label, false]);
    }
    expect(comparison.fits.length).toBeGreaterThanOrEqual(3);
    // the install section warns about the Homebrew name collision
    expect(html).toContain("<strong>Watch the Homebrew cask name.</strong>");
    expect(html).toContain("anomalyco/tap/spaceman");
    expect(html).toContain("anomaly.spaceman");
    // no script but the structured data
    expect(html.match(/<script/g)).toHaveLength(1);
  });

  test(`${comparison.slug}'s FAQ is closed <details> that match its FAQPage word for word`, () => {
    const html = renderComparison(comparison);
    expect(html.match(/<details>/g)).toHaveLength(comparison.questions.length);
    expect(html).not.toContain("<details open");
    const ld = html.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)?.[1];
    const graph = (JSON.parse(ld as string) as { "@graph": Array<Record<string, unknown>> })["@graph"];
    expect(graph.map((node) => node["@type"])).toEqual(["WebPage", "SoftwareApplication", "FAQPage", "BreadcrumbList"]);
    expect(graph[0]["dateModified"]).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    const faq = graph[2] as { mainEntity: Array<{ name: string; acceptedAnswer: { text: string } }> };
    const visible = text(html.slice(html.indexOf('<div class="faq">')));
    expect(faq.mainEntity).toHaveLength(comparison.questions.length);
    for (const entry of faq.mainEntity) expect(visible).toContain(`${entry.name} ${entry.acceptedAnswer.text}`);
  });
}

test("the sitemap, llms.txt and llms-full.txt list every comparison page", () => {
  const sitemap = read("./public/sitemap.xml");
  const index = read("./public/llms.txt");
  const full = read("./public/llms-full.txt");
  for (const comparison of COMPARISONS) {
    const url = comparisonUrl(comparison);
    expect(sitemap).toContain(`<loc>${url}</loc>`);
    expect(index).toContain(`(${url})`);
    expect(full).toContain(`(${url})`);
  }
});

test("llms.txt, llms-full.txt, and SKILL.md stay on RELEASE_VERSION", () => {
  for (const file of ["./public/llms.txt", "./public/llms-full.txt", "../skills/spaceman-setup/SKILL.md"]) {
    expect([file, read(file).includes(RELEASE_VERSION)]).toEqual([file, true]);
  }
});

test("bounce routes validate targets, reject malformed percent-encoding, and reject POST", async () => {
  expect(resolveBounceRoute("/settings/general", new URLSearchParams())?.kind).toBe("ok");
  expect(resolveBounceRoute("/open", new URLSearchParams("to=settings/layout"))?.kind).toBe("ok");
  expect(resolveBounceRoute("/settings/%E0%A4%A", new URLSearchParams())?.kind).toBe("invalid");
  expect(resolveBounceRoute("/open", new URLSearchParams("to=../../etc/passwd"))?.kind).toBe("invalid");

  const ok = await worker.fetch(new Request("https://anoma.ly/spaceman/settings/general"), page(""));
  expect(ok.status).toBe(200);
  expect(ok.headers.get("Cache-Control")).toBe("public, max-age=0, must-revalidate");
  const bad = await worker.fetch(new Request("https://anoma.ly/spaceman/open?to=nope/bad"), page(""));
  expect(bad.status).toBe(400);
  expect(bad.headers.get("Cache-Control")).toBe("no-store");
  const post = await worker.fetch(new Request("https://anoma.ly/spaceman/settings/general", { method: "POST" }), page(""));
  expect(post.status).toBe(405);
  expect(post.headers.get("Allow")).toBe("GET, HEAD");
});

test("download route rejects non-GET methods and unknown targets, and serves 302 / sha256", async () => {
  const post = await worker.fetch(new Request("https://anoma.ly/spaceman/download/macos-arm64", { method: "POST" }), page(""));
  expect(post.status).toBe(405);
  const missing = await worker.fetch(new Request("https://anoma.ly/spaceman/download/windows-x64"), page(""));
  expect(missing.status).toBe(404);

  const origFetch = globalThis.fetch;
  globalThis.fetch = (async () =>
    new Response(
      JSON.stringify({ release: { targets: { "macos-arm64": { sha256: "abc123" } } } }),
      { status: 200, headers: { "Content-Type": "application/json" } },
    )) as unknown as typeof fetch;
  try {
    const zip = await worker.fetch(new Request("https://anoma.ly/spaceman/download/macos-arm64"), page(""));
    expect(zip.status).toBe(302);
    expect(zip.headers.get("Location")).toBe("https://anoma.ly/release/spaceman/desktop/stable/macos-arm64");
    const sha = await worker.fetch(new Request("https://anoma.ly/spaceman/download/macos-arm64.sha256"), page(""));
    expect(sha.status).toBe(200);
    expect(await sha.text()).toBe("abc123  Spaceman.zip\n");
  } finally {
    globalThis.fetch = origFetch;
  }
});

test("every install guide warns about the Homebrew cask name collision", () => {
  for (const file of ["./public/llms.txt", "./public/llms-full.txt", "../skills/spaceman-setup/SKILL.md"]) {
    const body = read(file);
    expect([file, body.includes("anomalyco/tap/spaceman"), body.includes("brew install spaceman"), body.includes("dev.jaysce.Spaceman"), body.includes("anomaly.spaceman")]).toEqual([file, true, true, true, true]);
  }
});

// Every prerendered route: the home page, the comparison pages and the deep-link pages.
const routes = existsSync(dist) ? [...new Glob("**/*.html").scanSync(dist)].sort() : [];

test("the build prerendered the home page and every comparison page", () => {
  expect(routes).toContain("index.html");
  for (const comparison of COMPARISONS) expect(routes).toContain(`${comparison.slug}.html`);
});

test("every prerendered route shows the brand mark and the favicon", () => {
  expect(routes.length).toBeGreaterThan(COMPARISONS.length);
  for (const route of routes) {
    const html = readFileSync(dist + route, "utf8");
    const has = (snippet: string) => [route, snippet, html.includes(snippet)];
    expect(has('<link rel="icon" href="/spaceman/favicon.ico" sizes="32x32"')).toEqual([route, '<link rel="icon" href="/spaceman/favicon.ico" sizes="32x32"', true]);
    expect(has('href="/spaceman/icon-192.png"')).toEqual([route, 'href="/spaceman/icon-192.png"', true]);
    expect(has('<link rel="apple-touch-icon" href="/spaceman/apple-touch-icon.png"')).toEqual([route, '<link rel="apple-touch-icon" href="/spaceman/apple-touch-icon.png"', true]);
    // the mark itself, in the page's header
    expect([route, /<img [^>]*src="(\/spaceman\/|https:\/\/anoma\.ly\/spaceman\/)?icon-192\.png"/.test(html)]).toEqual([route, true]);
  }
  for (const file of ["favicon.ico", "icon-192.png", "apple-touch-icon.png", "mark.svg"]) expect(existsSync(dist + file)).toBe(true);
});

test("comparison and changelog pages stay within search & social meta length bounds", () => {
  for (const comparison of COMPARISONS) {
    expect([comparison.slug, "title", comparison.title.length]).toEqual([
      comparison.slug,
      "title",
      Math.min(comparison.title.length, 60),
    ]);
    expect(comparison.description.length).toBeGreaterThanOrEqual(110);
    expect(comparison.description.length).toBeLessThanOrEqual(160);
  }
  expect(CHANGELOG_TITLE.length).toBeLessThanOrEqual(60);
  expect(CHANGELOG_DESCRIPTION.length).toBeGreaterThanOrEqual(110);
  expect(CHANGELOG_DESCRIPTION.length).toBeLessThanOrEqual(160);
});

test("every prerendered page uses base-prefixed URLs (never bare relative links)", () => {
  const home = readFileSync(dist + "index.html", "utf8");
  const footer = home.slice(home.lastIndexOf("<footer"));
  expect(footer).toContain('href="/spaceman/changelog"');
  for (const comparison of COMPARISONS) expect(footer).toContain(`href="/spaceman/${comparison.slug}"`);
  for (const route of routes) {
    const html = readFileSync(dist + route, "utf8");
    const bareRelative = [...html.matchAll(/(?:href|src)="([^"]+)"/g)]
      .map((m) => m[1])
      .filter((u) => !/^(\/|[a-z][a-z0-9+.-]*:|#)/i.test(u));
    expect([route, bareRelative]).toEqual([route, []]);
  }
});

test("the changelog page is prerendered from changelog/*.md and listed in sitemap and agent files", () => {
  const changelogDir = new URL("../changelog/", import.meta.url).pathname;
  const entries = sortChangelogs(
    readdirSync(changelogDir)
      .filter((file) => /^\d+\.\d+\.\d+\.md$/.test(file))
      .map((file) => parseChangelogFile(file.replace(/\.md$/, ""), readFileSync(changelogDir + file, "utf8"))),
  );
  expect(entries.length).toBeGreaterThan(10);
  expect(entries[0].version).toBe(RELEASE_VERSION);
  expect(routes).toContain("changelog.html");
  const html = readFileSync(dist + "changelog.html", "utf8");
  expect(html).toContain(`<link rel="canonical" href="${CHANGELOG_URL}" />`);
  expect(html).toContain(`<title>${CHANGELOG_TITLE}</title>`);
  expect(html).not.toContain("Icon: icons/");
  expect(html).not.toContain("**");
  expect(html).not.toContain("`");
  expect(html).not.toContain("\u0000");
  expect(renderChangelog(entries)).toBe(html);
  for (const entry of entries) expect(html).toContain(`id="v${entry.version}"`);
  const distSitemap = readFileSync(dist + "sitemap.xml", "utf8");
  expect(distSitemap).toContain(`<loc>https://anoma.ly/spaceman/</loc><lastmod>${entries[0].date}</lastmod>`);
  expect(distSitemap).toContain(`<loc>${CHANGELOG_URL}</loc><lastmod>${entries[0].date}</lastmod>`);
  expect(read("./public/sitemap.xml")).toContain(`<loc>${CHANGELOG_URL}</loc>`);
  expect(read("./public/llms.txt")).toContain(`(${CHANGELOG_URL})`);
  expect(read("./public/llms-full.txt")).toContain(`(${CHANGELOG_URL})`);
  const parsed = parseChangelogFile("9.9.9", "---\ndate: 2026-12-07\nsummary: Test\n---\n## Fixes\n- **Bold `code` here:** see [`link`](https://example.com) (#42).\n");
  const sample = renderChangelog([parsed]);
  expect(sample).toContain("<strong>Bold <code>code</code> here:</strong>");
  expect(sample).toContain('<a href="https://example.com"><code>link</code></a>');
  expect(sample).toContain('<a class="issue" href="https://github.com/anomalyco/spaceman/issues/42">#42</a>');
});
