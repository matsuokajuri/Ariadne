// 在 Edge 里跑，几页合成的一份：body 里一块就是一页。量出各要多高，各给各的纸；都一样宽。
((width, widest, tall, edge) => {
const e = document.documentElement;
e.style.setProperty('--edge', '0px');
e.style.setProperty('width', width + 'px', 'important');
const all = [...document.body.children];
let wide = width;
const ends = all.map(s => {
    for (const x of [...s.querySelectorAll('*')].slice(0, 20000)) {
        const r = x.getBoundingClientRect();
        if (r.width && r.height) wide = Math.max(wide, r.right + scrollX);
    }
    return s.getBoundingClientRect().height;
});
e.style.removeProperty('width');
wide = Math.ceil(Math.min(wide, widest)) + edge * 2;
const css = ends.map((end, i) => {
    const long = Math.min(Math.max(end + edge * 2 + 24, wide * .5), wide * tall);
    all[i].style.cssText = `page:leaf${i};break-before:page`;
    return `@page leaf${i}{size:${wide}px ${Math.ceil(long)}px;margin:${edge}px}`;
});
document.head.appendChild(document.createElement('style')).textContent = css.join('');
})
