import copy from '../content/copy.json';
import { el, link, svg, RELEASES, REPO, SPONSOR } from './dom';
import { wordmark } from './nav';
import { icon, OS_ICONS } from './os-icons';
import { detectOs, downloadUrl, type Os } from './release';

export function buildDownload(): HTMLElement {
  const sec = el('section', 'download');
  sec.id = 'download';
  const c = copy.download;
  const os = detectOs();
  const art = el('div', 'signature');
  const canvas = el('canvas', 'slab');
  canvas.dataset.slab = 'download';
  canvas.setAttribute('aria-hidden', 'true');
  art.append(wordmark(), canvas);

  const builds = el('div', 'builds');
  const note = el('p', 'fine');
  const notes: Partial<Record<Os, string>> = c.notes;
  const reset = () => {
    note.textContent = os ? (notes[os] ?? '') : '';
  };
  reset();
  const other = el('div', 'alternative');
  for (const p of c.platforms) {
    const key = p.os.toLowerCase() as Os;
    const primary = os === key;
    const a = link(primary ? 'btn btn--primary btn--lg' : 'os', downloadUrl(p.file), '');
    const name = el('span', '', p.os);
    name.append(' ', el('small', '', p.detail));
    a.append(svg(icon(OS_ICONS[key])), name);
    a.setAttribute('aria-label', `Download for ${name.textContent}`);
    if (primary) builds.append(a);
    else other.append(a);
    a.onfocus = a.onmouseenter = () => {
      note.textContent = notes[key] ?? '';
    };
    a.onblur = a.onmouseleave = reset;
  }
  if (!os) {
    const copyLink = el('button', 'btn btn--primary btn--lg', 'Copy link for desktop');
    copyLink.onclick = async () => {
      const url = location.origin + '/#download';
      try {
        await navigator.clipboard.writeText(url);
        copyLink.textContent = 'Link copied';
      } catch {
        note.textContent = url;
      }
    };
    builds.append(copyLink);
  }
  const links = el('nav', 'resources');
  links.setAttribute('aria-label', 'Project');
  [REPO, RELEASES, SPONSOR].forEach((href, i) => links.append(link('', href, c.more[i])));
  links.append(link('', REPO + '/blob/main/docs/plans/2026-11-16-agent-native-eda.md', 'Architecture'));
  builds.append(other, links, note);
  sec.append(art, el('h2', '', c.h2), builds);
  return sec;
}
