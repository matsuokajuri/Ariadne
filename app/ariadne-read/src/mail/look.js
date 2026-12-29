// 在 Edge 里跑：这个宽度下，内容实际占到多宽、多高，有没有底色。
(() => {
const e = document.documentElement, b = document.body || e;
const back = [e, b].map(x => getComputedStyle(x)).some(s =>
    s.backgroundImage != 'none' || !/^(rgba\(0, 0, 0, 0\)|rgb\(255, 255, 255\)|transparent)$/.test(s.backgroundColor));
// 铺满的，抬头自己留出边来。没有写的时候，用到它的留白都不算数，所以要在量之前写好。
e.style.setProperty('--edge', back ? '32px' : '0px');
e.style.setProperty('width', '820px', 'important');
let wide = 0, end = 0;
const see = r => {
    if (r.width && r.height) {
        wide = Math.max(wide, r.right + scrollX);
        end = Math.max(end, r.bottom + scrollY);
    }
};
for (const x of [...b.querySelectorAll('*')].slice(0, 20000)) see(x.getBoundingClientRect());
const r = document.createRange();
r.selectNodeContents(b);
see(r.getBoundingClientRect());
e.style.removeProperty('width');
return [wide, end, back ? 1 : 0];
})()
