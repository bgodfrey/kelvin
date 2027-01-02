import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';

const SITE = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SOURCE = resolve(SITE, '..', 'docs', 'manual');
const BASE = '/manual/';

export const PAGES = [
  { file: 'README.md', slug: '', label: 'Overview', sub: 'Index and quick answers' },
  { file: 'window.md', slug: 'window', label: 'The window', sub: 'Views, split view, search' },
  { file: 'schematic.md', slug: 'schematic', label: 'Schematic editing', sub: 'Place, wire, annotate' },
  { file: 'board.md', slug: 'board', label: 'Board and routing', sub: 'Place, route, fill, tune' },
  { file: 'assembly.md', slug: 'assembly', label: 'Several boards', sub: 'Placement, wiring, fit and build files' },
  { file: '3d.md', slug: '3d', label: '3D view', sub: 'Studio stills and lighting' },
  { file: 'checks.md', slug: 'checks', label: 'Checks', sub: 'DRC, ERC and parity' },
  { file: 'fabrication.md', slug: 'fabrication', label: 'Fabrication output', sub: 'Gerbers, fab bundle, 3D' },
  { file: 'ai.md', slug: 'ai', label: 'Working with AI', sub: 'Agent bar, MCP, command line' },
  { file: 'from-kicad-and-altium.md', slug: 'from-kicad-and-altium', label: 'From KiCad and Altium', sub: 'Terms and shortcuts' },
  { file: 'keyboard-shortcuts.md', slug: 'keyboard-shortcuts', label: 'Keyboard shortcuts', sub: 'Every default key' },
  { file: 'flatpak.md', slug: 'flatpak', label: 'Linux Flatpak', sub: 'Build, install and open a project' },
  { file: 'command-line.md', slug: 'command-line', label: 'Command line', sub: 'kelvin commands and flags' },
];

const hrefOf = (slug) => (slug ? `${BASE}${slug}/` : BASE);
const esc = (v) => v.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const LANGS = { sh: 'Shell', bash: 'Shell', json: 'JSON', toml: 'TOML', yaml: 'YAML', text: 'Output' };

function plain(tokens) {
  return tokens.map((t) => (t.tokens ? plain(t.tokens) : (t.text ?? ''))).join('');
}

function slugger() {
  const used = new Map();
  return (text) => {
    const base = text.toLowerCase().replace(/[^a-z0-9 _-]/g, '').trim().replace(/[ _]+/g, '-').replace(/-+/g, '-') || 'section';
    const n = used.get(base) ?? 0;
    used.set(base, n + 1);
    return n ? `${base}-${n}` : base;
  };
}

function link(href) {
  const m = href.match(/^([\w-]+)\.md(#.*)?$/);
  if (!m) return href;
  const page = PAGES.find((p) => p.file.toLowerCase() === `${m[1]}.md`.toLowerCase());
  if (!page) throw new Error(`manual: link to ${href} names no page`);
  return `${hrefOf(page.slug)}${m[2] ?? ''}`;
}

function marked() {
  const id = slugger();
  return new Marked({
    gfm: true,
    renderer: {
      heading({ tokens, depth }) {
        const inner = this.parser.parseInline(tokens);
        return `<h${depth} id="${id(plain(tokens))}">${inner}</h${depth}>\n`;
      },
      link({ href, title, tokens }) {
        const to = link(href);
        const external = /^https?:/.test(to);
        return `<a href="${esc(to)}"${title ? ` title="${esc(title)}"` : ''}${external ? ' rel="noopener"' : ''}>${this.parser.parseInline(tokens)}</a>`;
      },
      paragraph({ tokens }) {
        if (tokens.length === 1 && tokens[0].type === 'image') return this.parser.parseInline(tokens) + '\n';
        return false;
      },
      image({ href, text }) {
        const src = href.startsWith('images/') ? `${BASE}${href}` : href;
        return `<figure class="shot"><div class="shot-frame"><img src="${esc(src)}" alt="${esc(text)}" width="1440" height="900" loading="lazy" /></div><figcaption>${esc(text)}</figcaption></figure>`;
      },
      code({ text, lang }) {
        const name = LANGS[lang ?? 'text'] ?? lang ?? 'Output';
        return `<div class="term" data-name="${esc(name)}" data-copy><div class="term-head"><span>${esc(name)}</span></div><pre><code>${esc(text)}</code></pre></div>\n`;
      },
      blockquote({ tokens }) {
        return `<div class="note">${this.parser.parse(tokens)}</div>\n`;
      },
      list({ ordered, items }) {
        const body = items.map((item) => `<li>${this.parser.parse(item.tokens, !!item.loose).replace(/^<p>([\s\S]*)<\/p>\n?$/, '$1')}</li>`).join('\n');
        return ordered ? `<ol>\n${body}\n</ol>\n` : `<ul class="dots">\n${body}\n</ul>\n`;
      },
      table({ header, rows }) {
        const cell = (c, tag, extra = '') => `<${tag}${extra}${c.align ? ` style="text-align:${c.align}"` : ''}>${this.parser.parseInline(c.tokens)}</${tag}>`;
        const head = header.map((c) => cell(c, 'th', ' scope="col"')).join('');
        const body = rows.map((row) => `<tr>${row.map((c, i) => (i === 0 ? cell(c, 'th', ' scope="row"') : cell(c, 'td'))).join('')}</tr>`).join('\n');
        return `<div class="table-wrap"><table class="dt dt--wide"><thead><tr>${head}</tr></thead><tbody>\n${body}\n</tbody></table></div>\n`;
      },
    },
  });
}

const searchCopy = {
  '': ['Kelvin PCB manual | Installation and first board',
    'Download Kelvin, open the PIC programmer demo and find step-by-step guides for PCB layout, schematics, design checks, fabrication and AI agents.'],
  window: ['The Kelvin PCB workspace | Views and split screen',
    'Switch between schematic, board, 3D, Gerber, footprint and symbol views. Learn how selection, split view, search and the command palette work in Kelvin.'],
  schematic: ['Schematic editor | Symbols, wires and labels in Kelvin',
    'Build a schematic in Kelvin. Place symbols, connect wires and buses, label nets, annotate parts and run electrical rule checks.'],
  board: ['PCB layout and routing | Kelvin manual',
    'Place footprints, route tracks, tune lengths and fill copper zones. Learn when to use interactive routing and how to review an autorouter preview.'],
  assembly: ['Multi-board PCB assembly | Kelvin manual',
    'Place several KiCad boards in one product, check the wiring and fit between them, and make a parts list, an illustrated guide and a box-build package.'],
  '3d': ['PCB 3D viewer and studio stills | Kelvin manual',
    'View a board in 3D, set the lighting and capture studio stills of the whole board or one chip, in the app or from the command line.'],
  checks: ['PCB design and electrical rule checks | Kelvin DRC and ERC',
    'Run DRC on a board or ERC on a schematic. Find violations on the canvas and compare results with KiCad before you send a design to fabrication.'],
  fabrication: ['Gerber, drill and PCB fabrication files | Kelvin manual',
    'Export Gerbers, drill files, a bill of materials and placement data from Kelvin. Inspect the layers before sending the board to a manufacturer.'],
  ai: ['Review AI edits to a PCB | Kelvin agent controls',
    'Connect an agent to an open board, choose a review mode and accept, reject or undo proposed edits. Learn what an agent can change on disk.'],
  'from-kicad-and-altium': ['Import Altium, EAGLE and EasyEDA files | Kelvin PCB',
    'Check the exact board and schematic extensions Kelvin can import from 14 tools, how to save in KiCad format and which files open directly.'],
  'keyboard-shortcuts': ['PCB editor keyboard shortcuts | Kelvin for Mac, Windows and Linux',
    'Find shortcuts for schematic editing, board layout and routing by key or action. Compare Kelvin and KiCad key bindings on macOS, Windows and Linux.'],
  'flatpak': ['Build and install Kelvin on Linux with Flatpak',
    'Build Kelvin from source, install the local Flatpak and share a KiCad project folder with the app. Check which files and tools are available inside the sandbox.'],
  'command-line': ['Kelvin CLI reference | PCB checks, exports and automation',
    'Look up Kelvin commands and flags for KiCad projects. Run DRC and ERC, export Gerbers, compare designs and script PCB workflows from a terminal.'],
};

export function render(page) {
  const source = readFileSync(join(SOURCE, page.file), 'utf8');
  const [title, description] = searchCopy[page.slug];
  return renderDocument(source, title, description, `docs/manual/${page.file}`,
    `${hrefOf(page.slug)}index.md`);
}

export function renderDocument(source, title, description, file, alternate) {
  const html = marked().parse(source);
  if (!/<h1 id="[^"]*">/.test(html)) throw new Error(`${file} has no title`);
  const generator = file.startsWith('docs/manual/') ? 'manual' : 'compare';
  const body = html.replace(/(<\/h1>\n)<p>/, '$1<p class="doc-lead">').replace(/<h1 id="[^"]*">/, '<h1>');
  return `<!doctype html>
<!-- Generated by site/scripts/${generator}.mjs from ${file}. Edit the Markdown file, then run pnpm ${generator}. -->
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>${esc(title)}</title>
    <link rel="alternate" type="text/markdown" href="${esc(alternate)}" title="Read this chapter in Markdown" />
    <meta name="description" content="${esc(description)}" />
    <style>html { background: #ededee; }</style>
    <script type="module" src="/src/docs/main.ts"></script>
  </head>
  <body>
    <main id="doc" class="doc">
${body}    </main>
  </body>
</html>
`;
}

export function build() {
  const listed = new Set(PAGES.map((p) => p.file));
  const found = readdirSync(SOURCE).filter((f) => f.endsWith('.md'));
  for (const file of found) if (!listed.has(file)) throw new Error(`manual: ${file} is not in PAGES of scripts/manual.mjs`);
  for (const file of listed) if (!found.includes(file)) throw new Error(`manual: ${file} is in PAGES but missing from docs/manual`);
  const files = new Map();
  for (const page of PAGES) files.set(join('manual', page.slug, 'index.html'), render(page));
  const ids = new Map(PAGES.map((p) => [hrefOf(p.slug), new Set([...files.get(join('manual', p.slug, 'index.html')).matchAll(/ id="([^"]+)"/g)].map((m) => m[1]))]));
  for (const page of PAGES) {
    const html = files.get(join('manual', page.slug, 'index.html'));
    for (const [, target, anchor] of html.matchAll(/<a href="(\/manual\/[^"#]*|)(?:#([^"]*))?"/g)) {
      const at = target || hrefOf(page.slug);
      if (!ids.has(at)) throw new Error(`manual: ${page.file} links to ${at}, which is no page`);
      if (anchor && !ids.get(at).has(anchor)) throw new Error(`manual: ${page.file} links to ${at}#${anchor}, which is no heading`);
    }
  }
  const pages = PAGES.map((p) => ({ href: hrefOf(p.slug), label: p.label, sub: p.sub }));
  files.set(join('src', 'content', 'manual.json'), `${JSON.stringify(pages, null, 2)}\n`);
  return files;
}

export function images() {
  const dir = join(SOURCE, 'images');
  return existsSync(dir) ? readdirSync(dir).filter((f) => !f.startsWith('.')).map((f) => [join(dir, f), join('public', 'manual', 'images', f)]) : [];
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (!existsSync(SOURCE)) {
    console.log('manual: docs/manual is not here; keeping the generated pages');
    process.exit(0);
  }
  for (const [file, text] of build()) {
    const target = join(SITE, file);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, text);
  }
  rmSync(join(SITE, 'public', 'manual', 'images'), { recursive: true, force: true });
  for (const [from, to] of images()) {
    mkdirSync(dirname(join(SITE, to)), { recursive: true });
    copyFileSync(from, join(SITE, to));
  }
  console.log(`manual: wrote ${PAGES.length} pages`);
}
