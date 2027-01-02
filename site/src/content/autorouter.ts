export const routers = ['Kelvin', 'Freerouting'];
export const boards = 1142;
export const checks = [
  { label: 'Fully connected', counts: [862, 498] },
  { label: 'Connected, no new errors', counts: [845, 235] },
  { label: 'Connected, zero errors', counts: [189, 92] },
];
export const session = { label: 'Freerouting session check', counts: [12, 966] };
export const csv = '/benchmark.csv';
export const method = '/autorouter/#pcbench';
export const total = boards.toLocaleString('en-US');
export const percent = (count: number) => (100 * count / boards).toFixed(1) + '%';

const [kelvin, freerouting] = checks[1].counts;
export const multiple = (kelvin / freerouting).toFixed(1) + '×';
export const headline = ' as many boards passed in KiCad.';
export const lead = `We ran both autorouters on all ${total} PCBench boards with a 20-minute limit per board. KiCad found no open connections or new errors on ${kelvin} boards routed by Kelvin and ${freerouting} routed by Freerouting.`;
export const note = `KiCad checks the copper after refilling zones on the original board. Freerouting checks imported sessions against the DSN file. On that check, Freerouting passed ${session.counts[1]} boards and Kelvin passed ${session.counts[0]}.`;
