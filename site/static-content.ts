import { readFileSync } from 'node:fs';
import { guideLinks } from './docs-chrome.ts';
import { comparisonPath } from './src/content/compare.ts';
import { boards, examples, headline, lead, metrics, multiple, scores } from './src/content/autorouter.ts';
import { loadEnv, type Plugin } from 'vite';
import { jobNames, jobs, largestGainFirst, mebibytes, peakJobs, shorter } from './src/ui/jobs.ts';

const REPO = 'https://github.com/hridaya423/kelvin';
const SPONSOR = 'https://github.com/sponsors/hridaya423';
const OPEN_HREFS = [
  REPO,
  `${REPO}/blob/main/docs/plans/2026-11-16-agent-native-eda.md`,
  `${REPO}/blob/main/docs/deviations.md`,
  SPONSOR,
];

const esc = (v: unknown) =>
  String(v ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');

const tag = (name: string, text: unknown) => (text ? `<${name}>${esc(text)}</${name}>` : '');
const a = (href: string, text: unknown) => `<a href="${esc(href)}">${esc(text)}</a>`;
const list = (items: string[]) => (items.length ? `<ul>${items.map((i) => `<li>${i}</li>`).join('')}</ul>` : '');
const section = (id: string, ...parts: string[]) => `<section id="${id}">${parts.join('')}</section>`;
const table = (caption: unknown, head: string[], rows: unknown[][]) =>
  `<table>${tag('caption', caption)}<thead><tr>${head.map((h) => `<th scope="col">${esc(h)}</th>`).join('')}</tr></thead>` +
  `<tbody>${rows
    .map(
      (r) =>
        `<tr><th scope="row">${esc(r[0])}</th>${r
          .slice(1)
          .map((c) => `<td>${esc(c)}</td>`)
          .join('')}</tr>`,
    )
    .join('')}</tbody></table>`;

export function render(c: any, version: string): string {
  if (!c.hero?.h1 || !c.faq?.items?.length) throw new Error('static content: copy.json lost hero.h1 or faq.items');
  const jetson = peakJobs.filter((row) => row.board === 'jetson-agx-thor-baseboard' && jobs.includes(row.job));
  const downloads = list(
    (c.download?.platforms ?? []).map(
      (p: any) => `${a(`${REPO}/releases/download/v${version}/${p.file}`, `Download for ${p.os} (${p.detail})`)}`,
    ),
  );

  return `<main>${[
    section('top', tag('h1', c.hero.h1), tag('p', c.hero.sub), downloads, `<p>${a(REPO, 'Source on GitHub')}</p>`),
    c.speed &&
      section(
        'speed',
        tag('h2', c.speed.h2),
        table(
          c.speed.race_caption,
          ['Job', 'KiCad 10 (s)', 'Kelvin (s)'],
          jetson.sort(largestGainFirst(false)).map((r) => [jobNames[r.job], shorter(r.kicad), shorter(r.kelvin)]),
        ),
        tag('p', 'Ten full commands on Windows, each timed three times after a warm-up. The full results separate whole commands, timed steps and estimates.'),
        a('/speed/', 'All speed and memory benchmarks'),
        `<p>${a(`${REPO}/blob/main/docs/speed/scoreboard.md`, c.speed.link)}</p>`,
      ),
    c.memory &&
      section(
        'memory',
        tag('h2', c.memory.h2),
        tag('p', `With the Jetson AGX Thor board open and idle, Kelvin used ${c.memory.pair.kelvin_mb} MiB and KiCad used ${c.memory.pair.kicad_mb} MiB.`),
        table(
          'Peak memory during each command',
          ['Job', 'KiCad 10 (MiB)', 'Kelvin (MiB)'],
          jetson.sort(largestGainFirst(true)).map((r) => [jobNames[r.job], mebibytes(r.peak.kicad), mebibytes(r.peak.kelvin)]),
        ),
      ),
    c.agents &&
      section(
        'agents',
        tag('h2', c.agents.h2),
        tag('p', c.agents.sub),
        list([esc(`${c.agents.stats[0].value}% fewer tokens`), ...c.agents.comparison.map(esc)]),
        `<p>${esc(c.agents.benchmark)} ${a(`${REPO}/blob/main/${c.agents.report}`, c.agents.link)}</p>`,
        a('/mcp/#tokens', 'Agent benchmark results'),
        a('/mcp/', 'Connect an agent'),
        a('/ci/', 'Run PCB checks in GitHub Actions'),
        tag('p', c.agents.cli),
      ),
    section(
      'autorouter',
      tag('h2', multiple + headline),
      tag('p', lead),
      table(
        'Connections routed on multilayer boards',
        ['Board', 'Layers', 'Kelvin', 'Freerouting'],
        examples.map(({ name, layers, runs }) => [name, layers, ...runs.map(({ percent }) => percent + '%')]),
      ),
      table(
        'All 21 boards, comparing Kelvin 0.2.4 with Freerouting’s best run per board',
        metrics,
        scores.map(({ name, finished, average, errors }) => [name, finished + '/' + boards.length, average + '%', errors]),
      ),
    ),
    c.views &&
      section(
        'views',
        tag('h2', c.views.h2),
        tag('p', c.views.sub),
        list(c.views.tabs.map((t: { name: string; file: string; caption: string }) =>
          `${a('/board/' + t.file, t.name)} ${esc(t.caption)}`,
        )),
        tag('p', c.views.stat),
        '<p><img src="/board/board.webp" width="2880" height="1440" loading="lazy" alt="Layout of the Kelvin development board"></p>',
      ),
    c.palette && section('palette', tag('h2', c.palette.h2), tag('p', c.palette.sub)),
    c.everything &&
      section(
        'everything',
        tag('h2', c.everything.h2),
        tag('p', c.everything.sub),
        a('/compare/', 'Compare editors'),
        list(Object.entries(c.everything.importers).map(([tool, files]) => a(comparisonPath(tool), tool) + ' ' + tag('code', files))),
        tag('p', c.everything.native + ' ' + c.everything.extensions.join(' ')),
        a('/kicad/', 'KiCad compatibility tests'),
      ),
    c.open &&
      section(
        'open',
        tag('h2', c.open.h2),
        tag('p', c.open.sub),
        tag('p', c.open.sponsor),
        list((c.open.links ?? []).map((name: string, i: number) => a(OPEN_HREFS[i] ?? REPO, name))),
      ),
    section('faq', tag('h2', c.faq.h2), ...c.faq.items.map((i: any) => `${tag('h3', i.q)}${tag('p', i.a)}`)),
    c.download &&
      section(
        'download',
        tag('h2', c.download.h2),
        downloads,
        ...Object.values(c.download.notes ?? {}).map((n) => tag('p', n)),
      ),
  ]
    .filter(Boolean)
    .join('')}</main>`;
}

export function staticContent(copyPath = 'src/content/copy.json'): Plugin {
  let version = '';
  return {
    name: 'kelvin-static-content',
    configResolved(config) {
      version = loadEnv(config.mode, config.root, 'VITE_').VITE_KELVIN_VERSION;
      if (!version) throw new Error('static content: VITE_KELVIN_VERSION is not set');
    },
    transformIndexHtml(html, ctx) {
      if (ctx.path !== '/index.html') return html;
      const copy = JSON.parse(readFileSync(copyPath, 'utf8'));
      const marker = '<div id="app"></div>';
      if (!html.includes(marker)) throw new Error(`static content: ${marker} not found in index.html`);
      const footer = `<footer class="legal"><nav class="legal-guides" aria-label="Guides">${guideLinks.join(' ')}</nav>${tag('p', copy.legal)}</footer>`;
      return {
        html: html.replace(marker, () => `<div id="app">${render(copy, version)}</div>${footer}`),
        tags: [
          {
            tag: 'script',
            children:
              "document.documentElement.classList.add('js');setTimeout(function(){document.documentElement.classList.remove('js')},4000)",
            injectTo: 'head',
          },
          {
            tag: 'script',
            attrs: { type: 'application/ld+json' },
            children: JSON.stringify({
              '@context': 'https://schema.org',
              '@type': 'FAQPage',
              mainEntity: copy.faq.items.map((i: { q: string; a: string }) => ({
                '@type': 'Question',
                name: i.q,
                acceptedAnswer: { '@type': 'Answer', text: i.a },
              })),
            }).replace(/</g, '\\u003c'),
            injectTo: 'head',
          },
          {
            tag: 'style',
            children:
              '.js #app>main:only-child{visibility:hidden}#app>main:only-child{max-width:44rem;margin:0 auto;padding:1rem;font:1rem/1.5 system-ui,sans-serif}#app>main:only-child img{max-width:100%;height:auto}',
            injectTo: 'head',
          },
        ],
      };
    },
  };
}
