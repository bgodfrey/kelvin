import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { renderDocument } from './manual.mjs';
import { comparisonPath } from '../src/content/compare.ts';

const topics = {
  Allegro: 'Review a Cadence BRD file',
  'Altium Designer': 'Open PcbDoc and SchDoc files',
  CADSTAR: 'Import CPA and CSA archives',
  CircuitMaker: 'Edit a CMPcbDoc offline',
  CircuitStudio: 'Convert a CSPcbDoc board',
  EAGLE: 'Move XML boards and schematics',
  EasyEDA: 'Edit JSON projects offline',
  'EasyEDA Pro': 'Import EPRO and ZIP archives',
  Fabmaster: 'Inspect a manufacturing export',
  gEDA: 'Import PCB and SCH files',
  LTspice: 'From ASC schematic to PCB',
  'P-CAD': 'Recover an ASCII board',
  PADS: 'Import Layout and Logic files',
  'SolidWorks PCB': 'Recover a SWPcbDoc layout',
};

const { everything } = JSON.parse(readFileSync('src/content/copy.json', 'utf8'));

for (const editor of Object.keys(everything.importers)) {
  const folder = comparisonPath(editor).slice(1, -1);
  const file = `${folder}.md`;
  const source = readFileSync(file, 'utf8');
  const [heading, lead] = source.split('\n\n');
  if (!topics[editor]) throw new Error(`Missing comparison title for ${editor}`);
  const title = `${heading.slice(2)} | ${topics[editor]}`;
  const description = lead.replaceAll('`', '');
  const html = renderDocument(source, title, description, `site/${file}`, `/${folder}/index.md`);
  mkdirSync(folder, { recursive: true });
  writeFileSync(`${folder}/index.html`, html);
}
