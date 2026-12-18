// Prerendered /spaceman/changelog page, read directly from ../changelog/*.md at build time.
import { DOWNLOAD_URL, SITE_URL } from "./release.ts";

const BASE = "/spaceman/";
const REPO = "https://github.com/anomalyco/spaceman";

export const CHANGELOG_URL = `${SITE_URL}changelog`;
export const CHANGELOG_TITLE = "Spaceman Changelog — Release Notes for macOS";
export const CHANGELOG_DESCRIPTION =
  "Release history for Spaceman, the MIT-licensed macOS tiling window manager: new features, performance improvements, and reliability fixes for every version.";

export type ChangelogBlock =
  | { kind: "subheading"; text: string }
  | { kind: "paragraph"; text: string }
  | { kind: "list"; items: string[] };

export type ChangelogSection = {
  heading: string;
  blocks: ChangelogBlock[];
};

export type ChangelogEntry = {
  version: string;
  date: string;
  summary: string;
  sections: ChangelogSection[];
};

function compareSemverDesc(a: string, b: string): number {
  const pa = a.split(".").map((n) => Number.parseInt(n, 10) || 0);
  const pb = b.split(".").map((n) => Number.parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const diff = (pb[i] ?? 0) - (pa[i] ?? 0);
    if (diff !== 0) return diff;
  }
  return b.localeCompare(a);
}

function escapeHtml(value: string): string {
  return value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

function renderInline(markdown: string): string {
  // Stash inline `code` and [text](https://...) spans as opaque placeholders first so **bold**
  // can wrap `code` (e.g. **Case-insensitive `bundle_id`:**) without formatting inside code/URLs.
  const tokens: string[] = [];
  const stash = (html: string) => {
    const idx = tokens.push(html) - 1;
    return `\u0000TOK${idx}\u0000`;
  };
  let text = markdown.replace(/`([^`]+)`/g, (_, inner: string) => {
    if (/^#\d+$/.test(inner)) {
      const num = inner.slice(1);
      return stash(`<a class="issue" href="${REPO}/issues/${num}">#${num}</a>`);
    }
    return stash(`<code>${escapeHtml(inner)}</code>`);
  });
  text = text.replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, (_, label: string, href: string) => {
    const renderedLabel = escapeHtml(label);
    return stash(`<a href="${escapeHtml(href)}">${renderedLabel}</a>`);
  });
  text = escapeHtml(text);
  text = text.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  text = text.replace(/(^|[\s(])#(\d+)\b/g, (_, pre: string, num: string) => {
    return `${pre}<a class="issue" href="${REPO}/issues/${num}">#${num}</a>`;
  });
  const expand = (s: string) => s.replace(/\u0000TOK(\d+)\u0000/g, (_, i: string) => tokens[Number(i)] ?? "");
  return expand(expand(text));
}

export function parseChangelogFile(version: string, raw: string): ChangelogEntry {
  const normalized = raw.replace(/\r\n/g, "\n");
  let date = "";
  let summary = "";
  let body = normalized;
  const fm = /^---\n([\s\S]*?)\n---\n?([\s\S]*)$/.exec(normalized);
  if (fm) {
    for (const line of fm[1].split("\n")) {
      const m = /^([a-zA-Z0-9_-]+):\s*(.*)$/.exec(line);
      if (!m) continue;
      const val = m[2].trim().replace(/^["']|["']$/g, "");
      if (m[1] === "date") date = val;
      if (m[1] === "summary") summary = val;
    }
    body = fm[2];
  }

  const sections: ChangelogSection[] = [];
  let current: ChangelogSection | null = null;
  let paragraphLines: string[] = [];
  let listItems: string[] = [];

  const flushParagraph = () => {
    if (!current || paragraphLines.length === 0) return;
    current.blocks.push({ kind: "paragraph", text: paragraphLines.join(" ").trim() });
    paragraphLines = [];
  };
  const flushList = () => {
    if (!current || listItems.length === 0) return;
    current.blocks.push({ kind: "list", items: listItems });
    listItems = [];
  };

  for (const rawLine of body.split("\n")) {
    const line = rawLine.trimEnd();
    const trimmed = line.trim();
    if (/^Icon:\s+\S+/.test(trimmed)) continue;

    if (trimmed.startsWith("## ")) {
      flushParagraph();
      flushList();
      current = { heading: trimmed.slice(3).trim(), blocks: [] };
      sections.push(current);
      continue;
    }
    if (trimmed.startsWith("### ")) {
      if (!current) {
        current = { heading: "Changes", blocks: [] };
        sections.push(current);
      }
      flushParagraph();
      flushList();
      current.blocks.push({ kind: "subheading", text: trimmed.slice(4).trim() });
      continue;
    }
    if (trimmed === "") {
      flushParagraph();
      flushList();
      continue;
    }
    if (/^-\s+/.test(trimmed)) {
      if (!current) {
        current = { heading: "Changes", blocks: [] };
        sections.push(current);
      }
      flushParagraph();
      listItems.push(trimmed.replace(/^-\s+/, "").trim());
      continue;
    }
    if (listItems.length > 0) {
      listItems[listItems.length - 1] += ` ${trimmed}`;
      continue;
    }
    if (!current) {
      current = { heading: "Changes", blocks: [] };
      sections.push(current);
    }
    paragraphLines.push(trimmed);
  }
  flushParagraph();
  flushList();

  return { version, date, summary, sections };
}

export function sortChangelogs(entries: ChangelogEntry[]): ChangelogEntry[] {
  return [...entries].sort((a, b) => compareSemverDesc(a.version, b.version));
}

function formatDate(iso: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (!m) return iso;
  const d = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])));
  return d.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });
}

const STYLE = `
:root { color-scheme: dark; font-family: "InterVariable", ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; font-feature-settings: "cv02", "cv03", "cv04", "cv11"; background: #0a0b0d; color: #f3f4f6; --line: rgba(255, 255, 255, 0.07); --muted: #9a9ca3; --dim: #6b6e76; }
* { box-sizing: border-box; }
body { margin: 0; min-width: 320px; font-size: 15px; line-height: 1.6; -webkit-font-smoothing: antialiased; }
a { color: inherit; text-decoration: underline; text-decoration-color: rgba(255, 255, 255, 0.2); text-underline-offset: 3px; transition: color 150ms ease, text-decoration-color 150ms ease; }
a:hover { color: #fff; text-decoration-color: currentColor; }
a:focus-visible { outline: 2px solid rgba(255, 255, 255, 0.6); outline-offset: 3px; border-radius: 4px; }
code { font: 13px/1.5 "SFMono-Regular", "SF Mono", ui-monospace, Menlo, monospace; color: #d4d6db; background: rgba(255, 255, 255, 0.05); padding: 1px 5px; border-radius: 5px; }
.page { max-width: 820px; margin: 0 auto; padding: 0 20px; }
header { display: flex; align-items: center; justify-content: space-between; height: 68px; }
.brand { display: inline-flex; align-items: center; gap: 10px; font-size: 15px; font-weight: 600; letter-spacing: -0.015em; color: #f5f5f7; text-decoration: none; }
.brand img { width: 28px; height: 28px; border-radius: 23%; box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45), 0 0 0 1px rgba(255, 255, 255, 0.12); }
.nav { display: flex; align-items: center; gap: 22px; font-size: 13px; color: #c4c6cc; }
.nav a { text-decoration: none; }
.pill { display: inline-flex; align-items: center; height: 32px; padding: 0 14px; border-radius: 999px; background: rgba(255, 255, 255, 0.1); box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.1); font-weight: 500; color: #f3f4f6; }
.pill:hover { background: rgba(255, 255, 255, 0.16); }
.hero { padding: 64px 0 40px; border-bottom: 1px solid var(--line); }
.eyebrow { margin: 0 0 14px; font-size: 13px; font-weight: 500; color: var(--dim); letter-spacing: 0.01em; }
h1 { margin: 0; font-size: clamp(36px, 5.5vw, 54px); line-height: 1.02; font-weight: 600; letter-spacing: -0.04em; text-wrap: balance; }
.lede { margin: 18px 0 0; max-width: 38em; font-size: 17px; line-height: 1.5; color: #c4c6cc; text-wrap: pretty; }
.release { padding: 48px 0; border-bottom: 1px solid var(--line); scroll-margin-top: 24px; }
.release__head { display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: 8px 16px; }
.release__head h2 { margin: 0; font-size: 26px; line-height: 1.15; font-weight: 600; letter-spacing: -0.025em; }
.release__head h2 a { text-decoration: none; }
.release__head h2 a:hover { color: #fff; text-decoration: underline; text-decoration-color: rgba(255, 255, 255, 0.25); }
.release__meta { display: inline-flex; align-items: center; gap: 10px; font-size: 13px; color: var(--dim); font-variant-numeric: tabular-nums; }
.badge { display: inline-flex; align-items: center; height: 22px; padding: 0 9px; border-radius: 999px; background: rgba(255, 255, 255, 0.09); color: #e4e6ea; font-size: 11px; font-weight: 500; letter-spacing: 0.01em; }
.release__summary { margin: 14px 0 0; color: #c4c6cc; font-size: 16px; line-height: 1.55; text-wrap: pretty; }
.group { margin-top: 26px; }
.group h3 { margin: 0 0 10px; font-size: 12px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.08em; color: var(--dim); }
.group h4 { margin: 14px 0 4px; font-size: 15px; font-weight: 600; color: #e4e6ea; }
.group p { margin: 0 0 10px; color: #b4b6bc; text-wrap: pretty; }
.group ul { margin: 0; padding: 0; list-style: none; }
.group li { position: relative; padding: 6px 0 6px 18px; color: #b4b6bc; text-wrap: pretty; }
.group li::before { content: ""; position: absolute; top: 16px; left: 2px; width: 6px; height: 1px; background: #55575e; }
.group strong { color: #f3f4f6; font-weight: 500; }
.issue { color: var(--muted); font-variant-numeric: tabular-nums; }
footer { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 12px 24px; padding: 28px 0 56px; font-size: 13px; color: var(--dim); }
footer nav { display: flex; flex-wrap: wrap; gap: 8px 22px; }
footer a { text-decoration: none; }
@media (max-width: 640px) { .hero { padding-top: 44px; } .nav .hide { display: none; } }
`;

export function renderChangelog(entries: ChangelogEntry[]): string {
  const latest = entries[0];
  const latestDate = latest?.date || "2026-12-07";
  const latestVersion = latest?.version || "0.3.11";
  const jsonLd = JSON.stringify({
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "WebPage",
        "@id": CHANGELOG_URL,
        url: CHANGELOG_URL,
        name: CHANGELOG_TITLE,
        description: CHANGELOG_DESCRIPTION,
        dateModified: latestDate,
        inLanguage: "en-US",
      },
      {
        "@type": "BreadcrumbList",
        itemListElement: [
          { "@type": "ListItem", position: 1, name: "Spaceman", item: SITE_URL },
          { "@type": "ListItem", position: 2, name: "Changelog", item: CHANGELOG_URL },
        ],
      },
    ],
  }).replaceAll("</", "<\\/");

  const articles = entries
    .map((entry, idx) => {
      const id = `v${entry.version}`;
      const badge = idx === 0 ? `<span class="badge">Latest</span>` : "";
      const dateHtml = entry.date
        ? `<time datetime="${escapeHtml(entry.date)}">${escapeHtml(formatDate(entry.date))}</time>`
        : "";
      const summaryHtml = entry.summary
        ? `<p class="release__summary">${renderInline(entry.summary)}</p>`
        : "";
      const sectionsHtml = entry.sections
        .map((section) => {
          const blocksHtml = section.blocks
            .map((block) => {
              if (block.kind === "subheading") return `<h4>${renderInline(block.text)}</h4>`;
              if (block.kind === "paragraph") return `<p>${renderInline(block.text)}</p>`;
              const lis = block.items.map((item) => `<li>${renderInline(item)}</li>`).join("\n");
              return `<ul>\n${lis}\n</ul>`;
            })
            .join("\n");
          return `<div class="group">\n<h3>${escapeHtml(section.heading)}</h3>\n${blocksHtml}\n</div>`;
        })
        .join("\n");
      return `<article class="release" id="${escapeHtml(id)}">
  <div class="release__head">
    <h2><a href="#${escapeHtml(id)}">v${escapeHtml(entry.version)}</a></h2>
    <div class="release__meta">${badge}${dateHtml}</div>
  </div>
  ${summaryHtml}
  ${sectionsHtml}
</article>`;
    })
    .join("\n");

  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0, viewport-fit=cover" />
    <title>${escapeHtml(CHANGELOG_TITLE)}</title>
    <meta name="description" content="${escapeHtml(CHANGELOG_DESCRIPTION)}" />
    <meta name="color-scheme" content="dark" />
    <meta name="theme-color" content="#0a0b0d" />
    <link rel="canonical" href="${CHANGELOG_URL}" />
    <link rel="icon" href="${BASE}favicon.ico" sizes="32x32" />
    <link rel="icon" href="${BASE}icon-192.png" sizes="192x192" type="image/png" />
    <link rel="apple-touch-icon" href="${BASE}apple-touch-icon.png" />
    <link rel="manifest" href="${BASE}site.webmanifest" />
    <link rel="alternate" type="text/plain" href="${BASE}llms.txt" title="llms.txt" />
    <meta property="og:type" content="website" />
    <meta property="og:site_name" content="Spaceman" />
    <meta property="og:locale" content="en_US" />
    <meta property="og:url" content="${CHANGELOG_URL}" />
    <meta property="og:title" content="Spaceman Changelog" />
    <meta property="og:description" content="${escapeHtml(CHANGELOG_DESCRIPTION)}" />
    <meta property="og:image" content="${SITE_URL}og-image.png" />
    <meta property="og:image:type" content="image/png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta property="og:image:alt" content="Spaceman, for your windows: windows tiled side by side with Spaceman's workspace bar." />
    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:creator" content="@kitlangton" />
    <meta name="twitter:title" content="Spaceman Changelog" />
    <meta name="twitter:description" content="${escapeHtml(CHANGELOG_DESCRIPTION)}" />
    <meta name="twitter:image" content="${SITE_URL}og-image.png" />
    <meta name="twitter:image:alt" content="Spaceman, for your windows: windows tiled side by side with Spaceman's workspace bar." />
    <script type="application/ld+json">${jsonLd}</script>
    <style>${STYLE}</style>
  </head>
  <body>
    <div class="page">
      <header>
        <a class="brand" href="${BASE}"><img src="${BASE}icon-192.png" alt="" width="28" height="28" />Spaceman</a>
        <nav class="nav" aria-label="Site">
          <a class="hide" href="${REPO}">GitHub</a>
          <a class="pill" href="${DOWNLOAD_URL}">Download v${escapeHtml(latestVersion)}</a>
        </nav>
      </header>
      <main>
        <div class="hero">
          <p class="eyebrow">Release notes · ${entries.length} releases</p>
          <h1>Changelog</h1>
          <p class="lede">Every Spaceman release for Apple silicon Macs, straight from the repository changelog. Installed builds update in-app from the Anomaly release service.</p>
        </div>
${articles}
      </main>
      <footer>
        <span>©2026 <a href="https://anoma.ly">Anomaly</a></span>
        <nav aria-label="Documentation">
          <a href="${BASE}">Home</a>
          <a href="${REPO}">GitHub</a>
          <a href="${BASE}llms-full.txt">Documentation</a>
          <a href="${BASE}llms.txt">llms.txt</a>
        </nav>
      </footer>
    </div>
  </body>
</html>
`;
}
