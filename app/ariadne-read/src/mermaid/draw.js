// 出错的是 `text` 的第几行。Mermaid 报的行号是去掉配置、注释以后的，这里照着它去一遍，
// 去掉的换行换成一个占位的字，再数回来。
function place(text, e) {
  const at = e?.hash?.loc?.first_line;
  const said = at || +/line:? (\d+)/i.exec(e?.message)?.[1];
  // 语法没有错、内容不对的，有的报错已经把配置的行数算进去了，有的没有，说不准。
  if (!(said > 0) || at && e.hash.token === null) return null;
  const GONE = '\uE000';
  const gone = (s) => GONE.repeat(s.split(/\n|\uE000/).length - 1);
  let t = text.replace(/\r\n?/g, '\n');
  const front = /^([^\S\n]*)---[^\S\n]*\n(?:[^]*?\n)??\1---[^\S\n]*(?:\n\s*\n|\n)/.exec(t)?.[0] || '';
  t = gone(front) + t.slice(front.length);
  t = t.replace(/%{2}{\s*(?:(\w+)\s*:|(\w+))\s*(?:(\w+)|((?:(?!}%{2}).|\n)*))?\s*(?:}%{2})?/gi, gone);
  t = t.replace(/^[\s\uE000]*%%(?!{)[^\n]+\n?/gm, gone);
  t = t.replace(/^[\s\uE000]*/, gone);
  // 流程图还去掉右花括号后面的空行。
  if (/^\uE000*(graph|flowchart)/.test(t)) {
    t = t.replace(/}([\s\uE000]*)\n/g, (_, s) => '}' + gone(s) + '\n');
  }
  let left = said;
  let line = 1;
  for (const c of t) {
    if (left <= 1 && c != GONE) break;
    if (c == '\n' || c == GONE) line += 1;
    if (c == '\n') left -= 1;
  }
  return left <= 1 ? line : null;
}

// 把 CHARTS 里的图一幅幅画好。ALONE：整页就是这一幅，纸和它一样大。
async function lay() {
  mermaid.initialize({
    startOnLoad: false, securityLevel: 'strict', suppressErrorRendering: true,
    maxTextSize: 1e7, maxEdges: 1e5, logLevel: 'fatal',
  });
  const done = [];
  for (const [i, whole] of CHARTS.entries()) {
    // 配置前面有空行，它就认不出来了。
    const head = /^\uFEFF?(?:\s*\n)?/.exec(whole)[0];
    const text = whole.slice(head.length);
    try {
      const { svg } = await mermaid.render('chart' + i, text);
      const box = document.createElement('div');
      box.innerHTML = svg;
      const s = box.querySelector('svg');
      const v = s.viewBox.baseVal;
      // 有的图写的是占满页面，换成它自己的大小。
      let w = v && v.width || parseFloat(s.getAttribute('width')) || 800;
      let h = v && v.height || parseFloat(s.getAttribute('height')) || 600;
      if (!v || !v.width) s.setAttribute('viewBox', `0 0 ${w} ${h}`);
      s.style.maxWidth = '';
      s.setAttribute('width', w);
      s.setAttribute('height', h);
      if (ALONE) {
        // 一张纸最大两百英寸。
        const k = Math.min(1, 14000 / Math.max(w, h));
        const edge = 24;
        [w, h] = [w * k, h * k];
        s.setAttribute('width', w);
        s.setAttribute('height', h);
        const size = `${Math.ceil(w) + edge * 2}px ${Math.ceil(h) + edge * 2}px`;
        const css = document.createElement('style');
        css.textContent = `@page{size:${size}}body{width:auto!important}svg{margin:${edge}px}`;
        document.head.append(css);
        document.body.replaceChildren(s);
      }
      done.push({ svg: ALONE ? '' : new XMLSerializer().serializeToString(s) });
    } catch (e) {
      const line = place(text, e);
      done.push({ line: line && line + head.split('\n').length - 1 });
    }
  }
  return done;
}
