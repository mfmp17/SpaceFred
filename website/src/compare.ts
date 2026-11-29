// The comparison pages: /spaceman/vs-rectangle-pro, /spaceman/vs-magnet and /spaceman/vs-moom.
// Spaceman's side is checked against README.md and docs/; the other manager's side against its own
// public pages, which each page links under the table, read on CHECKED. Each competitor here is a
// paid, closed-source app, so the table never pits Spaceman against a fellow free open-source
// maintainer. Keep to what those pages say, and update the date with the facts.
// scripts/prerender.mjs writes the pages at build.
import { DOWNLOAD_URL, INSTALL, SITE_URL } from "./release.ts";

export const CHECKED = "November 28, 2026";
const CHECKED_ISO = "2026-11-28";

// Pages and their assets are served under /spaceman/ (worker.ts).
const BASE = "/spaceman/";
const REPO = "https://github.com/anomalyco/spaceman";

export type Question = { question: string; answer: string };

export type Comparison = {
  id: string;
  // The other manager's name.
  name: string;
  slug: string;
  title: string;
  description: string;
  lede: string;
  // Label, Spaceman, the other manager. Cells may carry inline HTML. Every row is a difference where
  // Spaceman stands out: no ties, and no row Spaceman loses. Trade-offs belong in `fits`.
  rows: [label: string, spaceman: string, other: string][];
  // Only in Spaceman, said without claiming the other manager lacks it.
  also: string;
  // When the other manager may be the better choice.
  fits: string[];
  // How to turn the other manager off before opening Spaceman: a command, or a step in words.
  off: { command: string } | { step: string };
  questions: Question[];
  sources: [label: string, url: string][];
};

const HOMEBREW_ANSWER =
  "No. Download it from anoma.ly/spaceman or run the curl command on this page. <code>brew install spaceman</code> installs a different app with the same name, Jaysce's Spaceman, which shows your Spaces in the menu bar and installs to the same <code>/Applications/Spaceman.app</code>.";

const SPACEMAN_TILING = "Opening a window tiles it into the focused workspace's split tree, and closing one reflows the rest";
const SPACEMAN_TREE = "One nested split tree per workspace that you move, nest, drag or resize, and it stays that way";
const SPACEMAN_WORKSPACES = "Ten numbered plus named A–Z workspaces of its own, switched with a keystroke and no macOS Spaces slide";
const SPACEMAN_HUD = "A non-activating Workspace HUD on each display, as numbers and app icons or live layout previews";
const SPACEMAN_RECALL = "Remembers each app's windows by bundle ID and puts them back after a reboot; layouts persist across restarts";
const SPACEMAN_FREE = "Free, open source under the MIT license";

export const RECTANGLE_PRO: Comparison = {
  id: "rectangle-pro",
  name: "Rectangle Pro",
  slug: "vs-rectangle-pro",
  title: "Spaceman vs Rectangle Pro: automatic tiling against paid window snapping",
  description:
    "Rectangle Pro is a $9.99 closed-source Mac window snapper; Spaceman is a free, MIT-licensed tiling window manager. Compare automatic workspaces, nested split layouts, the Workspace HUD and what comes back after a reboot.",
  lede: "Both arrange windows on macOS. Rectangle Pro snaps a window to a size and position you choose; Spaceman tiles windows into nested workspaces that keep their layout and come back after a reboot. Rectangle Pro is $9.99 and closed source; Spaceman is free and MIT-licensed.",
  rows: [
    ["How windows move", SPACEMAN_TILING, "You throw, snap or drag each window to one of 16 sizes and positions"],
    ["Layout", SPACEMAN_TREE, "Windows keep the sizes you gave them; nothing reflows when one closes"],
    ["Workspaces", SPACEMAN_WORKSPACES, "macOS Spaces, plus saved arrangements you restore yourself"],
    ["After a reboot", SPACEMAN_RECALL, "You restore a saved workspace layout by hand, or when a display connects"],
    ["Where you are", SPACEMAN_HUD, "A snap panel and menu bar menu for the window in front of you"],
    ["Cost", SPACEMAN_FREE, "$9.99 one-time for a closed-source app, after a 10-day trial"],
  ],
  also:
    "Spaceman keeps each workspace's nested layout, tile order and weights across its own restarts, and remembers each app's windows by bundle ID through a reboot. It parks hidden windows only after saving their frames, so pause, quit and updates always put them back, and <code>spaceman doctor</code> summarizes what happened on your Mac without sending anything anywhere.",
  fits: [
    "You want manual, mouse-driven snapping — a throw, a drag to an edge or a modifier — rather than automatic tiling.",
    "You're on an Intel Mac, or on macOS 13.5 (the oldest release Rectangle Pro supports). Spaceman needs Apple silicon and macOS 14.",
    "You want your shortcuts and settings synced through iCloud across Macs.",
    "You already use free Rectangle and want its Pro extras without changing how windows move.",
  ],
  off: { step: "quit Rectangle Pro from its menu bar icon" },
  questions: [
    {
      question: "Is Spaceman a free alternative to Rectangle Pro?",
      answer:
        "Yes. Spaceman is free and open source under the MIT license. It needs only the Accessibility permission, with System Integrity Protection left on.",
    },
    {
      question: "Does Spaceman snap windows to halves and quarters like Rectangle Pro?",
      answer:
        "Not by hand. Spaceman tiles every window automatically: opening a window adds it to the focused workspace's split tree, and you shape that tree with moves, nests, drags and resizes rather than fixed snap targets.",
    },
    {
      question: "Does Spaceman remember my layout after a reboot?",
      answer:
        "Yes. Each workspace's nested layout, tile order and weights are saved as they change. After a reboot, Spaceman remembers each app's windows by bundle ID and puts them back on its workspace, without a saved layout to restore.",
    },
    { question: "Is Spaceman on Homebrew?", answer: HOMEBREW_ANSWER },
  ],
  sources: [
    ["Rectangle Pro", "https://rectangleapp.com/pro"],
    ["Purchase and activation", "https://rectangleapp.com/pro/docs/purchase-activation/"],
    ["Rectangle comparison", "https://www.rectangleapp.com/comparison"],
  ],
};

export const MAGNET: Comparison = {
  id: "magnet",
  name: "Magnet",
  slug: "vs-magnet",
  title: "Spaceman vs Magnet: automatic tiling or paid window snapping",
  description:
    "Magnet is a $4.99 closed-source Mac window snapper on the App Store; Spaceman is a free, MIT-licensed tiling window manager. Compare automatic workspaces, nested splits, the Workspace HUD and multi-display workspace pinning.",
  lede: "Both arrange windows on macOS. Magnet snaps the window you drag to halves, quarters and thirds; Spaceman tiles windows automatically into nested workspaces, one set per display, and keeps their layout. Magnet is $4.99 and closed source; Spaceman is free and MIT-licensed.",
  rows: [
    ["How windows move", SPACEMAN_TILING, "Drag a window to an edge or press a shortcut to snap halves, quarters or thirds"],
    ["Layout", SPACEMAN_TREE, "Preset zones and custom commands; each window stays independent"],
    ["Workspaces", SPACEMAN_WORKSPACES + ", each pinned to a display", "macOS Spaces. Its FAQ says it cannot arrange windows across different Spaces"],
    ["Displays", "Each workspace belongs to a display and falls back to the main one when that display disconnects", "Snaps on the display the window is already on; supports up to six external displays"],
    ["Where you are", SPACEMAN_HUD, "A menu bar icon and configurable trigger areas"],
    ["Cost", SPACEMAN_FREE, "$4.99 on the Mac App Store for a closed-source app"],
  ],
  also:
    "Spaceman keeps each workspace's nested layout, tile order and weights across its own restarts, and remembers each app's windows by bundle ID through a reboot. Switching native tabs, in Ghostty for one, keeps the window's tile and place. It parks hidden windows only after saving their frames, so pause, quit and updates always put them back.",
  fits: [
    "You want manual snapping from the Mac App Store with one $4.99 purchase.",
    "You're on an Intel Mac or a macOS older than 14. Spaceman needs Apple silicon and macOS 14.",
    "You want to keep macOS Spaces and Mission Control as they are.",
    "You want one fixed set of snap zones across up to six external displays.",
  ],
  off: { step: "quit Magnet from its menu bar icon" },
  questions: [
    {
      question: "Is Spaceman a free alternative to Magnet?",
      answer:
        "Yes. Spaceman is free and open source under the MIT license. It needs only the Accessibility permission, with System Integrity Protection left on.",
    },
    {
      question: "Does Spaceman have Magnet's halves, quarters and thirds?",
      answer:
        "Not as snap targets. Spaceman tiles every window automatically: opening a window adds it to the focused workspace's split tree, and you nest, drag and resize tiles instead of sending a window to a preset zone.",
    },
    {
      question: "Can Spaceman pin workspaces to displays like Magnet supports multiple monitors?",
      answer:
        "Yes. Each workspace can be assigned to <code>main</code>, <code>secondary</code>, a display UUID or an exact display name, and falls back to the main display when that display disconnects. Magnet snaps windows on the display they are already on.",
    },
    { question: "Is Spaceman on Homebrew?", answer: HOMEBREW_ANSWER },
  ],
  sources: [
    ["Magnet", "https://magnet.crowdcafe.com"],
    ["Magnet FAQ", "https://magnet.crowdcafe.com/faq.html"],
    ["Mac App Store", "https://apps.apple.com/us/app/magnet/id441258766"],
  ],
};

export const MOOM: Comparison = {
  id: "moom",
  name: "Moom",
  slug: "vs-moom",
  title: "Spaceman vs Moom: persistent tiling against saved window layouts",
  description:
    "Moom is a $15 closed-source Mac window manager built on saved layouts and a grid; Spaceman is a free, MIT-licensed tiling window manager. Compare automatic workspaces, a live Workspace HUD, persistent tiling trees and the spaceman doctor CLI.",
  lede: "Both arrange windows on macOS. Moom moves and zooms the window in front of you from a grid, a saved layout or a pop-up palette; Spaceman tiles windows into nested workspaces that keep their layout and restore themselves. Moom is $15 and closed source; Spaceman is free and MIT-licensed.",
  rows: [
    ["How windows move", SPACEMAN_TILING, "Hover the green button or press a shortcut to move and zoom the window in front of you"],
    ["Layout", SPACEMAN_TREE, "Saved layouts and an on-screen grid you apply to windows by hand"],
    ["Workspaces", SPACEMAN_WORKSPACES, "macOS Spaces; Moom moves and resizes windows without a workspace system of its own"],
    ["After a reboot", SPACEMAN_RECALL, "You activate a saved layout to put its windows back"],
    ["Where you are", SPACEMAN_HUD, "A pop-up palette over the window's green button and a menu bar menu"],
    ["Cost", SPACEMAN_FREE, "$15 one-time for a closed-source app, with at least a year of updates"],
  ],
  also:
    "Spaceman keeps each workspace's nested layout, tile order and weights across its own restarts, and remembers each app's windows by bundle ID through a reboot. <code>spaceman doctor</code> summarizes a local journal of arrangements, restores and anomalies, and <code>spaceman ctl</code> drives workspaces from a script. Moom's actions, grids and layouts stay in its app.",
  fits: [
    "You want a mouse-first grid, saved layouts and chained actions rather than automatic tiling.",
    "You're on an Intel Mac, or on macOS 10.13 (the oldest release Moom supports). Spaceman needs Apple silicon and macOS 14.",
    "You want to share custom actions between Macs with import and export.",
    "You want a $15 license that is valid forever, with at least a year of updates.",
  ],
  off: { step: "quit Moom from its menu bar icon or Dock icon" },
  questions: [
    {
      question: "Is Spaceman a free alternative to Moom?",
      answer:
        "Yes. Spaceman is free and open source under the MIT license. It needs only the Accessibility permission, with System Integrity Protection left on.",
    },
    {
      question: "Does Spaceman save layouts like Moom?",
      answer:
        "Yes, but automatically. Each workspace's nested layout, tile order and weights are saved as they change and come back when Spaceman restarts. After a reboot, Spaceman remembers each app's windows by bundle ID and puts them back; Moom restores a layout when you activate it.",
    },
    {
      question: "Does Spaceman have Moom's grid and saved snapshots?",
      answer:
        "Not in the same way. Spaceman keeps one nested split tree per workspace: <code>⌥/</code> flips the split, <code>⌥⇧H</code> <code>J</code> <code>K</code> <code>L</code> move and nest tiles, and <code>⌥⇧F</code> fills the screen with the focused window. Moom's grid and saved layouts place windows by hand.",
    },
    { question: "Is Spaceman on Homebrew?", answer: HOMEBREW_ANSWER },
  ],
  sources: [
    ["Moom", "https://manytricks.com/moom/"],
  ],
};

export const COMPARISONS = [RECTANGLE_PRO, MAGNET, MOOM];

export const comparisonUrl = (comparison: Comparison) => `${SITE_URL}${comparison.slug}`;

function escapeHtml(value: string): string {
  return value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

const plain = (html: string) =>
  html
    .replace(/<[^>]+>/g, "")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");

// The FAQPage carries the visible questions word for word (site.test.ts).
function faqPage(url: string, list: Question[]) {
  return {
    "@type": "FAQPage",
    "@id": `${url}#faq`,
    mainEntity: list.map((entry) => ({
      "@type": "Question",
      name: entry.question,
      acceptedAnswer: { "@type": "Answer", text: plain(entry.answer) },
    })),
  };
}

const STYLE = `
:root { color-scheme: dark; font-family: "InterVariable", ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; font-feature-settings: "cv02", "cv03", "cv04", "cv11"; background: #0a0b0d; color: #f3f4f6; --line: rgba(255, 255, 255, 0.07); --muted: #9a9ca3; --dim: #6b6e76; }
* { box-sizing: border-box; }
body { margin: 0; min-width: 320px; font-size: 15px; line-height: 1.6; -webkit-font-smoothing: antialiased; }
a { color: inherit; text-decoration: underline; text-decoration-color: rgba(255, 255, 255, 0.2); text-underline-offset: 3px; transition: color 150ms ease, text-decoration-color 150ms ease; }
a:hover { color: #fff; text-decoration-color: currentColor; }
a:focus-visible, summary:focus-visible { outline: 2px solid rgba(255, 255, 255, 0.6); outline-offset: 3px; border-radius: 4px; }
code { font: 13px/1.5 "SFMono-Regular", "SF Mono", ui-monospace, Menlo, monospace; color: #d4d6db; }
.page { max-width: 880px; margin: 0 auto; padding: 0 20px; }
header { display: flex; align-items: center; justify-content: space-between; height: 68px; }
.brand { display: inline-flex; align-items: center; gap: 10px; font-size: 15px; font-weight: 600; letter-spacing: -0.015em; color: #f5f5f7; text-decoration: none; }
.brand img { width: 28px; height: 28px; border-radius: 23%; box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45), 0 0 0 1px rgba(255, 255, 255, 0.12); }
.nav { display: flex; align-items: center; gap: 22px; font-size: 13px; color: #c4c6cc; }
.nav a { text-decoration: none; }
.pill { display: inline-flex; align-items: center; height: 32px; padding: 0 14px; border-radius: 999px; background: rgba(255, 255, 255, 0.1); box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.1); font-weight: 500; color: #f3f4f6; }
.pill:hover { background: rgba(255, 255, 255, 0.16); }
.hero { padding: 72px 0 8px; }
.eyebrow { margin: 0 0 14px; font-size: 13px; font-weight: 500; color: var(--dim); letter-spacing: 0.01em; }
h1 { margin: 0; font-size: clamp(38px, 6vw, 60px); line-height: 1; font-weight: 600; letter-spacing: -0.04em; text-wrap: balance; }
h1 .vs { color: #55575e; font-weight: 500; }
.lede { margin: 20px 0 0; max-width: 36em; font-size: 18px; line-height: 1.5; color: #c4c6cc; text-wrap: pretty; }
.actions { display: flex; flex-wrap: wrap; align-items: center; gap: 12px; margin-top: 32px; }
.button { display: inline-flex; align-items: center; justify-content: center; gap: 8px; height: 44px; padding: 0 22px; border-radius: 999px; font-size: 15px; font-weight: 500; letter-spacing: -0.01em; text-decoration: none; white-space: nowrap; transition: background-color 150ms ease, transform 150ms ease; }
.button:active { transform: scale(0.98); }
.button--primary { background: #f3f4f6; color: #0d0e11; box-shadow: 0 1px 1px rgba(0, 0, 0, 0.35), 0 10px 24px -10px rgba(255, 255, 255, 0.25); }
.button--primary:hover { background: #fff; color: #0d0e11; }
.button--secondary { background: rgba(255, 255, 255, 0.1); color: #f3f4f6; box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.12); }
.button--secondary:hover { background: rgba(255, 255, 255, 0.16); }
.button svg { width: 14px; height: 14px; }
.small { margin: 12px 0 0; font-size: 13px; color: var(--muted); }
h2 { margin: 72px 0 0; font-size: 22px; line-height: 1.2; font-weight: 600; letter-spacing: -0.02em; }
.text { margin: 14px 0 0; max-width: 40em; color: #b4b6bc; text-wrap: pretty; }
.note { margin: 16px 0 0; max-width: 46em; font-size: 13px; color: var(--dim); text-wrap: pretty; }
.compare { width: 100%; margin: 24px 0 0; border-collapse: separate; border-spacing: 0; table-layout: fixed; }
.compare col.label { width: 9.5rem; }
.compare th, .compare td { padding: 14px 18px 14px 0; border-top: 1px solid var(--line); font-size: 15px; line-height: 1.5; text-align: left; vertical-align: top; text-wrap: pretty; }
.compare tbody tr:last-child > * { border-bottom: 1px solid var(--line); }
.compare td:last-child, .compare thead th:last-child { padding-left: 18px; padding-right: 0; }
.compare thead th { padding-top: 12px; padding-bottom: 12px; border-top: 0; font-size: 13px; font-weight: 500; color: var(--muted); }
.compare tbody th { font-weight: 500; color: #f3f4f6; }
.compare td { color: var(--muted); }
.compare .ours { padding-left: 18px; background: rgba(255, 255, 255, 0.035); color: #e4e6ea; }
.compare thead .ours { border-radius: 12px 12px 0 0; color: #f3f4f6; }
.compare__brand { display: inline-flex; align-items: center; gap: 8px; font-weight: 600; }
.compare__brand img { width: 18px; height: 18px; border-radius: 23%; box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.12); }
.compare code { overflow-wrap: anywhere; }
.points { margin: 18px 0 0; padding: 0; list-style: none; border-bottom: 1px solid var(--line); }
.points li { position: relative; padding: 13px 0 13px 22px; border-top: 1px solid var(--line); color: #b4b6bc; text-wrap: pretty; }
.points li::before { content: ""; position: absolute; top: 25px; left: 2px; width: 8px; height: 1px; background: #55575e; }
.install { margin: 20px 0 0; overflow: hidden; border-radius: 16px; background: rgba(0, 0, 0, 0.4); box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.08); }
.install pre { margin: 0; overflow-x: auto; padding: 16px 20px; }
.install code { white-space: pre; line-height: 1.7; }
.install .dim { color: var(--dim); }
.warning { display: flex; gap: 12px; margin: 16px 0 0; max-width: 46em; padding: 14px 16px; border-radius: 14px; background: rgba(233, 185, 63, 0.06); box-shadow: inset 0 0 0 1px rgba(233, 185, 63, 0.18); color: #c4c6cc; font-size: 14px; text-wrap: pretty; }
.warning strong { color: #f3f4f6; font-weight: 600; }
.faq { margin: 18px 0 0; border-bottom: 1px solid var(--line); }
.faq details { border-top: 1px solid var(--line); }
.faq summary { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 15px 0; cursor: pointer; list-style: none; font-weight: 500; color: #f3f4f6; }
.faq summary::-webkit-details-marker { display: none; }
.faq summary::after { content: "+"; flex: none; color: var(--dim); font-size: 18px; font-weight: 400; line-height: 1; transition: transform 150ms ease; }
.faq details[open] summary::after { transform: rotate(45deg); }
.faq details p { margin: 0 0 16px; max-width: 40em; color: #b4b6bc; text-wrap: pretty; }
.more { margin: 72px 0 0; font-size: 14px; color: var(--muted); }
.more a { text-decoration: none; }
.more span { color: #3d3f45; }
footer { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 12px 24px; margin-top: 40px; padding: 28px 0 56px; border-top: 1px solid var(--line); font-size: 13px; color: var(--dim); }
footer nav { display: flex; flex-wrap: wrap; gap: 8px 22px; }
footer a { text-decoration: none; }
@media (max-width: 640px) {
  .hero { padding-top: 48px; }
  .nav .hide { display: none; }
  .compare, .compare tbody, .compare tr, .compare th, .compare td { display: block; width: auto; }
  .compare colgroup, .compare thead { display: none; }
  .compare { border-bottom: 1px solid var(--line); }
  .compare tr { padding: 14px 0; border-top: 1px solid var(--line); }
  .compare tbody th, .compare td { padding: 0; border: 0; }
  .compare tbody tr:last-child > * { border-bottom: 0; }
  .compare tbody th { margin: 0 0 6px; }
  .compare td { display: grid; grid-template-columns: 6.5rem minmax(0, 1fr); gap: 12px; padding: 3px 0; }
  .compare .ours, .compare td:last-child { padding: 3px 0; background: none; }
  .compare td::before { content: attr(data-label); font-size: 13px; line-height: 1.75; color: var(--dim); }
  .compare .ours::before { color: #c4c6cc; }
}
@media (prefers-reduced-motion: reduce) { * { transition: none !important; } }
`;

const DOWNLOAD_GLYPH =
  '<svg viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 1.75v7.5M3.75 6.25 7 9.5l3.25-3.25M2.25 12.25h9.5"/></svg>';

export function renderComparison(comparison: Comparison): string {
  const name = escapeHtml(comparison.name);
  const url = comparisonUrl(comparison);
  const rows = comparison.rows
    .map(
      ([label, ours, other]) =>
        `<tr><th scope="row">${escapeHtml(label)}</th><td class="ours" data-label="Spaceman"><span>${ours}</span></td><td data-label="${name}"><span>${other}</span></td></tr>`,
    )
    .join("\n");
  const fits = comparison.fits.map((fit) => `<li>${fit}</li>`).join("\n");
  const sources = comparison.sources.map(([label, href]) => `<a href="${href}">${escapeHtml(label)}</a>`).join(", ");
  const faq = comparison.questions
    .map((entry) => `<details>\n<summary>${escapeHtml(entry.question)}</summary>\n<p>${entry.answer}</p>\n</details>`)
    .join("\n");
  const others = COMPARISONS.filter((other) => other !== comparison)
    .map((other) => `<a href="${BASE}${other.slug}">Spaceman vs ${escapeHtml(other.name)}</a>`)
    .join(" <span>·</span> ");
  const jsonLd = JSON.stringify({
    "@context": "https://schema.org",
    "@graph": [
      { "@type": "WebPage", "@id": url, url, name: comparison.title, description: comparison.description, about: { "@id": `${SITE_URL}#app` }, dateModified: CHECKED_ISO },
      {
        "@type": "SoftwareApplication",
        "@id": `${SITE_URL}#app`,
        name: "Spaceman",
        url: SITE_URL,
        applicationCategory: "UtilitiesApplication",
        operatingSystem: "macOS 14 or later (Apple silicon)",
        downloadUrl: DOWNLOAD_URL,
        isAccessibleForFree: true,
        license: `${REPO}/blob/dev/LICENSE`,
        offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
        sameAs: [REPO],
      },
      faqPage(url, comparison.questions),
      {
        "@type": "BreadcrumbList",
        itemListElement: [
          { "@type": "ListItem", position: 1, name: "Spaceman", item: SITE_URL },
          { "@type": "ListItem", position: 2, name: `Spaceman vs ${comparison.name}`, item: url },
        ],
      },
    ],
  }).replaceAll("</", "<\\/");
  const title = escapeHtml(comparison.title);
  const description = escapeHtml(comparison.description);
  const install = escapeHtml(INSTALL);
  const off =
    "command" in comparison.off
      ? `<span class="dim"># turn ${name} off</span>\n${escapeHtml(comparison.off.command)}`
      : `<span class="dim"># first, ${escapeHtml(comparison.off.step)}</span>`;

  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0, viewport-fit=cover" />
    <title>${title}</title>
    <meta name="description" content="${description}" />
    <meta name="color-scheme" content="dark" />
    <meta name="theme-color" content="#0a0b0d" />
    <link rel="canonical" href="${url}" />
    <link rel="icon" href="${BASE}favicon.ico" sizes="32x32" />
    <link rel="icon" href="${BASE}icon-192.png" sizes="192x192" type="image/png" />
    <link rel="apple-touch-icon" href="${BASE}apple-touch-icon.png" />
    <link rel="manifest" href="${BASE}site.webmanifest" />
    <link rel="alternate" type="text/plain" href="${BASE}llms.txt" title="llms.txt" />
    <meta property="og:type" content="website" />
    <meta property="og:site_name" content="Spaceman" />
    <meta property="og:locale" content="en_US" />
    <meta property="og:url" content="${url}" />
    <meta property="og:title" content="Spaceman vs ${name}" />
    <meta property="og:description" content="${description}" />
    <meta property="og:image" content="${SITE_URL}og-image.png" />
    <meta property="og:image:type" content="image/png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta property="og:image:alt" content="Spaceman, for your windows: windows tiled side by side with Spaceman's workspace bar." />
    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:creator" content="@kitlangton" />
    <meta name="twitter:title" content="Spaceman vs ${name}" />
    <meta name="twitter:description" content="${description}" />
    <meta name="twitter:image" content="${SITE_URL}og-image.png" />
    <script type="application/ld+json">${jsonLd}</script>
    <style>${STYLE}</style>
  </head>
  <body>
    <div class="page">
      <header>
        <a class="brand" href="${BASE}"><img src="${BASE}icon-192.png" alt="" width="28" height="28" />Spaceman</a>
        <nav class="nav" aria-label="Site">
          <a class="hide" href="${REPO}">GitHub</a>
          <a class="pill" href="${BASE}#download">Download</a>
        </nav>
      </header>
      <main>
        <div class="hero">
          <p class="eyebrow">Compare</p>
          <h1>Spaceman <span class="vs">vs</span> ${name}</h1>
          <p class="lede">${comparison.lede}</p>
          <div class="actions">
            <a class="button button--primary" href="${DOWNLOAD_URL}">${DOWNLOAD_GLYPH}Download for macOS</a>
            <a class="button button--secondary" href="${REPO}">Source on GitHub</a>
          </div>
          <p class="small">Free · Apple silicon · macOS 14 or later</p>
        </div>

        <h2>Side by side</h2>
        <table class="compare">
          <colgroup><col class="label" /><col /><col /></colgroup>
          <thead><tr><th scope="col"><span hidden>Feature</span></th><th scope="col" class="ours"><span class="compare__brand"><img src="${BASE}mark.svg" alt="" width="18" height="18" />Spaceman</span></th><th scope="col">${name}</th></tr></thead>
          <tbody>
${rows}
          </tbody>
        </table>
        <p class="note">${name}'s column comes from its own pages, read on ${CHECKED}: ${sources}. Check them for current features.</p>

        <h2>Also in Spaceman</h2>
        <p class="text">${comparison.also}</p>

        <h2>When ${name} may fit better</h2>
        <ul class="points">
${fits}
        </ul>

        <h2 id="install">Install Spaceman</h2>
        <p class="text">Turn ${name} off first, so two managers don't move the same windows, then install from Terminal or <a href="${DOWNLOAD_URL}">download the zip</a>.</p>
        <div class="install"><pre><code>${off}
${install}</code></pre></div>
        <p class="warning"><span><strong>Spaceman isn't on Homebrew.</strong> <code>brew install spaceman</code> installs a different app, Jaysce's Spaceman, which shows your Spaces in the menu bar. Anomaly's Spaceman comes only from anoma.ly/spaceman and its bundle ID is <code>anomaly.spaceman</code>.</span></p>

        <h2 id="faq">Questions</h2>
        <div class="faq">
${faq}
        </div>

        <p class="more"><a href="${BASE}">Spaceman for macOS</a> <span>·</span> ${others}</p>
      </main>
      <footer>
        <span>©2026 <a href="https://anoma.ly">Anomaly</a></span>
        <nav aria-label="Documentation">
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
