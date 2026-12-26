import TurndownService from 'turndown';
import { gfm } from 'turndown-plugin-gfm';

const service = new TurndownService({ headingStyle: 'atx', codeBlockStyle: 'fenced', bulletListMarker: '-' });
service.use(gfm);
service.remove(['script', 'style', 'button', 'select', 'svg']);
service.addRule('chrome', { filter: (node) => /\b(doc-pager|h-anchor|term-head)\b/.test(node.className ?? ''), replacement: () => '' });
service.addRule('detail', { filter: 'small', replacement: (content) => ` (${content.trim()})` });
service.addRule('fact', { filter: 'dt', replacement: (content) => `\n- **${content.trim()}:** ` });
service.addRule('fact value', { filter: 'dd', replacement: (content) => `${content.trim().replace(/\s*\n+\s*/g, ' ')}\n` });

export function pageMarkdown(html, site, path) {
  const main = html.match(/<main id="doc"[\s\S]*?<\/main>/)?.[0];
  if (!main) throw new Error('page has no main content');
  const prompt = /<span class="p">[^<]*<\/span>/g;
  const copyable = main.replace(/<pre>[\s\S]*?<\/pre>/g, (block) =>
    block.split('\n').every((line) => line.includes('class="p"')) ? block.replace(prompt, '') : block);
  return service.turndown(copyable).replace(/\]\(\//g, `](${site}/`).replace(/\]\(#/g, `](${site}${path}#`).trim() + '\n';
}
