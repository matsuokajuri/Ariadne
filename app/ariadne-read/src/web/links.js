// 每一页里指到文档别处的链接：`[页, 左, 上, 右, 下, 到哪页, 多高]`，位置都是页宽、页高的几分之几。
(() => {
  const pages = [...document.querySelectorAll('.page,.sheet')];
  const at = new Map(pages.map((p, i) => [p, i]));
  const boxes = new Map();
  const box = (p) => boxes.get(p) || boxes.set(p, p.getBoundingClientRect()).get(p);
  const all = [];
  for (const a of document.querySelectorAll(':is(.page,.sheet) a[href^="#"]')) {
    const name = a.getAttribute('href').slice(1);
    const page = a.closest('.page,.sheet');
    let to = document.getElementById(name);
    if (!to) try { to = document.getElementById(decodeURIComponent(name)); } catch {}
    const there = to?.closest('.page,.sheet');
    if (!there || there === page) continue;
    const p = box(page), q = box(there);
    const down = (to.getBoundingClientRect().top - q.top) / q.height;
    for (const r of a.getClientRects()) {
      if (!r.width || !r.height) continue;
      all.push([
        at.get(page), (r.left - p.left) / p.width, (r.top - p.top) / p.height,
        (r.right - p.left) / p.width, (r.bottom - p.top) / p.height, at.get(there), down,
      ]);
    }
    if (all.length > 200000) break;
  }
  return all;
})()
