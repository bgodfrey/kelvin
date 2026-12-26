import { readFileSync } from 'node:fs';
import type { HtmlTagDescriptor, Plugin } from 'vite';
import { benchmarks } from './benchmarks.ts';
import { figures } from './src/docs/figures.ts';
import { comparisonPath } from './src/content/compare.ts';

const SITE = 'https://trykelvin.app';
const REPO = 'https://github.com/hridaya423/kelvin';
const SPONSOR = 'https://github.com/sponsors/hridaya423';

type Doc = { href: string; label: string; sub: string; group: 'Manual' | 'Guides' | 'Comparisons' };

const MANUAL: Doc[] = (JSON.parse(readFileSync('src/content/manual.json', 'utf8')) as Omit<Doc, 'group'>[]).map(
  (d) => ({ ...d, group: 'Manual' }),
);

const { importers } = JSON.parse(readFileSync('src/content/copy.json', 'utf8')).everything;
const comparisons: Doc[] = Object.entries<string>(importers).map(([editor, sub]) => {
  const href = comparisonPath(editor);
  const label = readFileSync(`.${href.slice(0, -1)}.md`, 'utf8').split('\n', 1)[0].slice(2);
  return { href, label, sub, group: 'Comparisons' };
});

export const DOCS: Doc[] = [
  ...MANUAL,
  { href: '/mcp/', label: 'MCP server', sub: 'Claude Code, Codex, Cursor', group: 'Guides' },
  { href: '/kicad/', label: 'Kelvin vs KiCad', sub: 'Files, parity, limits', group: 'Guides' },
  { href: '/compare/', label: 'Compare editors', sub: 'Board and schematic files', group: 'Guides' },
  { href: '/speed/', label: 'Speed and memory', sub: 'Timings and peak RAM', group: 'Guides' },
  { href: '/autorouter/', label: 'Autorouter', sub: '8, 10 and 12-layer results', group: 'Guides' },
  { href: '/editor/', label: 'One-window editor', sub: 'Split view, palette, GPU canvas', group: 'Guides' },
  { href: '/design-review/', label: 'AI design review', sub: 'Chips against datasheets', group: 'Guides' },
  { href: '/autoroute-with-claude-code/', label: 'Autoroute with Claude Code', sub: 'Tutorial with a real run', group: 'Guides' },
  { href: '/ai-pcb-editors/', label: 'PCB editors for AI agents', sub: 'Kelvin, Flux, KiCad and more', group: 'Guides' },
  { href: '/best-free-pcb-design-software/', label: 'Best free PCB software', sub: 'Autorouting, offline use, limits', group: 'Guides' },
  { href: '/ci/', label: 'GitHub Actions', sub: 'DRC and fab on each push', group: 'Guides' },
  { href: '/pricing/', label: 'Pricing and licence', sub: 'Free use and optional costs', group: 'Guides' },
  ...comparisons,
];

const esc = (v: string) => v.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const strip = (v: string) =>
  v
    .replace(/<[^>]+>/g, '')
    .replace(/\s+/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/&quot;/g, '"')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&amp;/g, '&')
    .trim();
function wordmark(): string {
  const raw = readFileSync('public/brand/wordmark-banner.svg', 'utf8');
  const path = raw.match(/<path\b[^>]*>/)?.[0] ?? '';
  const d = path.match(/\sd="([^"]+)"/)?.[1] ?? '';
  const transform = path.match(/transform="([^"]+)"/)?.[1] ?? '';
  return `<svg viewBox="360 72 560 116" height="26" width="126" aria-hidden="true" focusable="false"><path transform="${transform}" fill="#c9744a" fill-rule="evenodd" d="${d}"/></svg>`;
}

function header(path: string): string {
  return `<header id="nav">
<a class="sr-only" href="#doc">Skip to content</a>
<a class="nav-mark" id="nav-mark" href="/" aria-label="Kelvin home">${wordmark()}</a>
<a class="doc-brand" href="/manual/">${path.startsWith('/manual/') ? 'Manual' : 'Docs'}</a>
<button class="docs-menu" popovertarget="docs-index">Docs</button>
<button class="find-doc">Search docs</button>
<a class="btn btn--primary btn--sm" href="/#download">Download</a>
</header>`;
}

function searchTopics() {
  return DOCS.flatMap(({ group, href, label, sub }) => {
    const title = href === '/manual/' ? 'Kelvin manual' : label;
    const topics = [[href, title, sub]];
    if (group === 'Comparisons') return topics;
    const html = readFileSync('.' + href + 'index.html', 'utf8');
    for (const [, id, text] of html.matchAll(/<h2 id="([^"]+)"[^>]*>([\s\S]*?)<\/h2>/g)) {
      topics.push([href + '#' + id, strip(text), title]);
    }
    return topics;
  });
}

function searchDialog(): string {
  return `<dialog id="search-docs" aria-label="Find a guide or topic">
<form method="dialog"><input type="search" placeholder="Search the manual and guides" aria-label="Search documentation" autofocus><button>Close</button></form>
<nav aria-label="Search results"><p hidden>No matching topics.</p></nav>
</dialog>`;
}

function sidebar(path: string): string {
  const current = path.startsWith('/compare/') ? '/compare/' : path;
  const list = (group: Doc['group']) =>
    DOCS.filter((d) => d.group === group)
      .map(
        (d) =>
          `<li><a href="${d.href}"${d.href === current ? ' aria-current="page"' : ''}><span class="doc-side-t">${esc(d.href === '/manual/' && !path.startsWith('/manual/') ? 'Manual overview' : d.label)}</span><span class="doc-side-s">${esc(d.sub)}</span></a></li>`,
      )
      .join('');
  const compact = path.startsWith('/manual/') && path !== '/manual/' ? '' : ' compact';
  return `<nav id="docs-index" class="doc-side${compact}" aria-label="Docs"><p class="doc-side-h">Manual</p><ol>${list('Manual')}</ol><p class="doc-side-h doc-side-h--next">Guides</p><ol>${list('Guides')}</ol></nav>`;
}

function toc(main: string): string {
  const items = [...main.matchAll(/<h2 id="([^"]+)"[^>]*>([\s\S]*?)<\/h2>/g)]
    .map(([, id, inner]) => `<li><a href="#${id}">${esc(strip(inner))}</a></li>`)
    .join('');
  return `<aside class="doc-toc" aria-label="On this page"><p class="doc-toc-h">On this page</p><div class="doc-toc-rail"><ol>${items}</ol><i class="doc-toc-via" aria-hidden="true"></i></div></aside>`;
}

function pager(path: string): string {
  const here = DOCS.find((d) => d.href === path)!;
  if (here.group === 'Comparisons') {
    return `<nav class="doc-pager" aria-label="More docs">
      <a class="doc-pager-prev" href="/compare/"><span>Other file types</span><strong>Compare editors</strong></a>
      <a class="doc-pager-next" href="/manual/from-kicad-and-altium/#import-a-board-or-schematic"><span>Manual</span><strong>How to import</strong></a>
    </nav>`;
  }
  const same = DOCS.filter((d) => d.group === here.group);
  const at = same.indexOf(here);
  const prev = same[at - 1];
  const next = same[at + 1];
  const cell = (d: Doc | undefined, dir: 'prev' | 'next') =>
    d
      ? `<a class="doc-pager-${dir}" href="${d.href}"><span>${dir === 'prev' ? 'Previous' : 'Next'}</span><strong>${esc(d.label)}</strong></a>`
      : '<span></span>';
  return `<nav class="doc-pager" aria-label="More docs">${cell(prev, 'prev')}${cell(next, 'next')}</nav>`;
}

function anchors(main: string): string {
  return main.replace(
    /<h2 id="([^"]+)"([^>]*)>([\s\S]*?)<\/h2>/g,
    (_, id, attrs, inner) =>
      `<h2 id="${id}"${attrs}><a class="h-anchor" href="#${id}" aria-hidden="true" tabindex="-1">#</a>${inner}</h2>`,
  );
}

export const guideLinks = [
  ...DOCS.filter((d) => d.group === 'Guides' || d.href === '/manual/').map(
    (d) => `<a href="${d.href}">${esc(d.group === 'Manual' ? 'Manual' : d.label)}</a>`,
  ),
  '<a href="/llms.txt">llms.txt</a>',
];

function footer(note: string, legal: string): string {
  const links = [...guideLinks, `<a href="${REPO}">GitHub</a>`].join('');
  return `<footer class="legal doc-foot"><nav class="legal-guides" aria-label="Guides">${links}</nav><p>${esc(note)}</p><p>${esc(legal)}</p></footer>`;
}

function head(path: string, html: string, main: string, dateModified: string): HtmlTagDescriptor[] {
  const title = strip(html.match(/<title>([\s\S]*?)<\/title>/)?.[1] ?? '');
  const description = strip(html.match(/<meta name="description" content="([^"]*)"/)?.[1] ?? '');
  const h1 = strip(html.match(/<h1[^>]*>([\s\S]*?)<\/h1>/)?.[1] ?? title);
  const url = `${SITE}${path}`;
  const photo = main.match(/<img\b[^>]*?src="(\/[\w./-]+\.(?:webp|png))"[^>]*?alt="([^"]+)"/);
  const image = photo && `${SITE}${photo[1]}`;
  const doc = DOCS.find((d) => d.href === path)!;
  const trail = doc.group === 'Manual' && doc.href !== '/manual/' ? [{ name: 'Manual', item: `${SITE}/manual/` }] : [];
  if (doc.group === 'Comparisons') trail.push({ name: 'Compare editors', item: `${SITE}/compare/` });
  const meta = (key: 'name' | 'property', id: string, content: string): HtmlTagDescriptor => ({
    tag: 'meta',
    attrs: { [key]: id, content },
    injectTo: 'head',
  });
  const linkTag = (attrs: Record<string, string>): HtmlTagDescriptor => ({ tag: 'link', attrs, injectTo: 'head' });
  const author = { '@type': 'Person', name: 'hridaya423', url: 'https://github.com/hridaya423' };
  const graph = {
    '@context': 'https://schema.org',
    '@graph': [
      {
        '@type': path === '/compare/' ? 'CollectionPage' : path === '/pricing/' ? 'WebPage' : 'TechArticle',
        '@id': `${url}#page`,
        name: title,
        inLanguage: 'en',
        headline: h1,
        description,
        url,
        dateModified,
        author,
        ...(image && { image }),
        ...(path === '/compare/' && {
          mainEntity: {
            '@type': 'ItemList',
            itemListElement: DOCS.filter((d) => d.href === '/kicad/' || d.group === 'Comparisons')
              .map((d, i) => ({ '@type': 'ListItem', position: i + 1, name: d.label, url: SITE + d.href })),
          },
        }),
        ...(path === '/speed/' && {
          mainEntity: {
            '@type': 'Dataset',
            '@id': `${url}#results`,
            name: 'Kelvin and KiCad PCB benchmarks',
            description,
            url: `${url}#results`,
            creator: author,
            measurementTechnique: 'Median of three runs after warm-up on Windows with an Intel Core i9-13900K.',
            variableMeasured: ['Elapsed time in seconds', 'Peak working set in bytes'],
            distribution: {
              '@type': 'DataDownload',
              encodingFormat: 'text/csv',
              contentUrl: `${url}benchmarks.csv`,
            },
          },
        }),
        about: { '@id': `${SITE}/#app`, '@type': 'SoftwareApplication', name: 'Kelvin', url: `${SITE}/` },
        isPartOf: { '@id': `${SITE}/#website` },
      },
      {
        '@type': 'BreadcrumbList',
        itemListElement: [
          { name: 'Kelvin', item: `${SITE}/` },
          ...trail,
          { name: doc.href === '/manual/' ? 'Manual' : doc.label, item: url },
        ].map((entry, i) => ({ '@type': 'ListItem', position: i + 1, ...entry })),
      },
    ],
  };
  return [
    linkTag({ rel: 'canonical', href: url }),
    ...(html.includes('type="text/markdown"') ? [] : [linkTag({ rel: 'alternate', type: 'text/markdown', href: `${path}index.md` })]),
    meta('name', 'robots', 'index, follow, max-snippet:-1, max-image-preview:large'),
    meta('name', 'theme-color', '#ebebec'),
    meta('name', 'color-scheme', 'light'),
    meta('property', 'og:type', 'article'),
    meta('property', 'og:site_name', 'Kelvin'),
    meta('property', 'og:url', url),
    meta('property', 'og:title', title),
    meta('property', 'og:description', description),
    meta('property', 'og:image', image ?? `${SITE}/og.png`),
    meta('property', 'og:image:alt', photo ? strip(photo[2]) : 'Kelvin wordmark'),
    meta('name', 'twitter:card', 'summary_large_image'),
    linkTag({ rel: 'icon', href: '/favicon.ico', sizes: '32x32' }),
    linkTag({ rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' }),
    linkTag({ rel: 'apple-touch-icon', href: '/apple-touch-icon.png' }),
    { tag: 'script', attrs: { type: 'application/ld+json' }, children: JSON.stringify(graph), injectTo: 'head' },
    { tag: 'script', attrs: { src: '/analytics.js', defer: true }, injectTo: 'head' },
  ];
}

export function docsChrome(modified: Record<string, string>, copyPath = 'src/content/copy.json'): Plugin {
  return {
    name: 'kelvin-docs-chrome',
    config() {
      return { define: { __DOC_TOPICS__: JSON.stringify(searchTopics()) } };
    },
    transformIndexHtml(html, ctx) {
      const open = html.indexOf('<main id="doc"');
      if (open < 0) return html;
      const close = html.indexOf('</main>', open) + '</main>'.length;
      const path = ctx.path.replace(/index\.html$/, '');
      if (!DOCS.some((d) => d.href === path)) throw new Error(`docs chrome: ${ctx.path} is not in DOCS`);
      const copy = JSON.parse(readFileSync(copyPath, 'utf8'));
      const raw = html.slice(open, close);
      const page = path.split('/').at(-2)!;
      let figure = figures[page];
      let main = anchors(raw)
        .replace(/<code>([^<]{28,})<\/code>/g, '<code class="long">$1</code>')
        .replace('</main>', `${pager(path)}</main>`);
      if (comparisons.some((d) => d.href === path)) {
        main = main.replace('class="doc"', 'class="doc comparison"');
      }
      if (page === 'from-kicad-and-altium') {
        main = main.replace('<h3 id="files-by-editor">Files by editor</h3>',
          '<p><a href="/compare/">Find your editor or extension</a> for a step-by-step migration guide.</p>$&');
        for (const editor of Object.keys(importers)) {
          main = main.replace(`<th scope="row">${editor}</th>`,
            `<th scope="row"><a href="${comparisonPath(editor)}">${editor}</a></th>`);
        }
      }
      if (page === 'window') {
        main = main.replace(/<figure class="shot">[\s\S]*?<\/figure>/, (shot) => {
          const callouts = [
            ['side', 'Layers'],
            ['switch', 'Views'],
            ['checks', 'Checks'],
            ['bottom', 'Tool strip'],
          ].map(([key, name]) => `<span class="callout ${key}" aria-hidden="true">${name}</span>`).join('');
          figure = shot.replace('class="shot"', 'class="shot window-diagram"').replace('</div>', callouts + '</div>') + figure;
          return '';
        });
      }
      if (page === 'speed') {
        main = main.replace('<div id="benchmarks" class="guide-figure"></div>', () =>
          `<div id="benchmarks" class="guide-figure">${benchmarks()}</div>`,
        );
      } else if (['keyboard-shortcuts', 'command-line', 'from-kicad-and-altium'].includes(page)) {
        main = main.replace('</p>', `</p><div class="guide-figure" data-widget="${page}"></div>`);
      } else if (figure) {
        main = main.replace('</h1>', () => `</h1><div class="guide-figure">${figure}</div>`);
      }
      const body =
        `${header(path)}<div class="doc-shell">${sidebar(path)}${main}${toc(raw)}</div>` +
        footer('Kelvin is free software under GPL-3.0-or-later, made by hridaya423.', copy.legal) + searchDialog();
      return {
        html: html.slice(0, open) + body + html.slice(close),
        tags: [
          ...head(path, html, main, modified[path]),
          {
            tag: 'script',
            children:
              "document.documentElement.classList.add('js');setTimeout(function(){if(!document.documentElement.dataset.ready)document.documentElement.classList.remove('js')},4000)",
            injectTo: 'head-prepend',
          },
        ],
      };
    },
  };
}
