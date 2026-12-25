import copy from './src/content/copy.json' with { type: 'json' };
import rows from './src/content/every.json' with { type: 'json' };
import { jobNames, largestGainFirst, measured, mebibytes, peakJobs, percentLess, shorter, speedup } from './src/ui/jobs.ts';

const boards: Record<string, string> = copy.every.boards;

function table(memory: boolean) {
  const body = [...(memory ? peakJobs : measured)].sort(largestGainFirst(memory)).map((r) => {
    const label = jobNames[r.job] ?? r.job;
    const board = boards[r.board];
    const kind = r.kind === 'derived' ? ' · Estimate' : r.kind === 'phase' ? ' · Timed step' : '';
    const [kelvin, kicad, gain, unit] = memory && r.peak
      ? [mebibytes(r.peak.kelvin), mebibytes(r.peak.kicad), percentLess(r.peak.kelvin, r.peak.kicad), 'MiB']
      : [shorter(r.kelvin), shorter(r.kicad), speedup(r.ratio), 's'];
    return `<tr data-kind="${r.kind}" data-board="${board}" data-job="${label}">
<th scope="row">${label}<small>${board}${kind}</small></th>
<td>${kelvin}<span class="metric-unit"> ${unit}</span></td>
<td>${kicad}<span class="metric-unit"> ${unit}</span></td><td>${gain}</td></tr>`;
  });
  return `<table aria-label="${memory ? 'Peak memory in MiB' : 'Elapsed time in seconds'}">
<thead><tr><th scope="col">Job</th><th scope="col">Kelvin</th><th scope="col">KiCad 10</th><th scope="col" aria-sort="descending">${memory ? 'Less RAM' : 'Speedup'}</th></tr></thead>
<tbody>${body.join('')}</tbody></table>`;
}

export function benchmarks() {
  return `<p class="benchmark-count" aria-live="polite">Times in seconds and peak memory in MiB. Each table is sorted by the largest gain.</p>
<div class="figure-tools benchmark-tools">
<select aria-label="Measure"><option>Command time</option><option>Peak memory</option><option>All timings</option></select>
<select aria-label="Board"><option>All boards</option>${Object.values(boards).map((name) => `<option>${name}</option>`).join('')}</select>
<select aria-label="Job"><option>All jobs</option></select>
<a href="#method">Method</a></div>
<div class="all-results" tabindex="0" role="region" aria-label="Benchmark results">${table(false)}${table(true)}</div>
<details><summary>${copy.every.failed.length} incomplete comparisons</summary>${copy.every.failed.map((s) => `<p>${s}</p>`).join('')}</details>
<p><a href="/speed/benchmarks.csv" download>Download all ${rows.length} results as CSV</a></p>`;
}

export function benchmarkCsv() {
  const headings = ['Job', 'Board', 'Kind', 'KiCad seconds', 'Kelvin seconds', 'KiCad peak bytes', 'Kelvin peak bytes', 'KiCad status'];
  const data = rows.map((r) => [r.job, boards[r.board], r.kind, r.kicad, r.kelvin, r.peak?.kicad, r.peak?.kelvin, r.status]);
  return [headings, ...data].map((row) => row.map((v) =>
    typeof v === 'string' ? `"${v.replaceAll('"', '""')}"` : v).join(',')).join('\r\n') + '\r\n';
}
