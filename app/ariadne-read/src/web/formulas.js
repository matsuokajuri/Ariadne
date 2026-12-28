// 网页要从网上拿 MathJax、KaTeX 来排的公式：找出来，换成我们自己排好的（MathML）。
// `formulas()` 返回 `[写法, 是不是独占一行]`，`formulas(排好的)` 照同样的顺序放回去，排不了的给 null。
window.formulas = (() => {
  let places = [];

  // 从 `from` 起第一个公式：从哪儿、到哪儿、写法、是不是独占一行。
  function first(text, from, single) {
    const start = single ? /\\\[|\\\(|\$\$?|\\begin\{(\w+\*?)\}/g : /\\\[|\\\(|\$\$|\\begin\{(\w+\*?)\}/g;
    start.lastIndex = from;
    for (let m; (m = start.exec(text)); ) {
      // `\$` 是平常的一个美元符号，`\\(` 是换行。
      let slashes = 0;
      while (text[m.index - 1 - slashes] == '\\') slashes++;
      if (slashes % 2) continue;
      const end = m[1] ? `\\end{${m[1]}}` : { '\\[': '\\]', '\\(': '\\)' }[m[0]] || m[0];
      let deep = 0;
      for (let i = start.lastIndex; i < text.length; i++) {
        if (deep <= 0 && text.startsWith(end, i)) {
          const to = i + end.length;
          const tex = m[1] ? text.slice(m.index, to) : text.slice(start.lastIndex, i);
          // 两个数目中间夹着的不是公式：“$5 到 $6”。
          if (m[0] == '$' && (/^\s|\s$/.test(tex) || /\d/.test(text[to] || ''))) break;
          if (tex.trim()) return [m.index, to, tex, m[0] != '\\(' && m[0] != '$'];
          break;
        }
        if (text[i] == '\\') i++;
        else if (text[i] == '{') deep++;
        else if (text[i] == '}') deep--;
      }
    }
    return null;
  }

  function find() {
    const scripts = [...document.querySelectorAll('script')];
    const named = (s) => /mathjax|katex/i.test(s.getAttribute('src') || (s.type == 'module' ? s.text : ''));
    const written = [...document.querySelectorAll('script[type^="math/tex"]')];
    if (!written.length && !scripts.some(named)) return [];
    // 它们自己排过的。
    if (window.MathJax?.version || window.katex?.render || document.querySelector('mjx-container,.MathJax_Display')) return [];
    const all = [];
    for (const s of written) {
      const before = s.previousElementSibling;
      if (before?.classList.contains('MathJax_Preview')) before.remove();
      const at = document.createElement('span');
      s.after(at);
      places.push([at]);
      all.push([s.text, /mode\s*=\s*display/.test(s.type)]);
    }
    const said = scripts.filter((s) => !s.src).map((s) => s.text).join('\n');
    const single = /inlineMath\b[^;]*?['"]\$['"]|left['"]?\s*:\s*['"]\$['"]/.test(said);
    // Pandoc 给 KaTeX 的，前后不写记号。
    for (const e of document.querySelectorAll('span.math.inline,span.math.display')) {
      const text = e.textContent;
      if (e.childElementCount || first(text, 0, true)) continue;
      places.push([e]);
      all.push([text, e.classList.contains('display')]);
    }
    document.body.normalize();
    const own = new Set(places.map((p) => p[0]));
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, (n) => {
      if (n.nodeType == 3) return /\\[[(b]|\$/.test(n.data) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
      const skip = own.has(n) || n.matches('script,noscript,style,textarea,pre,code,kbd,samp,option,svg,math,.tex2jax_ignore,.mathjax_ignore,.katex');
      return skip ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_SKIP;
    });
    const texts = [];
    while (walk.nextNode()) texts.push(walk.currentNode);
    for (const t of texts) {
      const pieces = [];
      for (let at = 0, f; (f = first(t.data, at, single)); at = f[1]) {
        pieces.push(f);
        all.push([f[2], f[3]]);
        if (all.length >= 20000) break;
      }
      if (pieces.length) places.push([t, pieces]);
      if (all.length >= 20000) break;
    }
    return all;
  }

  function put(done) {
    let k = 0;
    const made = (html) => document.createRange().createContextualFragment(html);
    for (const [n, pieces] of places) {
      if (!pieces) {
        const html = done[k++];
        if (html != null) n.replaceChildren(made(html));
        continue;
      }
      const out = document.createDocumentFragment();
      let at = 0;
      for (const [from, to] of pieces) {
        const html = done[k++];
        if (html == null) continue;
        out.append(n.data.slice(at, from), made(html));
        at = to;
      }
      out.append(n.data.slice(at));
      n.replaceWith(out);
    }
    places = [];
  }

  return (done) => (done ? put(done) : find());
})();
