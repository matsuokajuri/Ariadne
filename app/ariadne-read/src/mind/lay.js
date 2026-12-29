// 在 Edge 里跑：量出每个主题多大，排开，连线，再照图的大小定纸张。
'use strict';
const GAP = 14, STEP = 46, EDGE = 32;
const PALETTE = ['#e0563f', '#f0a02c', '#3a9f6b', '#2f8fd0', '#7a63d8', '#d0568f'];
const notes = [];

function make(tag, name, text) {
  const e = document.createElement(tag);
  if (name) e.className = name;
  if (text != null) e.textContent = text;
  return e;
}

// 深的底色上用白字。
function dark(c) {
  if (!/^#[0-9a-f]{6}/i.test(c)) return false;
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
  return r * 0.299 + g * 0.587 + b * 0.114 < 150;
}

// 一个主题的样子；`tint` 是它那一支的颜色。
function draw(t, depth, sheet, box, tint) {
  const usual = sheet.usual[Math.min(depth, 2)];
  const s = { ...usual, ...(t.s || {}) };
  const e = make('div', 't d' + Math.min(depth, 2));
  e.dir = 'auto';
  t.colour = (t.s && t.s.line) || tint;
  t.shape = s.shape || (depth < 2 ? 'round' : s.fill ? 'round' : 'under');
  let fill = s.fill || (depth == 0 ? '#2f4b6e' : '');
  if (!fill && depth == 1) {
    // 没说颜色的第一层：用这一支的颜色，淡一些。
    fill = `color-mix(in srgb, ${t.colour} 16%, white)`;
  }
  if (depth > 1 || s.shape) e.classList.add(t.shape);
  if (fill && t.shape != 'under') e.style.background = fill;
  if (t.shape != 'under' && t.shape != 'none' && depth) e.style.borderColor = t.colour;
  e.style.color = s.ink || (fill && dark(fill) ? '#fff' : '');
  if (s.size) e.style.fontSize = s.size + 'px';
  if (s.bold != null) e.style.fontWeight = s.bold ? 700 : 400;
  if (s.italic) e.style.fontStyle = 'italic';
  if (s.strike) e.style.textDecoration = 'line-through';
  for (const c of t.c || []) e.append(make('span', 'c', c));
  if (t.p && PICTURES[t.p[0]]) {
    const i = make('img');
    i.src = PICTURES[t.p[0]];
    if (t.p[1] > 0) i.style.width = Math.min(t.p[1], 380) + 'px';
    e.append(i);
  }
  for (const [sign, back] of t.m || []) {
    const m = make('span', back && back[0] != '=' ? 'm n' : 'm', sign);
    if (back) m.style[back[0] == '=' ? 'color' : 'background'] = back.replace('=', '');
    e.append(m);
  }
  if (t.h) {
    const a = make('a', '', t.t || t.h);
    a.href = t.h;
    e.append(a);
  } else {
    e.append(t.t || '');
  }
  if (t.n) {
    notes.push([t.t, t.n]);
    e.append(make('sup', '', notes.length));
  }
  if (t.l) {
    e.append(make('br'));
    for (const l of t.l) e.append(make('span', 'l', l));
  }
  box.append(e);
  t.e = e;
  t.d = depth;
  (t.k || []).forEach((k, i) => {
    const c = depth ? t.colour : sheet.palette[i % sheet.palette.length];
    draw(k, depth + 1, sheet, box, c);
  });
  for (const u of t.u || []) draw(u[2], Math.max(depth + 1, 2), sheet, box, t.colour);
}

function* all(t) {
  yield t;
  for (const k of t.k || []) yield* all(k);
  for (const u of t.u || []) yield* all(u[2]);
}

function measure(t) {
  for (const n of all(t)) [n.w, n.h] = [n.e.offsetWidth, n.e.offsetHeight];
}

const frames = (t) => (t.f || []).length ? 16 : 0;

// 往一边长的：给出这一支有多高、多宽，和每个主题相对这一支左上角的位置（往左长的，过后再翻）。
function side(t, kids = t.k || []) {
  const pad = frames(t);
  let high = 0, wide = 0;
  const spots = [];
  for (const k of kids) {
    const s = side(k);
    if (spots.length) high += GAP;
    spots.push([k, high + pad]);
    high += s.high + pad * 2;
    wide = Math.max(wide, s.wide);
  }
  // 概要：括号后面再接一支。
  let more = 0;
  for (const u of t.u || []) {
    if (!kids.includes((t.k || [])[u[0]])) continue;
    more = Math.max(more, side(u[2]).wide + 40);
  }
  const whole = Math.max(high, t.h);
  t.box = {
    high: whole, wide: t.w + (kids.length ? STEP + pad + wide + more : 0), kids: wide,
    top: (whole - high) / 2, spots, pad,
  };
  return t.box;
}

// `to` 是 1 往右，-1 往左；`x` 是这一支靠近中心的那一边。
function put(t, x, y, to) {
  const b = t.box;
  t.x = to > 0 ? x : x - t.w;
  t.y = y + (b.high - t.h) / 2;
  t.to = to;
  spread(t, x + to * (t.w + STEP + b.pad), y, to);
}

function spread(t, x, y, to) {
  const b = t.box;
  for (const [k, at] of b.spots) put(k, x, y + b.top + at, to);
  const own = t.k || [];
  for (const u of t.u || []) {
    const part = own.slice(u[0], u[1] + 1).filter((k) => b.spots.some((s) => s[0] == k));
    if (!part.length) continue;
    const top = Math.min(...part.map((k) => k.at0));
    const end = Math.max(...part.map((k) => k.at1));
    const edge = x + to * (b.kids + 12);
    const mid = (top + end) / 2;
    put(u[2], edge + to * 28, mid - u[2].box.high / 2, to);
    u.line = [edge, top, end, to];
  }
  [t.at0, t.at1] = [y, y + b.high];
}

// 往下长的组织结构图。
function down(t) {
  const kids = t.k || [];
  let wide = 0;
  for (const k of kids) {
    down(k);
    k.at = wide;
    wide += k.wide + GAP * 1.6;
  }
  wide = Math.max(0, wide - GAP * 1.6);
  t.inner = wide;
  t.wide = Math.max(t.w, wide);
}

function hang(t, x, y) {
  t.x = x + (t.wide - t.w) / 2;
  t.y = y;
  t.to = 0;
  for (const k of t.k || []) hang(k, x + (t.wide - t.inner) / 2 + k.at, y + t.h + 40);
}

// 一层层缩进。
function indent(t, x, y) {
  [t.x, t.y, t.to] = [x, y, 2];
  y += t.h + 8;
  for (const k of t.k || []) y = indent(k, x + 32, y);
  return y;
}

function lines(t, add) {
  const under = (n) => n.shape == 'under' && n.d > 1;
  for (const k of t.k || []) {
    const w = k.d > 1 ? 1.6 : 2.6;
    if (k.to == 0) {
      const [a, b, m] = [t.x + t.w / 2, k.x + k.w / 2, t.y + t.h + 20];
      add(`M${a} ${t.y + t.h}V${m}H${b}V${k.y}`, k.colour, w);
    } else if (k.to == 2) {
      add(`M${t.x + 12} ${t.y + t.h}V${k.y + k.h / 2}H${k.x}`, k.colour, w);
    } else {
      const a = k.to > 0 ? t.x + t.w : t.x, b = k.to > 0 ? k.x : k.x + k.w;
      const from = t.d ? a : t.x + t.w / 2;
      const y1 = under(t) ? t.y + t.h : t.y + t.h / 2;
      const y2 = under(k) ? k.y + k.h : k.y + k.h / 2;
      const m = (from + b) / 2;
      add(`M${from} ${y1}C${t.d ? m : a} ${y1} ${m} ${y2} ${b} ${y2}`, k.colour, w);
    }
    if (under(k)) add(`M${k.x} ${k.y + k.h}H${k.x + k.w}`, k.colour, 1.6);
    lines(k, add);
  }
  for (const u of t.u || []) {
    if (u.line) {
      const [x, a, b, to] = u.line, r = 8 * to, m = (a + b) / 2;
      add(`M${x} ${a}Q${x + r} ${a} ${x + r} ${a + 8}V${m - 8}Q${x + r} ${m} ${x + 2 * r} ${m}Q${x + r} ${m} ${x + r} ${m + 8}V${b - 8}Q${x + r} ${b} ${x} ${b}`, t.colour, 1.6);
    }
    lines(u[2], add);
  }
}

function sheetOf(s) {
  const page = make('div', 'sheet'), box = make('div', 'map');
  page.append(box);
  document.body.append(page);
  s.palette = s.colours.length ? s.colours : PALETTE;
  const tops = [s.root, ...s.loose];
  tops.forEach((t, i) => draw(t, i ? 1 : 0, s, box, s.palette[i % s.palette.length]));
  tops.forEach(measure);
  const root = s.root, kids = root.k || [];
  let low = 0;
  if (s.way == 'down') {
    down(root);
    hang(root, 0, 0);
  } else if (s.way == 'tree') {
    indent(root, 0, 0);
  } else {
    let right = kids, left = [];
    if (s.way == 'left') [right, left] = [[], kids];
    if (s.way == 'both') {
      if (kids.some((k) => k.side)) {
        right = kids.filter((k) => k.side != 'l');
        left = kids.filter((k) => k.side == 'l');
      } else if (kids.length > 2) {
        // 前一半放右边，照高矮分。
        const tall = kids.map((k) => side(k).high + GAP);
        const sum = tall.reduce((a, b) => a + b, 0);
        let n = 0, had = 0;
        while (n < kids.length - 1 && had + tall[n] / 2 < sum / 2) had += tall[n++];
        [right, left] = [kids.slice(0, n), kids.slice(n)];
      }
    }
    for (const [part, to] of [[right, 1], [left, -1]]) {
      side(root, part);
      const b = root.box;
      root.x = 0;
      root.y = -root.h / 2;
      spread(root, to > 0 ? root.w + STEP : -STEP, -b.high / 2, to);
    }
  }
  const nodes = [...all(root)];
  low = Math.max(...nodes.map((n) => n.y + n.h));
  // 不连着的，排在下面。
  for (const t of s.loose) {
    side(t);
    put(t, Math.min(...nodes.map((n) => n.x)), low + 40, 1);
    low = Math.max(...[...all(t)].map((n) => n.y + n.h));
    nodes.push(...all(t));
  }
  const NS = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(NS, 'svg');
  const extra = [];
  const add = (d, c, w, dash) => {
    const p = document.createElementNS(NS, 'path');
    p.setAttribute('d', d);
    p.setAttribute('fill', 'none');
    p.setAttribute('stroke', c);
    p.setAttribute('stroke-width', w);
    if (dash) p.setAttribute('stroke-dasharray', dash);
    svg.append(p);
  };
  tops.forEach((t) => lines(t, add));
  const span = [Infinity, Infinity, -Infinity, -Infinity];
  const see = (x, y, r, b) => {
    span[0] = Math.min(span[0], x);
    span[1] = Math.min(span[1], y);
    span[2] = Math.max(span[2], r);
    span[3] = Math.max(span[3], b);
  };
  const cap = (text, x, y) => {
    const e = make('div', 'cap', text);
    box.append(e);
    extra.push([e, x, y]);
    see(x, y, x + e.offsetWidth, y + e.offsetHeight);
  };
  // 外框。
  for (const t of nodes) {
    for (const [a, b, text] of t.f || []) {
      const part = (t.k || []).slice(a, b + 1).flatMap((k) => [...all(k)]);
      if (!part.length) continue;
      const x = Math.min(...part.map((n) => n.x)) - 8, y = Math.min(...part.map((n) => n.y)) - 8;
      const r = Math.max(...part.map((n) => n.x + n.w)) + 8, d = Math.max(...part.map((n) => n.y + n.h)) + 8;
      add(`M${x + 8} ${y}H${r - 8}Q${r} ${y} ${r} ${y + 8}V${d - 8}Q${r} ${d} ${r - 8} ${d}H${x + 8}Q${x} ${d} ${x} ${d - 8}V${y + 8}Q${x} ${y} ${x + 8} ${y}Z`, t.colour, 1.4, '5 4');
      see(x, y, r, d);
      if (text) cap(text, x + 12, y - 9);
    }
  }
  const byId = new Map(nodes.filter((n) => n.id).map((n) => [n.id, n]));
  for (const [a, b, text] of s.links) {
    const [p, q] = [byId.get(a), byId.get(b)];
    if (!p || !q || p == q) continue;
    const c = (n) => [n.x + n.w / 2, n.y + n.h / 2];
    const [x1, y1] = c(p), [x2, y2] = c(q);
    // 从框的边上出发，弯一点，免得压在别的线上。
    const edge = (n, x, y) => {
      const [cx, cy] = c(n), dx = x - cx, dy = y - cy;
      const k = Math.min(1, Math.min(n.w / 2 / (Math.abs(dx) || 1e-6), n.h / 2 / (Math.abs(dy) || 1e-6)));
      return [cx + dx * k, cy + dy * k];
    };
    const mx = (x1 + x2) / 2 - (y2 - y1) * 0.18, my = (y1 + y2) / 2 + (x2 - x1) * 0.18;
    const [ax, ay] = edge(p, mx, my), [bx, by] = edge(q, mx, my);
    add(`M${ax} ${ay}Q${mx} ${my} ${bx} ${by}`, '#8a6d3b', 1.8, '6 5');
    const g = Math.atan2(by - my, bx - mx);
    const w = (d) => `${bx - 11 * Math.cos(g + d)} ${by - 11 * Math.sin(g + d)}`;
    add(`M${w(0.45)}L${bx} ${by}L${w(-0.45)}`, '#8a6d3b', 1.8);
    see(Math.min(ax, bx, (ax + 2 * mx + bx) / 4), Math.min(ay, by, (ay + 2 * my + by) / 4),
      Math.max(ax, bx, (ax + 2 * mx + bx) / 4), Math.max(ay, by, (ay + 2 * my + by) / 4));
    if (text) cap(text, (ax + 2 * mx + bx) / 4, (ay + 2 * my + by) / 4 - 9);
  }
  for (const n of nodes) see(n.x, n.y, n.x + n.w, n.y + n.h);
  const [dx, dy] = [EDGE - span[0], EDGE - span[1]];
  for (const n of nodes) {
    n.e.style.left = n.x + dx + 'px';
    n.e.style.top = n.y + dy + 'px';
  }
  for (const [e, x, y] of extra) {
    e.style.left = x + dx + 'px';
    e.style.top = y + dy + 'px';
  }
  svg.setAttribute('width', 1);
  svg.setAttribute('height', 1);
  svg.style.transform = `translate(${dx}px,${dy}px)`;
  box.prepend(svg);
  const w = span[2] - span[0] + EDGE * 2, h = span[3] - span[1] + EDGE * 2;
  // 一张纸最大两百英寸。
  const k = Math.min(1, 19000 / Math.max(w, h));
  box.style.transform = `scale(${k})`;
  if (s.back) page.style.background = s.back;
  return [page, Math.ceil(Math.max(w * k, 200)), Math.ceil(Math.max(h * k, 100))];
}

async function lay() {
  await Promise.all(PICTURES.filter(Boolean).map((p) => {
    const i = new Image();
    i.src = p;
    return i.decode().catch(() => 0);
  }));
  const css = make('style');
  SHEETS.map(sheetOf).forEach(([page, w, h], i) => {
    css.textContent += `@page s${i}{margin:0;size:${w}px ${h}px}.s${i}{page:s${i};width:${w}px;height:${h}px}`;
    page.classList.add('s' + i);
  });
  document.head.append(css);
  if (notes.length) {
    const box = make('div', 'notes');
    box.append(make('h1', '', NOTES));
    notes.forEach(([t, n], i) => {
      const e = make('div');
      e.dir = 'auto';
      e.append(make('b', '', `${i + 1}. ${t}`), n);
      box.append(e);
    });
    document.body.append(box);
  }
  return { notes: notes.length };
}
