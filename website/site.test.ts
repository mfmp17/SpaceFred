// The site's search surface: the header that keeps dev.anoma.ly out of the index, the comparison
// pages, the agent files, and the brand mark and favicon on every prerendered route. Run after
// `bun run build` (scripts/check does), since the parity check reads dist/.
import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { Glob } from "bun";
import worker from "./src/worker.ts";
import { CHECKED, COMPARISONS, comparisonUrl, renderComparison } from "./src/compare.ts";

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

test("comparison pages are checked on every visit, like the home page", async () => {
  const response = await worker.fetch(new Request("https://anoma.ly/spaceman/vs-rectangle-pro"), page("<!doctype html>"));
  expect(response.headers.get("Cache-Control")).toBe("public, max-age=0, must-revalidate");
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
    expect(html).toContain("<strong>Spaceman isn't on Homebrew.</strong>");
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

test("every install guide says Spaceman isn't on Homebrew", () => {
  for (const file of ["./public/llms.txt", "./public/llms-full.txt", "../skills/spaceman-setup/SKILL.md"]) {
    const body = read(file);
    expect([file, body.includes("brew install spaceman"), body.includes("dev.jaysce.Spaceman"), body.includes("anomaly.spaceman")]).toEqual([file, true, true, true]);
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

test("the home page's footer links every comparison page", () => {
  const home = readFileSync(dist + "index.html", "utf8");
  const footer = home.slice(home.lastIndexOf("<footer"));
  for (const comparison of COMPARISONS) expect(footer).toContain(`href="${comparison.slug}"`);
});
