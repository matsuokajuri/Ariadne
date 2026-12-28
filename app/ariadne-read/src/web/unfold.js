// 印在纸上不能滚动，也不能点：页内滚动的部分全部摊开，折叠的打开，固定在窗口上的只留一处。
(() => {
  const root = document.documentElement;
  const body = document.body;
  if (!body) return { media: 0, folded: 0, heads: [] };
  const tall = window.innerHeight;
  const set = (e, name, value) => e.style.setProperty(name, value, 'important');
  // 网页给打印机定的纸张和页边不用。
  for (const sheet of document.styleSheets) {
    try {
      for (let i = sheet.cssRules.length; i--;) if (sheet.cssRules[i] instanceof CSSPageRule) sheet.deleteRule(i);
    } catch {
      // 别处来的样式不让看。
    }
  }
  for (const d of document.querySelectorAll('details:not([open])')) d.open = true;

  let all = [...body.querySelectorAll('*')];
  if (all.length > 30000) {
    all = [...body.querySelectorAll('div,section,main,article,aside,nav,header,footer,pre,form,textarea,[style]')];
  }
  const fixed = [];
  const down = [];
  const across = [];
  const hidden = [];
  for (const e of [root, body, ...all]) {
    const s = getComputedStyle(e);
    if (s.display == 'none') hidden.push(e);
    if (s.display == 'none' || s.display == 'inline') continue;
    if (s.position == 'fixed' && s.visibility != 'hidden') fixed.push([e, e.getBoundingClientRect()]);
    if (e == root || e == body) continue;
    const rolls = v => v == 'auto' || v == 'scroll';
    if (rolls(s.overflowY) && e.scrollHeight > e.clientHeight + 1 && e.clientHeight) down.push(e);
    else if (e.tagName == 'TEXTAREA' && e.scrollHeight > e.clientHeight + 1) down.push(e);
    if (rolls(s.overflowX) && e.scrollWidth > e.clientWidth + 1 && e.clientWidth
      && (e.tagName == 'PRE' || e.querySelector('table,pre'))) across.push(e);
  }

  // 没选中的标签页、轮播里别的几张：和看得见的那一份并排放着，类名也一样，只是不显示。
  const said = e => e.textContent.trim() || (e.querySelector('img,svg,canvas,video') ? '图' : '');
  const aside = e => {
    if (!/^(DIV|SECTION|ARTICLE|FIGURE|PRE|P|TABLE)$/.test(e.tagName) || !said(e)) return false;
    if (!e.parentElement?.getClientRects().length || e.closest('nav,header,footer,[role=menu],[role=dialog]')) return false;
    if (e.getAttribute('role') == 'tabpanel') return true;
    return [...e.parentElement.children].slice(0, 200).some(o => o != e && o.tagName == e.tagName
      && [...e.classList].some(c => o.classList.contains(c)) && o.getClientRects().length
      && said(o) && said(o) != said(e));
  };
  const folded = hidden.slice(0, 5000).filter(aside).length;

  // 一层层往外放开，直到整页。
  const release = (e, own) => {
    const s = getComputedStyle(e);
    const h = e.getBoundingClientRect().height;
    set(e, 'max-height', 'none');
    if (own || s.overflowY != 'visible' || Math.abs(h - tall) < 2 || e.style.height || h < e.scrollHeight - 1) {
      set(e, 'min-height', `${own ? 0 : h}px`);
      set(e, 'height', 'auto');
    }
    if (s.position == 'absolute' || s.position == 'fixed') set(e, 'bottom', 'auto');
    if (s.overflowY != 'visible') {
      set(e, 'overflow-y', 'visible');
      if (s.overflowX != 'visible') set(e, 'overflow-x', 'visible');
    }
  };
  for (const e of down) {
    if (e.tagName == 'TEXTAREA') {
      set(e, 'height', `${e.scrollHeight + 4}px`);
      continue;
    }
    for (let x = e; x; x = x.parentElement) release(x, x == e);
  }
  for (const e of across) {
    if (e.tagName == 'PRE' && !e.querySelector('table')) {
      set(e, 'white-space', 'pre-wrap');
      set(e, 'overflow-wrap', 'anywhere');
      for (const c of e.querySelectorAll('code')) set(c, 'white-space', 'inherit');
      continue;
    }
    for (let x = e; x && x != root; x = x.parentElement) {
      if (getComputedStyle(x).overflowX != 'visible') {
        set(x, 'overflow-x', 'visible');
        if (getComputedStyle(x).overflowY != 'visible') set(x, 'overflow-y', 'visible');
      }
    }
  }

  // 固定在窗口上的，印出来每页都有，会压住正文。贴着底边的放到最后，别的留在第一屏。
  const inner = fixed.filter(([e]) => !fixed.some(([o]) => o != e && o.contains(e)));
  for (const [e] of inner) set(e, 'position', 'absolute');
  const low = Math.max(...[...body.children].filter(c => !inner.some(([e]) => e == c || c.contains(e) && c.children.length == 1))
    .slice(0, 2000).map(c => c.getBoundingClientRect().bottom), 0);
  for (const [e, r] of inner) {
    const sinks = r.top > tall / 2 && r.bottom > tall - 2 && r.height < tall / 2;
    const top = sinks ? Math.max(low, root.scrollHeight - r.height) : r.top;
    set(e, 'right', 'auto');
    set(e, 'bottom', 'auto');
    set(e, 'width', `${r.width}px`);
    set(e, 'box-sizing', 'border-box');
    set(e, 'left', `${r.left}px`);
    set(e, 'top', `${top}px`);
    const n = e.getBoundingClientRect();
    if (Math.abs(n.left - r.left) > 0.5) set(e, 'left', `${2 * r.left - n.left}px`);
    if (Math.abs(n.top - top) > 0.5) set(e, 'top', `${2 * top - n.top}px`);
  }

  // 标题各起一个名字，再写上指着它们的链接，印出来的 PDF 里才有它们的位置。
  const heads = [];
  const taken = new Set();
  const marks = document.createElement('div');
  marks.style.setProperty('display', 'none', 'important');
  for (const h of document.querySelectorAll('h1,h2,h3,h4,h5,h6')) {
    const text = h.innerText.replace(/\s+/g, ' ').trim();
    if (!text || !h.getClientRects().length || heads.length >= 5000) continue;
    if (!h.id || taken.has(h.id) || document.getElementById(h.id) != h) h.id = `ariadne-head-${heads.length}`;
    taken.add(h.id);
    marks.append(Object.assign(document.createElement('a'), { href: '#' + encodeURIComponent(h.id) }));
    heads.push([h.id, +h.localName[1], text.slice(0, 300)]);
  }
  if (heads.length) body.append(marks);
  return { media: document.querySelectorAll('video,audio').length, folded, heads };
})()
