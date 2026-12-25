import json
import math
import os
import sys

import numpy as np

from slab import PENDING, Slab, fillet, meander, offset, rail_lag

FAST = 900.0
HERE = os.path.dirname(os.path.abspath(__file__))


def hroute(x0, y0, x1, y1, xk):
    dy = y1 - y0
    return [(x0, y0), (xk, y0), (xk + abs(dy) * (1 if x1 > x0 else -1), y1), (x1, y1)]


W8 = 9.0


def wire(s, pts, wet, r=10):
    if wet:
        s.rail(pts, w=W8, r=r)
    else:
        s.track(pts, w=W8, dry=True, r=r)


def decor_top_left(s, wet=False):
    kw = dict(dry=not wet)
    for i in range(5):
        y = 86 + i * 16
        yt = 110 + i * 30
        xk = 560 - i * 14
        wire(s, [(-12, y), (xk, y), (xk + (yt - y), yt), (640, yt)], wet)
    s.grid(648, 110, 7, 5, 30, rad=8, **kw)
    for i in range(5):
        y = 110 + i * 30
        yt = 50 + i * 44
        xk = 872 + i * 10
        wire(s, [(832, y), (xk, y), (xk + abs(yt - y), yt), (1012, yt)], wet)
        s.rrect(1004, yt - 10, 24, 20, 3, **kw)


def decor_top_right(s, wet=False):
    kw = dict(dry=not wet)
    s.rrect(1082, 84, 20, 18, 3, **kw)
    wire(s, [(1092, 93), (1118, 93), (1118, 140)] + meander(1118, 140, 1468, 48, 38, lead=0)[1:] + [(1468, 166), (1512, 166)], wet, r=12)
    s.rrect(1506, 157, 20, 18, 3, **kw)


def decor_bottom_left(s, wet=False):
    kw = dict(dry=not wet)
    for i in range(6):
        y = 610 + i * 16
        yt = 742 + i * 26
        xk = 250 - i * 10
        wire(s, [(-12, y), (xk, y), (xk + (yt - y), yt), (392, yt)], wet)
    s.grid(400, 742, 6, 6, 26, rad=7.5, **kw)


def decor_bottom_right(s, wet=False):
    kw = dict(dry=not wet)
    wire(s, [(690, 912), (690, 850), (750, 790), (900, 790)] + meander(900, 790, 1184, 58, 38, lead=0)[1:] + [(1290, 790), (1338, 742), (1404, 742)], wet, r=12)
    s.rrect(1398, 731, 22, 22, 3, **kw)
    for i in range(8):
        s.rrect(1212 + i * 40, 850, 16, 32, 3, **kw)


def intro(mobile=False):
    if mobile:
        s = Slab('intro-m', 900, 1600)
        wx, ww, cy = 150, 600, 800
    else:
        s = Slab('intro', 1600, 900, scale=2.4)
        wx, ww, cy = 320, 960, 450
    hh = ww / 3.2
    wy = cy - hh / 2
    t_feed = 0.25
    feed_end = 0
    for i in range(6):
        y = wy + hh * 0.22 + i * 12
        feed_end = s.track([(-12, y), (s.wordmark_edge(wx, wy, ww, y) + 4, y)], w=8, t0=t_feed + i * 0.012, speed=FAST, grp=1, r=0)
    wm_speed = ww / 1.45
    t_w = feed_end - 0.04
    t_out = t_w + (ww + 30) / wm_speed
    exits = [] if mobile else [[(wx + ww - 30, 406 + i * 16), (1400 - i * 16, 406 + i * 16), (1470 - i * 16, 476 + i * 16), (1612, 476 + i * 16)] for i in range(6)]
    for pts in exits:
        s.track(pts, w=W8, t0=PENDING, grp=2)
    real_h = s.wordmark(wx, wy, ww, t0=t_w, speed=wm_speed, grp=1)
    for i, pts in enumerate(exits):
        x, y = pts[0]
        a = float(s.arr[int(y * s.s), int(x * s.s)])
        t0 = a if a < PENDING else t_out - 0.12 + i * 0.015
        s.track(pts, w=W8, t0=t0, speed=FAST, grp=2, pending=True)
    if not mobile:
        decor_top_left(s)
        decor_top_right(s)
        decor_bottom_left(s)
        decor_bottom_right(s)
    else:
        for i in range(5):
            x = 210 + i * 16
            s.track([(x, -12), (x, 300 + i * 6), (x + 120, 420 + i * 6), (x + 120, 560)], w=W8, dry=True)
        s.grid(520, 240, 6, 8, 30, rad=8, dry=True)
        s.track(meander(120, 1180, 780, 60, 40, lead=20), w=W8, r=12, dry=True)
        s.grid(150, 1300, 8, 5, 30, rad=8, dry=True)
        for i in range(8):
            s.rrect(470 + i * 42, 1330, 16, 34, 3, dry=True)
    s.finish({'t_feed': t_feed, 't_word': t_w, 't_word_end': t_out, 'word': [wx, wy, ww, real_h]})


COPY = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'src', 'content', 'copy.json')))
WARM = 0.001


FEED_X = [24 + 15 * i for i in range(5)]


def feed_out(x_from, y0, i, bottom):
    x = FEED_X[i]
    c = 60 - 8.8 * i
    y = y0 + 15 * i
    return [(x_from, y), (x + c, y), (x, y + c), (x, bottom + 12)]


STEP = [11.0 * (4 - i) for i in range(5)]
FEED_A = [rail_lag(feed_out(252, 1010, i, 1280), lag=STEP[i]) for i in range(5)]
FEED_B = [rail_lag(feed_out(332, 788, i, 1080), lag=STEP[i]) for i in range(5)]


def feed_through(s, lags):
    for x, lag in zip(FEED_X, lags):
        s.rail([(x, -12), (x, s.H + 12)], w=W8, r=0, lag=lag)


def hero():
    s = Slab('hero', 1600, 1280)
    for i in range(10):
        y = 760 + i * 15
        s.rail([(-12, y), (252, y)], w=W8, r=0)
    for i in range(5):
        s.rail(feed_out(252, 1010, i, 1280), w=W8, lag=STEP[i])
    for i in range(7):
        y = 600 + i * 15
        xk = 1500 + i * 15
        s.rail([(1612, y), (xk, y), (xk - 60, y + 60), (1348, y + 60)], w=W8)
    for i in range(5):
        y = 1000 + i * 15
        s.rail([(1612, y), (1348, y)], w=W8, r=0)
    for i in range(4):
        y = 600 + i * 15
        xk = 100 - i * 15
        s.rail([(-12, y), (xk, y), (xk + 60, y + 60), (252, y + 60)], w=W8)
    s.finish({'focus': [0.5, 0.62]})


RACE = {'x': 120, 'span': 380, 'y0': 266, 'pitch': 98, 'kicad_dy': 26, 'kelvin_dy': 50, 'bar': 14}


def speed():
    s = Slab('speed', 1600, 1000)
    rows = COPY['speed']['rows']
    q = RACE
    T0, dur = 0.5, 6.0
    V = q['span'] / dur
    out = []
    for i, r in enumerate(rows):
        y0 = q['y0'] + i * q['pitch']
        lk, lc = q['span'] * r['kelvin'] / r['kicad'], q['span']
        arr = lambda X, Y: T0 + np.maximum(0, X - q['x']) / V
        s.rrect(q['x'], y0 + q['kelvin_dy'], max(lk, 5), q['bar'], 6, grp=1 + 2 * i, arrival=arr)
        s.rrect(q['x'], y0 + q['kicad_dy'], lc, q['bar'], 6, grp=102 + 2 * i, arrival=arr)
        out.append({'kelvin': T0 + lk / V, 'kicad': T0 + lc / V})
    lay = every_layout()
    e = EVERY
    Vc = (lay['ops'][0]['x'] - e['zero']) / 4.4
    one = e['zero'] + lay['plot']['per']
    s.track([(e['zero'], e['kicad_y']), (one, e['kicad_y'])], w=8, grp=100, r=0)
    s.track([(one, e['kicad_y'] + 11), (one, lay['ops'][-1]['y'] + 11)], w=2, dry=True, r=0)
    for o in lay['ops']:
        end = s.track([(e['zero'], o['y']), (o['x'], o['y'])], w=8, t0=T0, speed=Vc, grp=13, r=0)
        s.circle((o['x'], o['y']), 7, t0=end, grp=13)
        o['t'] = round(end, 3)
    json.dump(lay, open(os.path.join(HERE, '..', 'src', 'content', 'every-layout.json'), 'w'), separators=(',', ':'))
    feed_through(s, FEED_A)
    s.finish({'t0': T0, 'dur': dur, 'rows': out, 'race': q, 'chart_end': max(o['t'] for o in lay['ops']), 'ends': [o['t'] for o in lay['ops']], 'focus': [0.0, 0.5]})


def memory():
    H = 840
    s = Slab('memory', 1600, H)
    pair = COPY['memory']['pair']
    big = 440.0
    small = big * math.sqrt(pair['kelvin_mb'] / pair['kicad_mb'])
    T0, dur = 0.5, 3.4
    dmax = math.hypot(big, big / 2)
    bx, by = 1040.0, 200.0
    for i in range(8):
        y = 404 + i * 16
        s.track([(1612, y), (bx + big - 12, y)], w=W8, t0=T0 - 0.16 + i * 0.01, speed=FAST, grp=101, r=0)
    s.rrect(bx, by, big, big, 14, grp=101, arrival=lambda X, Y: T0 + (np.hypot(X - bx - big, Y - 460) / dmax) ** 2 * dur)
    sx, sy = bx - 60 - small, by + big - small
    s.track([(sx + small / 2, H + 12), (sx + small / 2, by + big - 4)], w=W8, t0=T0 - 0.22, speed=FAST, grp=2, r=0)
    s.rrect(sx, sy, small, small, 10, grp=2, arrival=lambda X, Y: T0 + (np.hypot(X - sx - small / 2, Y - by - big) / dmax) ** 2 * dur)
    for c in [(1082, 303), (1304, 285), (1150, 538), (1338, 552), (1228, 417)]:
        s.island(c, 19)
        s.circle(c, 8, t0=0.0, grp=3)
    feed_through(s, FEED_A)
    k_end = T0 + (math.hypot(small / 2, small) / dmax) ** 2 * dur
    s.finish({'t0': T0, 'kicad_done': T0 + dur, 'kelvin_done': k_end, 'small': small, 'sx': sx, 'view': [1090, 420, 900]})


def agents():
    s = Slab('agents', 1600, 830)
    T0, V = 0.5, 230.0
    PITCH, HUMP = 34, 14.0
    rows = [500 + PITCH * r for r in range(8)]
    x0 = 720 + PITCH * 4
    for c in range(5):
        for y in rows:
            s.circle((720 + PITCH * c, y), 8.5, t0=0.0, grp=2)
    dest = [1296 + 20 * r for r in range(8)]
    target = (dest[-1] - x0) + 62.0

    def route(r, n, amp):
        y, x1 = rows[r], dest[r]
        xe = x1 - 36 - (r % 3) * 20
        xs = xe - n * HUMP
        pts = [(x0, y), (xs, y)]
        x, up = xs, True
        for _ in range(n):
            yy = y - amp if up else y + amp
            pts += [(x, yy), (x + HUMP, yy), (x + HUMP, y)]
            x += HUMP
            up = not up
        pts.append((x1, y))
        f = fillet(pts, 5)
        return pts, xs, sum(math.hypot(q[0] - p[0], q[1] - p[1]) for p, q in zip(f[:-1], f[1:]))

    ends, tune, lead = [], [], None
    for r in range(8):
        need = target - (dest[r] - x0)
        n = max(4, math.ceil(need / 15.0))
        amp = 9.0
        for _ in range(8):
            pts, xs, L = route(r, n, amp)
            amp += (target - L) / (2 * n)
        pts, xs, L = route(r, n, amp)
        ends.append(s.track(pts, w=W8, t0=T0, speed=V, grp=1, r=5))
        s.rrect(dest[r] - 4, rows[r] - 10, 26, 20, 3, grp=1, t0=ends[-1])
        tune.append(T0 + (xs - x0) / V)
        if r == 0:
            acc = 0.0
            cum = []
            for p, q in zip(pts[:-1], pts[1:]):
                cum.append([p[0], p[1], acc])
                acc += math.hypot(q[0] - p[0], q[1] - p[1])
            cum.append([pts[-1][0], pts[-1][1], acc])
            lead = {'pts': cum, 't0': T0, 'v': acc / (ends[0] - T0)}
    feed_through(s, FEED_A)
    s.finish({'t0': T0, 'tune': min(tune), 'end': max(ends), 'spread': max(ends) - min(ends), 'lead': lead, 'view': [1090, 620, 860]})


def views():
    s = Slab('views', 1600, 1080)
    for i in range(5):
        x = FEED_X[i]
        y = 573 + (4 - i) * 15
        c = 25 + 8.8 * (4 - i)
        s.rail([(x, -12), (x, y - c), (x + c, y), (332, y)], w=W8, lag=FEED_A[i])
    for i in range(8):
        y = 648 + i * 15
        s.rail([(1612, y), (1268, y)], w=W8, r=0)
    for i in range(5):
        s.rail(feed_out(332, 788, i, 1080), w=W8, lag=STEP[i])
    for i in range(5):
        X = 1390 + i * 15
        yt = 418 + (4 - i) * 15
        s.rail([(X, -12), (X, yt - 50), (X - 50, yt), (1268, yt)], w=W8, lag=STEP[i])
    s.finish({'focus': [0.5, 0.6]})


EVERY_OPS = json.load(open(os.path.join(HERE, '..', 'src', 'content', 'every-ops.json')))
EVERY = {'zero': 1130, 'per': 4.0, 'kicad_y': 276, 'y0': 306, 'pitch': 27.5}


def every_layout():
    rows = json.load(open(os.path.join(HERE, '..', 'src', 'content', 'every.json')))
    e = EVERY
    named = {job for _, jobs in EVERY_OPS for job in jobs}
    assert {r['job'] for r in rows} == named, sorted({r['job'] for r in rows} ^ named)
    ops = []
    for key, jobs in EVERY_OPS:
        mine = [i for i, r in enumerate(rows) if r['job'] in jobs]
        gains = sorted(1 / rows[i]['ratio'] for i in mine if rows[i]['ratio'])
        mid = gains[len(gains) // 2] if len(gains) % 2 else (gains[len(gains) // 2 - 1] + gains[len(gains) // 2]) / 2
        ops.append({'id': key, 'runs': sorted(mine, key=lambda i: -(1 / rows[i]['ratio']) if rows[i]['ratio'] else 1), 'median': round(mid, 2), 'min': round(gains[0], 2), 'max': round(gains[-1], 2)})
    ops.sort(key=lambda o: -o['max'])
    per = min(e['per'], 286 / ops[0]['max'])
    for k, o in enumerate(ops):
        o['y'] = e['y0'] + k * e['pitch']
        o['x'] = round(e['zero'] + o['max'] * per, 1)
    return {'plot': {**e, 'per': round(per, 4) if per < e['per'] else e['per'], 'max': ops[0]['max']}, 'ops': ops}


def palette():
    s = Slab('palette', 1600, 850)
    V = 900.0
    ends = []
    for side in (0, 1):
        for i in range(4):
            ys = 350 + i * 44
            yt = 302 + i * 142
            g = 1 + side * 4 + i
            if side == 0:
                pts = hroute(500, ys, 176, yt, 440 - i * 16)
                pad = (140, yt - 13)
            else:
                pts = hroute(1100, ys, 1424, yt, 1160 + i * 16)
                pad = (1422, yt - 13)
            te = s.track(pts, w=W8, t0=1.0, speed=V, grp=g)
            s.rrect(pad[0], pad[1], 38, 26, 5, t0=te, grp=g)
            ends.append(te)
    feed_through(s, FEED_B)
    s.finish({'ends': ends, 'view': [815, 510, 1420]})


def everything():
    s = Slab('everything', 1200, 800, scale=2.2)
    ends = []

    def pair(span, points, start, speed, width):
        for side in (0, 1):
            route = [(span - x if side else x, y) for x, y in points]
            s.circle(route[0], width * 1.75, t0=start, grp=1)
            finish = s.track(route, w=width, t0=start, speed=speed, grp=1, r=width * 2.25)
            s.circle(route[-1], width * 1.4, t0=finish, grp=1)
            ends.append(finish)

    for i in range(-3, 4):
        outside = 350 + i * 100
        inside = 350 + i * 18
        knee = 152 - 34 * abs(i)
        points = [(18, outside), (knee, outside), (knee + abs(outside - inside), inside), (330, inside)]
        pair(960, points, .16 + .075 * abs(i), 530, 4.6)
    s.wordmark(359, 325, 242, t0=.83, speed=410, grp=1)
    with s.at(1020, 0):
        for i in range(7):
            y = 150 + 100 * i
            x = 27 + 9 * i
            pair(180, [(8, y), (x - 10, y), (x, y - 10), (x, 76)], .12 + .06 * (6 - i), 680, 2.9)
    s.wordmark(1026, 18, 168, t0=.92, speed=295, grp=1)
    s.finish({'end': max(ends) + .42, 'view': [480, 350, 960], 'compact': [1110, 400, 180]})


def opensrc():
    s = Slab('open', 1600, 560)
    s.grid(1090, 250, 12, 6, 30, rad=8.5, t0=0.0, grp=0)
    for i in range(6):
        y = 250 + i * 30
        yb = 460 + i * 13
        xk = 1050 - i * 20
        s.rail([(1090, y), (xk, y), (xk - 24, y + 24), (xk - 24, yb - 20), (xk - 44, yb), (-12, yb)], w=W8)
    for i in range(6):
        y = 250 + i * 30
        s.rail([(1420, y), (1612, y)], w=W8, r=0)
    s.finish({'view': [1100, 360, 1000]})


def download():
    s = Slab('download', 1600, 900)
    wx, ww = 360, 880
    hh = ww / 3.2
    wy = 360 - hh / 2
    for i in range(6):
        y = wy + hh * 0.22 + i * 12
        feed_end = s.track([(-12, y), (s.wordmark_edge(wx, wy, ww, y) + 4, y)], w=8, t0=0.25 + i * 0.012, speed=FAST, grp=1, r=0)
    wm_speed = ww / 1.45
    t_w = feed_end - 0.04
    s.wordmark(wx, wy, ww, t0=t_w, speed=wm_speed, grp=1)
    t_out = t_w + (ww + 30) / wm_speed
    for i in range(6):
        y0 = wy + hh * 0.36 - 9 + i * 16
        xk = 1420 - i * 16
        s.track([(wx + ww - 30, y0), (xk, y0), (xk + 60, y0 + 60), (1612, y0 + 60)], w=W8, t0=t_out - 0.12 + i * 0.015, speed=FAST, grp=1)
    with s.at(-60, -30):
        decor_top_left(s, wet=True)
    with s.at(30, -30):
        decor_top_right(s, wet=True)
    with s.at(-250, -70):
        decor_bottom_left(s, wet=True)
    s.finish({'view': [800, 360, 1000], 'end': t_out + 0.4})


SCENES = {'intro': lambda: intro(False), 'intro-m': lambda: intro(True), 'hero': hero, 'speed': speed, 'memory': memory, 'agents': agents, 'views': views, 'palette': palette, 'everything': everything, 'open': opensrc, 'download': download}

if __name__ == '__main__':
    names = sys.argv[1:] or list(SCENES)
    for n in names:
        SCENES[n]()
