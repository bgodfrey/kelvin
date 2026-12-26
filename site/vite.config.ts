import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { defineConfig, loadEnv, type Plugin } from 'vite';
import { DOCS, docsChrome } from './docs-chrome.ts';
import { staticContent } from './static-content.ts';
import { benchmarkCsv } from './benchmarks.ts';
import { pageMarkdown } from './scripts/markdown.mjs';

const TODAY = new Date().toISOString().slice(0, 10);

const escapeAttr = (s: string) =>
  s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');

function copyMeta(): Plugin {
  return {
    name: 'kelvin-copy-meta',
    transformIndexHtml(html, ctx) {
      const { meta } = JSON.parse(readFileSync('src/content/copy.json', 'utf8'));
      const display = Object.keys(ctx.bundle ?? {}).find((f) => /schibsted-grotesk-latin-wght-normal.*\.woff2$/.test(f));
      return {
        html: html
          .replaceAll('{{title}}', escapeAttr(meta.title))
          .replaceAll('{{description}}', escapeAttr(meta.description))
          .replaceAll('{{og_description}}', escapeAttr(meta.og_description))
          .replaceAll('{{date}}', modified['/']),
        tags: [
          ...(display ? [{ tag: 'link', attrs: { rel: 'preload', as: 'font', type: 'font/woff2', href: `/${display}`, crossorigin: '' }, injectTo: 'head' as const }] : []),
        ],
      };
    },
  };
}

function lastChanged(paths: string[]): string {
  const git = (args: string[]) => {
    try {
      return execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    } catch {
      return '';
    }
  };
  if (git(['--no-optional-locks', 'status', '--porcelain', '--', ...paths])) return TODAY;
  return git(['log', '-1', '--format=%cs', '--', ...paths]) || TODAY;
}

const modified: Record<string, string> = {
  '/': lastChanged(['index.html', 'src/content/copy.json', 'src/ui', 'static-content.ts', '.env']),
};
for (const doc of DOCS) {
  const source = [doc.group === 'Comparisons' ? `${doc.href.slice(1, -1)}.md` : `${doc.href.slice(1)}index.html`];
  if (doc.group === 'Comparisons') source.push('scripts/compare.mjs');
  if (doc.href === '/manual/from-kicad-and-altium/') source.push('docs-chrome.ts');
  if (['/pricing/', '/mcp/', '/kicad/'].includes(doc.href)) source.push('.env');
  if (doc.href === '/speed/') source.push('src/content/every.json', 'benchmarks.ts');
  modified[doc.href] = lastChanged(source);
}

function crawlFiles(): Plugin {
  let env: Record<string, string> = {};
  return {
    name: 'kelvin-crawl-files',
    enforce: 'post',
    apply: 'build',
    configResolved(config) {
      env = loadEnv(config.mode, config.root, 'VITE_');
    },
    generateBundle(_, bundle) {
      this.emitFile({ type: 'asset', fileName: 'speed/benchmarks.csv', source: benchmarkCsv() });
      const comparisons = DOCS.filter((d) => d.group === 'Comparisons');
      for (const { href } of comparisons) {
        const source = readFileSync(`${href.slice(1, -1)}.md`, 'utf8');
        this.emitFile({ type: 'asset', fileName: `${href.slice(1)}index.md`, source });
      }
      for (const { href, group } of DOCS) {
        if (group === 'Comparisons') continue;
        const page = bundle[`${href.slice(1)}index.html`];
        if (page?.type !== 'asset') throw new Error(`Missing page: ${href}`);
        this.emitFile({ type: 'asset', fileName: `${href.slice(1)}index.md`, source: pageMarkdown(String(page.source), env.VITE_SITE_URL, href) });
      }
      const pages = Object.entries(modified).map(([path, date]) => {
        const page = bundle[path.slice(1) + 'index.html'];
        if (page?.type !== 'asset') throw new Error(`Missing sitemap page: ${path}`);
        const html = String(page.source);
        const images = new Set<string>();
        for (const [, src] of html.matchAll(/<(?:img\b[^>]*?\ssrc|a\b[^>]*?\shref)="(\/[\w./-]+\.(?:webp|png|svg))"/g)) {
          if (!existsSync('public' + src)) throw new Error(`Missing image on ${path}: ${src}`);
          images.add(src);
        }
        return [
          '  <url>',
          `    <loc>${env.VITE_SITE_URL}${path}</loc>`,
          `    <lastmod>${date}</lastmod>`,
          ...Array.from(images, (src) => `    <image:image><image:loc>${env.VITE_SITE_URL}${src}</image:loc></image:image>`),
          '  </url>',
        ].join('\n');
      });
      for (const fileName of ['robots.txt', 'sitemap.xml', 'llms.txt', 'llms-full.txt']) {
        const source = readFileSync(`seo/${fileName}`, 'utf8')
          .replaceAll('{{MANUAL_LINKS}}', DOCS.filter((d) => d.group === 'Manual').map((d) => `- [${d.label}]({{SITE_URL}}${d.href}index.md): ${d.sub}`).join('\n'))
          .replaceAll('{{COMPARISONS}}', comparisons.map((d) => `- [${d.label}]({{SITE_URL}}${d.href}index.md): for ${d.sub}`).join('\n'))
          .replaceAll('{{PAGES}}', pages.join('\n'))
          .replaceAll('{{SITE_URL}}', env.VITE_SITE_URL)
          .replaceAll('{{VERSION}}', env.VITE_KELVIN_VERSION)
          .replaceAll('{{DATE}}', lastChanged([`seo/${fileName}`, '.env']));
        this.emitFile({ type: 'asset', fileName, source });
      }
    },
  };
}

const pages = Object.fromEntries(
  [['main', 'index.html'], ...DOCS.map((d) => [d.href.slice(1, -1), `${d.href.slice(1)}index.html`])]
    .filter(([, file]) => existsSync(file))
    .map(([name, file]) => [name, resolve(import.meta.dirname, file)]),
);

export default defineConfig({
  plugins: [copyMeta(), docsChrome(modified), staticContent(), crawlFiles()],
  build: { target: 'es2022', rollupOptions: { input: pages } },
});
