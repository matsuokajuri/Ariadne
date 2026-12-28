// Sets the text of a publication: stretched letters, line heights, tabs, and stories that run
// through several frames. Call it once the fonts are there; returns how many stories do not fit.
function pubFlow(root) {
  root = root || document.body;
  const PT = 96 / 72;
  root.classList.add('pub-measure');

  for (const el of root.querySelectorAll('.pub [data-sx]')) {
    const k = +el.dataset.sx;
    const texts = [...el.childNodes].filter(n => n.nodeType === 3);
    for (const t of texts) {
      const words = document.createDocumentFragment();
      for (const word of t.data.match(/\s+|\S+/g) || []) {
        const s = document.createElement('span');
        s.className = 's';
        s.style.whiteSpace = 'pre';
        s.textContent = word;
        words.append(s);
      }
      const made = [...words.childNodes];
      t.replaceWith(words);
      const widths = made.map(s => s.getBoundingClientRect().width);
      made.forEach((s, i) => {
        s.style.width = widths[i] * k + 'px';
        s.style.transform = 'scaleX(' + k + ')';
      });
    }
  }

  // The height of a line is a multiple of what the font asks for.
  const ratios = new Map();
  const probe = document.createElement('div');
  probe.textContent = 'Xg';
  probe.style.cssText = 'position:absolute;visibility:hidden;white-space:pre';
  root.append(probe);
  const ratio = css => {
    const key = [css.fontFamily, css.fontWeight, css.fontStyle].join('|');
    if (!ratios.has(key)) {
      Object.assign(probe.style, {
        fontFamily: css.fontFamily, fontWeight: css.fontWeight, fontStyle: css.fontStyle,
        fontSize: '100px', lineHeight: 'normal',
      });
      ratios.set(key, probe.getBoundingClientRect().height / 100 || 1.2);
    }
    return ratios.get(key);
  };
  for (const p of root.querySelectorAll('.pub p[data-ls]')) {
    for (const el of [p, ...p.querySelectorAll('span,a')]) {
      if (el !== p && el.style.lineHeight === '0px') continue;
      el.style.lineHeight = ratio(getComputedStyle(el)) * p.dataset.ls;
    }
  }
  probe.remove();

  for (const p of root.querySelectorAll('.pub p')) {
    const tabs = p.querySelectorAll('.tab');
    if (!tabs.length) continue;
    const c = p.parentNode, css = getComputedStyle(c), own = getComputedStyle(p);
    const stops = (p.dataset.tabs || '').split(' ').filter(Boolean).map(v => v * PT);
    // A paragraph with a hanging first line has a stop where the others start.
    if (parseFloat(own.textIndent) < 0) stops.push(parseFloat(own.paddingLeft));
    stops.sort((a, b) => a - b);
    const last = stops.length ? stops[stops.length - 1] : 0;
    const box = c.getBoundingClientRect();
    const count = +css.columnCount || 1;
    const step = (box.width + (parseFloat(css.columnGap) || 0)) / count;
    for (const tab of tabs) {
      tab.style.width = '0';
      let x = tab.getBoundingClientRect().left - box.left;
      if (count > 1) x -= Math.floor((x + 0.5) / step) * step;
      let stop = stops.find(s => s > x + 0.5);
      if (stop === undefined) {
        const every = 36 * PT;
        stop = Math.max(last, (Math.floor((x + 0.5) / every) + 1) * every);
      }
      tab.style.width = Math.max(stop - x, 1) + 'px';
    }
  }

  const range = document.createRange();
  const rects = (node, from, to) => {
    range.setStart(node, from);
    range.setEnd(node, to);
    return range.getClientRects();
  };
  // Tells whether something at this place is outside of the frame.
  const edge = frame => {
    const box = frame.getBoundingClientRect(), mode = getComputedStyle(frame).writingMode;
    if (mode === 'vertical-rl') return r => r.left < box.left - 1;
    if (mode === 'sideways-lr') return r => r.right > box.right + 1;
    if (frame.querySelector('.cols')) return r => r.left > box.right - 1;
    return r => r.bottom > box.bottom + 1;
  };
  const lines = p => {
    range.selectNodeContents(p);
    const all = range.getClientRects();
    return all.length ? all : [p.getBoundingClientRect()];
  };
  const overflow = (c, out) => {
    for (const p of c.children) {
      if (p.tagName === 'P' && [...lines(p)].some(out)) return p;
    }
    return null;
  };
  // Cuts a paragraph at the start of the first line for which `out` holds.
  const cut = (p, out) => {
    const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    const nodes = [];
    while (walker.nextNode()) {
      if (!walker.currentNode.parentNode.classList.contains('b')) nodes.push(walker.currentNode);
    }
    const find = test => {
      for (const node of nodes) {
        if (![...rects(node, 0, node.length)].some(test)) continue;
        let lo = 0, hi = node.length - 1;
        while (lo < hi) {
          const mid = (lo + hi) >> 1;
          if ([...rects(node, lo, mid + 1)].some(test)) hi = mid;
          else lo = mid + 1;
        }
        return [node, lo];
      }
      return null;
    };
    const first = find(out);
    if (!first) return null;
    const at = rects(first[0], first[1], first[1] + 1)[0];
    // Smaller letters on the same line may still be inside.
    const same = r => r.bottom > (at.top + at.bottom) / 2;
    const whole = !at || p.parentNode.classList.contains('cols')
      || getComputedStyle(p).writingMode !== 'horizontal-tb';
    const found = whole ? first : find(same);
    const [node, i] = found || first;
    if (node === nodes[0] && i === 0) return null;
    range.setStart(node, i);
    const before = node.previousSibling;
    if (i === 0 && before && before.className === 'tab') range.setStartBefore(before);
    range.setEndAfter(p.lastChild);
    const rest = p.cloneNode(false);
    rest.classList.add('cont');
    rest.append(range.extractContents());
    p.style.paddingBottom = '0';
    return rest;
  };
  // Moves everything from the first line outside on to the start of another box.
  const move = (c, out, to) => {
    const p = overflow(c, out);
    if (!p) return false;
    const rest = cut(p, out);
    const moved = document.createDocumentFragment();
    let next = rest ? p.nextSibling : p;
    // A frame too small for a single line passes everything on.
    if (rest) moved.append(rest);
    while (next) {
      const n = next;
      next = n.nextSibling;
      moved.append(n);
    }
    const after = [...to.children].filter(n => n.classList.contains('w')).pop();
    if (after) after.after(moved);
    else to.prepend(moved);
    return true;
  };

  let overset = 0;
  for (const first of root.querySelectorAll('.frame[data-part="0"]')) {
    let frame = first, length = 0;
    for (const p of first.querySelectorAll('p')) length += p.textContent.length;
    while (frame.dataset.next) {
      const next = document.getElementById(frame.dataset.next);
      if (!next) break;
      move(frame.firstElementChild, edge(frame), next.firstElementChild);
      frame = next;
    }
    if (frame.hasAttribute('data-grow')) continue;
    // Fonts differ a little: a line too many stays, more than that is not shown, as in print.
    const out = edge(frame), c = frame.firstElementChild;
    if (!overflow(c, out)) continue;
    const box = document.createElement('div');
    const copy = c.cloneNode(true);
    move(c, out, box);
    const left = [...box.querySelectorAll('p')];
    const letters = left.reduce((n, p) => n + p.textContent.trim().length, 0);
    if (letters <= Math.max(80, length * 0.15)) {
      c.replaceWith(copy);
      // Columns get longer, so that it does not end up beside the frame.
      const height = frame.clientHeight;
      for (let more = 4; copy.classList.contains('cols') && more <= height; more += 4) {
        copy.style.height = height + more + 'px';
        if (!overflow(copy, out)) break;
      }
    } else {
      frame.dataset.overset = letters;
      overset++;
    }
  }
  root.classList.remove('pub-measure');
  return overset;
}
