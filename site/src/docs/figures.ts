const diagram = (label: string, body: string, height = 320) =>
  `<svg class="drawing" viewBox="0 0 780 ${height}" role="img" aria-label="${label}" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" stroke-linecap="round">${body}</svg>`;
const keys = (entries: string[][]) =>
  `<div class="key-steps">${entries.map(([key, label]) => `<span><kbd>${key}</kbd> ${label}</span>`).join('')}</div>`;
const divider = diagram(
  'Voltage divider with the midpoint wired to OUT',
  `
<path d="M335 44H385V90M385 139V199M385 248V280M364 280H406M371 288H399M379 296H391"/>
<rect x="374" y="90" width="22" height="49"/><rect x="374" y="199" width="22" height="49"/>
<path class="cu" d="M385 168H548M548 154V182" stroke-width="4"/><circle class="cu" cx="385" cy="168" r="5" fill="currentColor"/>
<text x="261" y="51">+3.3 V</text><text x="414" y="122">R1</text><text x="414" y="232">R2</text><text x="562" y="176" class="cu">OUT</text>`,
);
const pins = [95, 170, 245]
  .map((y) => [152, 635].map((x) => `<circle cx="${x}" cy="${y}" r="17"/><circle cx="${x}" cy="${y}" r="8"/>`).join(''))
  .join('');
const route = diagram(
  'A trace from J1 to J2 with two 45 degree corners',
  `
<g stroke="#aaa"><rect x="118" y="59" width="68" height="222" rx="14"/><rect x="601" y="59" width="68" height="222" rx="14"/>${pins}</g>
<text x="138" y="40">J1</text><text x="619" y="40">J2</text>
<path class="cu" d="M152 95H309L384 170H635" stroke-width="9"/><path stroke="#999" d="M309 95H438M384 52V259" stroke-dasharray="3 7"/>
<path d="M350 95Q350 113 338 124"/><text x="356" y="122">45°</text>
<circle cx="384" cy="170" r="6" fill="white"/><path d="M389 165L458 96H558"/><text x="463" y="83">Corner</text>`,
);
const layers = diagram(
  'Copper tracks, silkscreen and drill holes',
  `
<defs><g id="pads">${[54, 103, 152, 201, 250, 299].map((x) => `<circle cx="${x}" cy="32" r="8"/><circle cx="${x}" cy="147" r="8"/>`).join('')}</g></defs>
${['Drill · .drl', 'Silkscreen · .gbr', 'Copper · .gbr']
  .map(
    (
      label,
      i,
    ) => `<g transform="translate(66 ${289 - i * 96})"><g transform="matrix(1 -.18 .6 .76 0 0)" stroke="${i === 2 ? '#c84e0b' : '#858587'}">
<rect width="360" height="182" rx="11" fill="#fff" fill-opacity=".84"/>
${i === 1 ? '<rect x="70" y="67" width="230" height="48"/><path d="M112 68V115M225 68V115M27 17H325V160H27Z"/><text x="139" y="99">U1</text>' : `<use href="#pads"/>`}
${i === 2 ? '<path d="M54 40V85L103 134V139M103 40V74L152 123V139M152 40V64L201 113V139M201 40V58L250 107V139M250 40V50L299 99V139" stroke-width="6"/>' : ''}</g>
<path class="cu" d="M416 10H505"/><text x="521" y="18">${label}</text></g>`,
  )
  .join('')}`,
  450,
);
export const figures: Record<string, string> = {
  manual: `<button class="find-doc">Search the manual</button><nav class="start-path" aria-label="Design workflow">
  <a href="/manual/schematic/" aria-labelledby="draw-label" aria-describedby="divider"><img id="divider" src="/docs/schematic.svg" alt="A 3.3 V voltage divider with OUT between R1 and R2"><span id="draw-label">Draw a schematic</span></a>
  <a href="/manual/board/" aria-labelledby="route-label" aria-describedby="traces"><img id="traces" src="/docs/layout.svg" alt="Copper traces connecting R1 and R2 to the board connectors"><span id="route-label">Route a board</span></a>
  <a href="/manual/fabrication/" aria-labelledby="fab-label" aria-describedby="layers"><img id="layers" src="/docs/fabrication.svg" alt="Copper, silkscreen and drill holes shown as separate layers"><span id="fab-label">Send to fab</span></a></nav>
  <nav class="key-steps" aria-label="More guides"><a href="/manual/keyboard-shortcuts/">Keyboard shortcuts</a><a href="/manual/ai/">Work with an agent</a><a href="/manual/command-line/">Command line</a></nav>`,
  window: keys([
    ['Alt + L', 'Layers'],
    ['Alt + I', 'Properties'],
    ['Alt + C', 'Checks'],
  ]),
  schematic:
    divider +
    keys([
      ['A', 'Place a symbol'],
      ['W', 'Draw a wire'],
      ['End', 'Finish'],
    ]),
  board:
    route +
    keys([
      ['X', 'Start a track'],
      ['Click', 'Place a corner'],
      ['End', 'Finish'],
    ]),
  checks:
    `<p class="doc-lead">A clearance violation means two items are closer than the rule allows.</p>` +
    diagram(
      'Example clearance violation. The gap is 0.15 mm and must be at least 0.20 mm.',
      `
  <path d="M0 184H407L497 94H780" stroke-width="22" class="cu"/><path d="M0 235H426L516 145H780" stroke-width="22" stroke="#c6c6c8"/>
  <path d="M326 195V224M318 201L326 195L334 201M318 218L326 224L334 218M326 170L252 96H65" stroke="#ac2811"/>
  <text x="66" y="52">Gap 0.15 mm</text><text x="66" y="81">Minimum 0.20 mm</text>`,
      290,
    ) +
    keys([['Alt + C', 'Show Checks']]),
  fabrication: layers + '<a href="#inspect-gerbers">Inspect the Gerbers</a>',
  ai: '<p class="doc-lead">Review a proposed edit before it changes the open board.</p><img class="review" src="/docs/review.webp" width="1440" height="706" alt="An agent proposes setting U1 to do not populate. Reject and Accept appear on the board."><a href="/mcp/">Connect your agent</a>',
};
