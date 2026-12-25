import copy from '../content/copy.json';
import { el, link } from './dom';
import { jobNames, jobs, largestGainFirst, mib, measured, peakJobs, percentLess, shorter, speedup } from './jobs';

function comparison(unit: (value: number) => string, label: string) {
  const chart = el('div', 'comparison');
  const figure = el('span', 'copper');
  const heading = el('h3');
  heading.append(figure, ' ' + label);
  chart.append(heading);
  const lanes = ['Kelvin', 'KiCad 10'].map((name) => {
    const lane = el('div', 'lane');
    const rail = el('div', 'lane-rail');
    const bar = el('i');
    const value = el('span');
    rail.append(bar);
    lane.append(el('span', '', name), rail, value);
    chart.append(lane);
    return { bar, value };
  });
  return {
    chart,
    update(gain: string, kelvin: number, kicad: number) {
      figure.textContent = gain;
      lanes[0].bar.style.transform = 'scaleX(' + kelvin / kicad + ')';
      lanes[0].value.textContent = unit(kelvin);
      lanes[1].value.textContent = unit(kicad);
    },
  };
}

export function buildSpeed(): HTMLElement {
  const sec = el('section', 'chapter');
  sec.id = 'speed';
  const header = el('div', 'bench-head');
  const select = el('select', 'board-select');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  select.setAttribute('aria-label', 'Benchmark board');
  for (const [id, board] of Object.entries(copy.every.boards)) {
    if (jobs.every((job) => peakJobs.some((r) => r.board === id && r.job === job)))
      select.add(new Option(board.replace(' baseboard', ''), id));
  }
  const lower = peakJobs.filter((r) => r.peak.kelvin < r.peak.kicad).length;
  const intro = el(
    'p',
    'lead',
    `Kelvin used less memory than KiCad in ${lower === peakJobs.length ? 'all ' + lower : lower + ' of ' + peakJobs.length} peak memory tests.`,
  );
  const title = el('h2', '', copy.speed.h2);
  header.append(intro, select);
  const bench = el('div', 'bench');
  const stage = el('div', 'bench-result');
  const name = el('p', 'bench-name');

  const speed = comparison((seconds) => shorter(seconds) + ' s', 'faster');
  const ram = comparison(mib, 'less memory');
  ram.chart.id = 'memory';
  stage.append(name, speed.chart, ram.chart);
  stage.setAttribute('aria-live', 'polite');
  stage.setAttribute('aria-atomic', 'true');

  const picker = el('div', 'job-picker');
  const key = el('div', 'job-key');
  const bySpeed = el('button', '', 'Speedup');
  const byMemory = el('button', '', 'Less RAM');
  bySpeed.setAttribute('aria-label', 'Speedup, sort by largest gain');
  byMemory.setAttribute('aria-label', 'Less RAM, sort by largest memory saving');
  key.append(el('span', '', 'Job'), bySpeed, byMemory);
  const list = el('div', 'job-list');
  list.setAttribute('role', 'radiogroup');
  list.setAttribute('aria-label', 'Compare speed and peak memory by job');
  picker.append(key, list);

  let selected = jobs[0];
  let memoryFirst = false;
  let results: typeof peakJobs;
  const activate = (index: number) => {
    const row = results[index];
    const changed = name.textContent !== '' && name.textContent !== jobNames[row.job];
    selected = row.job;
    buttons.forEach(({ button }, i) => {
      button.tabIndex = i === index ? 0 : -1;
      button.setAttribute('aria-checked', String(i === index));
    });
    name.textContent = jobNames[row.job];
    speed.update(speedup(row.ratio), row.kelvin, row.kicad);
    ram.update(percentLess(row.peak.kelvin, row.peak.kicad), row.peak.kelvin, row.peak.kicad);
    if (changed && !reduced.matches) {
      for (const text of stage.querySelectorAll('.bench-name, h3, .lane span:last-child')) {
        text.getAnimations().forEach((a) => a.cancel());
        text.animate(
          [
            { opacity: 0.48, transform: 'translateY(4px)' },
            { opacity: 1, transform: 'none' },
          ],
          { duration: 230, easing: 'cubic-bezier(.23,1,.32,1)' },
        );
      }
    }
  };
  const buttons = jobs.map((_, i) => {
    const button = el('button', 'job');
    button.setAttribute('role', 'radio');
    button.style.setProperty('--row', String(i));
    const time = el('span', 'relative-speed');
    const memory = el('span', 'relative-ram');
    const exact = el('small');
    exact.setAttribute('aria-hidden', 'true');
    const label = el('span');
    button.append(label, time, memory, exact);
    button.onclick = () => activate(i);
    button.onkeydown = (e) => {
      const n = jobs.length;
      const next = {
        ArrowUp: (i + n - 1) % n,
        ArrowLeft: (i + n - 1) % n,
        ArrowDown: (i + 1) % n,
        ArrowRight: (i + 1) % n,
        Home: 0,
        End: n - 1,
      }[e.key];
      if (next === undefined) return;
      e.preventDefault();
      activate(next);
      buttons[next].button.focus();
    };
    list.append(button);
    return { button, label, time, memory, exact };
  });
  const compare = () => {
    bySpeed.setAttribute('aria-pressed', String(!memoryFirst));
    byMemory.setAttribute('aria-pressed', String(memoryFirst));
    results = peakJobs
      .filter((r) => r.board === select.value && jobs.includes(r.job))
      .sort(largestGainFirst(memoryFirst));
    results.forEach(({ job, peak, ratio, kelvin, kicad }, i) => {
      const { button, label, time, memory, exact } = buttons[i];
      label.textContent = jobNames[job];
      exact.replaceChildren(
        el('span', '', 'Kelvin ' + shorter(kelvin) + ' s · ' + mib(peak.kelvin)),
        el('span', '', 'KiCad ' + shorter(kicad) + ' s · ' + mib(peak.kicad)),
      );
      time.textContent = speedup(ratio);
      memory.textContent = percentLess(peak.kelvin, peak.kicad);
      button.setAttribute(
        'aria-label',
        jobNames[job] + ', ' + time.textContent + ' faster, ' + memory.textContent + ' less peak memory',
      );
    });
    activate(results.findIndex((row) => row.job === selected));
  };
  bySpeed.onclick = byMemory.onclick = (event) => {
    const next = event.currentTarget === byMemory;
    if (next === memoryFirst) return;
    memoryFirst = next;
    compare();
    if (!reduced.matches) {
      list.animate(
        [
          { opacity: 0.5, transform: 'translateY(4px)' },
          { opacity: 1, transform: 'none' },
        ],
        { duration: 210, easing: 'ease-out' },
      );
    }
  };
  select.onchange = compare;
  compare();
  const note = el('div', 'bench-note');
  const method = el('details', 'method');
  const idle = copy.memory.pair;
  const timedSteps = measured.filter((r) => r.kind === 'phase').length;
  const estimates = measured.filter((r) => r.kind === 'derived').length;
  method.append(
    el('summary', 'toggle', 'How we measured'),
    el(
      'p',
      'fine',
      'We compared Kelvin with KiCad 10.0.8 on Windows using an Intel Core i9-13900K. Times are medians of three runs after a warm-up. The ' +
        measured.length +
        ' timings include ' +
        peakJobs.length +
        ' full commands, ' +
        timedSteps +
        ' timed steps and ' +
        estimates +
        ' steps with estimated KiCad times. Two incomplete runs are excluded.',
    ),
    el(
      'p',
      'fine',
      'The ten jobs above compare peak memory for full commands. With the Jetson board open and idle, Kelvin used ' +
        idle.kelvin_mb +
        ' MiB and KiCad used ' +
        idle.kicad_mb +
        ' MiB, a ' +
        percentLess(idle.kelvin_mb, idle.kicad_mb) +
        ' reduction.',
    ),
  );
  note.append(method, link('under', '/speed/', 'All ' + measured.length + ' benchmarks'));
  bench.append(stage, picker);
  sec.append(title, header, bench, note);
  return sec;
}
