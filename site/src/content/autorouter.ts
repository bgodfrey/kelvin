type Result = [open: number, errors: number];

function board(name: string, layers: number, connections: number, kelvin: Result, freerouting: Result) {
  const runs = [kelvin, freerouting].map(([open, errors]) => {
    const joined = connections - open;
    const percent = Math.floor(1000 * joined / connections) / 10;
    return { open, errors, percent, fraction: joined / connections };
  });
  return { name, layers, connections, runs };
}

export const boards = [
  board('VME-WREN', 12, 3745, [621, 0], [1998, 201]),
  board('Jetson AGX Thor', 10, 2347, [2, 0], [2071, 0]),
  board('Video', 4, 1345, [0, 0], [147, 0]),
  board('Tiny Tapeout', 4, 352, [0, 0], [20, 0]),
  board('ColdFire Xilinx', 4, 478, [0, 0], [1, 0]),
  board('One-Air-Max', 4, 316, [0, 0], [11, 11]),
  board('CM5 Minima', 6, 208, [0, 0], [0, 4]),
  board('RoyalBlue54L Feather', 8, 146, [0, 0], [11, 0]),
  board('KiCad #8909', 4, 296, [0, 0], [3, 13]),
  board('KiCad #22475', 4, 95, [0, 0], [6, 1]),
  board('KiCad #14559', 4, 240, [0, 0], [6, 22]),
  board('KiCad #5102', 4, 132, [0, 0], [0, 1]),
  board('KiCad #11814', 4, 244, [0, 0], [0, 0]),
  board('KiCad #22826', 6, 147, [0, 0], [27, 1]),
  board('Connect', 4, 182, [0, 0], [0, 0]),
  board('KiCad #6039', 4, 89, [0, 0], [1, 4]),
  board('KiCad #25101', 4, 89, [0, 0], [1, 1]),
  board('Multichannel mixer', 2, 173, [0, 0], [0, 1]),
  board('StickHub', 2, 128, [0, 0], [0, 11]),
  board('PIC programmer', 2, 86, [0, 0], [0, 0]),
  board('Sonde Xilinx', 2, 48, [0, 0], [0, 0]),
];

export const routers = ['Kelvin', 'Freerouting'] as const;
export const metrics = ['Autorouter', 'Boards finished', 'Avg. routed', 'New KiCad errors'];
export const scores = routers.map((name, index) => {
  const runs = boards.map((board) => board.runs[index]);
  const note = name === 'Kelvin' ? '0.2.4' : 'best run per board';
  const finished = runs.filter(({ open, errors }) => open === 0 && errors === 0).length;
  const errors = runs.reduce((sum, run) => sum + run.errors, 0);
  const mean = runs.reduce((sum, run) => sum + run.fraction, 0) / runs.length;
  return { name, note, finished, average: (100 * mean).toFixed(1), errors };
});

export const multiple = scores[0].finished / scores[1].finished + '×';
export const headline = ' as many boards as Freerouting.';
export const lead = `Kelvin’s autorouter finished ${scores[0].finished} of ${boards.length} boards with no new KiCad errors. Freerouting finished ${scores[1].finished}.`;
export const examples = boards.filter(({ layers }) => layers >= 8).reverse();
