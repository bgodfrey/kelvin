export const lastLayer = 11;
type Point = [x: number, y: number];
export type Track = [x: number, y: number, endX: number, endY: number, width: number, layer: number];
export type Pad = [x: number, y: number, radius: number, bore: number, start: number, end: number];

export function copper() {
  const tracks: Track[] = [];
  const pads: Pad[] = [];
  let side = 0;

  function turn(x: number, y: number): Point {
    switch (side) {
      case 1: return [-y, x];
      case 2: return [-x, -y];
      case 3: return [y, -x];
      default: return [x, y];
    }
  }

  function trace(layer: number, width: number, ...points: Point[]) {
    let start = turn(...points[0]);
    for (const point of points.slice(1)) {
      const end = turn(...point);
      tracks.push([...start, ...end, width, layer]);
      start = end;
    }
  }

  function via(x: number, y: number, r: number, start = 0, end = start) {
    const p = turn(x, y);
    pads.push([...p, r, r * .52, start, start]);
    if (end !== start) {
      pads.push([...p, r * .65, r * .52, start, end], [...p, r, r * .52, end, end]);
    }
  }

  function grid(x: number, y: number, count: number, pitch: number) {
    for (let i = 0; i < count; i++) {
      for (let j = 0; j < count; j++) {
        pads.push([...turn(x + i * pitch, y + j * pitch), pitch * .39, 0, 0, 0]);
      }
    }
  }

  grid(-14, -14, 15, 2);
  for (side = 0; side < 4; side++) {
    grid(25, 25, 6, 2);
    for (let i = -7; i <= 7; i++) {
      const x = i * 2;
      const bend = 23 - Math.abs(i) * .82;
      const p = x + (i < 0 ? -4 : 4);
      trace(0, .68, [x, 14], [x, bend], [p, bend + 4], [p, 36]);
      trace(0, 1.24, [p, 34], [p, 39]);
      trace(0, .66, [p, 39], [p, 41], [p + 2, 43], [p + 2, 46]);
      via(p + 2, 46, .94, 0, i % 5 === 0 ? 2 : 0);
    }
    for (let i = 0; i < 6; i++) {
      const h = 25 + i * 2;
      trace(0, .62, [h, 35], [h, 37.5 + i * .66], [h + 3, 40.5 + i * .66], [h + 3, 46]);
      via(h + 3, 46, 1, 0, i === 3 ? 3 : 0);
      trace(0, .62, [35, h], [41 - i * .66, h], [44 - i * .66, h + 3], [46, h + 3]);
      via(46, h + 3, 1);
    }
    for (let i = 0; i < 6; i++) {
      const x = 19 + i * 1.8;
      trace(0, .6, [x, 7], [x, 16 - i * .68], [x + 5, 21 - i * .68], [37, 21 - i * .68]);
      trace(0, 1.12, [x, 6], [x, 10]);
      trace(0, 1.3, [36, 21 - i * .68], [40, 21 - i * .68]);
    }
    for (let i = 0; i < 4; i++) {
      const x = 19 + i * 4;
      via(x, 1, 1.56);
      via(x, -3, 1.56, 0, i % 2 ? 5 : 0);
    }
    for (const x of [42, 46]) {
      via(x, 46, 1.72, 0, x === 42 ? 1 : 3);
      via(x, 42, 1.72);
    }
    for (let i = 0; i < 4; i++) via(12, i * 4 - 8, .85, 0, 2 + i);
  }

  for (let layer = 1; layer <= lastLayer; layer++) {
    side = layer % 4;
    const offset = (layer * 7) % 17 - 8;
    for (let i = -4; i <= 4; i++) {
      const x = i * 2.1;
      const d = 7 + (layer % 3) * 2;
      const y = 30 + offset - i * .8;
      trace(layer, .8, [x, 30 + offset + 4], [x, y], [x + d, y - d], [x + d, -y + d], [x, -y], [x, -34 - offset]);
      via(x, 34 + offset, .9, layer);
      via(x, -34 - offset, .9, layer);
    }
    for (side = 0; side < 4; side++) {
      const sector = (layer + side) % 4;
      if (sector === 1 && layer % 3 !== 1) {
        for (const x of [-18, -7, 4, 15]) trace(layer, 10, [x, 25], [x, 40]);
        for (let i = 0; i < 3; i++) via(-15 + i * 11, 38, 1.6, layer, Math.min(layer + 2, lastLayer));
      }
      const count = 2 + (layer + side * 2) % 4;
      const dip = 3 + (layer * 3 + sector) % 7;
      const corner = layer % 3 === 0 ? 10 : 4;
      for (let i = 0; i < count; i++) {
        const y = 46 - i * 1.6;
        const x = 21 + (layer % 3) * 4 - i * .75;
        const path: Point[] = [[-28, y], [-x + 8, y], [-x + 8 + dip, y - dip], [x - dip, y - dip]];
        if (layer !== lastLayer && (sector === 0 || sector === 3)) {
          const end = y - dip - 12;
          trace(layer, .68, ...path, [x - dip + 12, end], [x - dip + 12, end - 6]);
          via(x - dip + 12, end - 6, .86, layer);
        } else {
          trace(layer, .68, ...path, [x, y], [y - corner, y], [y, y - corner], [y, 28]);
        }
        if (i === 0) via(-28, y, 1.35, layer, Math.min(layer + 2, lastLayer));
      }
      if (layer % 3 === 0 || layer === lastLayer) {
        trace(layer, .85, [28, 46], [46, 46], [46, 28]);
        trace(layer, .68, [28, 43], [38, 43], [43, 38], [43, 28]);
        via(46, 46, 1.85, layer, layer === 6 ? 9 : layer);
        via(42, 46, 1.35, layer);
        via(46, 42, 1.35, layer);
      }
      if (sector === 2) {
        const path: Point[] = [[-30, 30]];
        for (let i = 0; i < 6; i++) {
          const x = -27 + i * 4.8;
          path.push([x, 30], [x + .7, 30.7], [x + .7, 36], [x + 1.4, 36.7],
            [x + 2.3, 36.7], [x + 3, 36], [x + 3, 30.7], [x + 3.7, 30]);
        }
        trace(layer, .83, ...path, [18, 30], [26, 22], [26, 3]);
        via(-30, 30, 1.2, layer, Math.min(lastLayer, layer + 3));
      }
    }
  }
  return { tracks, pads };
}
