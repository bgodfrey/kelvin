import '@fontsource-variable/schibsted-grotesk/wght.css';
import '@fontsource-variable/red-hat-mono/wght.css';
import './styles/tokens.css';
import './styles/base.css';
import './styles/stage.css';
import './styles/sections.css';
import './styles/home.css';
import './styles/polish.css';
import './styles/cta.css';
import './styles/copper.css';
import './styles/performance.css';
import './styles/autorouter.css';
import './styles/views.css';
import copy from './content/copy.json';
import { buildIntro, initIntro } from './ui/intro';
import { buildNav } from './ui/nav';
import { mountSlabs } from './slab';
import { watchSections } from './ui/thermo';
import { buildHero } from './ui/hero';
import { buildSpeed } from './ui/speed';
import { buildAgents } from './ui/agents';
import { buildAutorouter } from './ui/autorouter';
import { buildViews } from './ui/views';
import { buildEverything } from './ui/everything';
import { buildPalette } from './ui/palette';
import { buildOpen } from './ui/open';
import { buildFaq } from './ui/faq';
import { buildDownload } from './ui/download';
import { trackSections } from './ui/seen';

document.title = copy.meta.title;

const app = document.getElementById('app') as HTMLElement;
const main = document.createElement('main');
main.append(
  buildHero(),
  buildSpeed(),
  buildAgents(),
  buildAutorouter(),
  buildViews(),
  buildPalette(),
  buildEverything(),
  buildOpen(),
  buildFaq(),
  buildDownload(),
);
app.replaceChildren(buildIntro(), buildNav(), main);
watchSections();
trackSections(main.querySelectorAll(':scope > section[id]'));

initIntro();
mountSlabs();

if (!window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
  const arrive = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        e.target.classList.add('is-in');
        arrive.unobserve(e.target);
      }
    },
    { rootMargin: '0px 0px -10% 0px' },
  );
  for (const sec of main.querySelectorAll('.chapter > h2, .bench, .tokens, .pal, .heart')) {
    sec.classList.add('will-arrive');
    arrive.observe(sec);
  }
}
