import rows from '../content/every.json' with { type: 'json' };

const featured = {
  'pcb drc': 'Design rule check',
  'pcb export gerbers': 'Gerber export',
  'sch erc': 'Electrical rule check',
  'pcb drc --refill-zones': 'DRC with zone refill',
  'pcb render': '3D render',
  'pcb export drill': 'Drill files',
  'pcb export pos': 'Pick and place',
  'sch export bom': 'Bill of materials',
  'sch export netlist': 'Netlist export',
  'pcb export odb': 'ODB++ export',
};
export const jobs = Object.keys(featured);
export const jobNames: Record<string, string> = {
  ...featured,
  'board-load': 'Load board',
  'zone-fill': 'Zone fill',
  'sch-load': 'Load schematic',
  'pcb export step': 'STEP export',
  'pcb export ipc2581': 'IPC-2581 export',
  'pcb export pdf': 'Board PDF',
  'pcb export svg': 'Board SVG',
  'pcb export dxf': 'Board DXF',
  'pcb upgrade --force': 'Save board',
  'sch upgrade --force': 'Save schematic',
  'sch upgrade (load only)': 'Open schematic',
  'sch export pdf': 'Schematic PDF',
  'sch export svg': 'Schematic SVG',
  connectivity: 'Rebuild connectivity',
  drc: 'DRC step',
  erc: 'ERC step',
  'start (version)': 'Start the program',
};

type Timed = (typeof rows)[number] & { ratio: number; kicad: number };
export type Peak = { kelvin: number; kicad: number };
export const measured = rows.filter((r): r is Timed => r.ratio !== null && r.kicad !== null);
export const peakJobs = measured.filter((r): r is Timed & { peak: Peak } => Boolean(r.peak));
export const mebibytes = (bytes: number) => Math.round(bytes / 1048576).toLocaleString('en-US');
export const mib = (bytes: number) => mebibytes(bytes) + ' MiB';
export const shorter = (s: number) => Number(s.toPrecision(3)).toString();
export const percentLess = (x: number, y: number) => Math.round(100 * (1 - x / y)) + '%';
export const speedup = (ratio: number) => Number((1 / ratio).toFixed(1)) + '×';

export function largestGainFirst(memory: boolean) {
  return (a: Timed, b: Timed) =>
    memory && a.peak && b.peak ? a.peak.kelvin / a.peak.kicad - b.peak.kelvin / b.peak.kicad : a.ratio - b.ratio;
}
