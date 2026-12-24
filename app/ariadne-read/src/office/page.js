// 在 Edge 里跑：给图片上内容、算行高和制表符，文字文档还要分页。
// 长度一律用 CSS 像素，1pt = 4/3px。
"use strict";
const PX = 4 / 3;
const all = (s, e = document) => [...e.querySelectorAll(s)];

// 不在文档树里的内容（模板）也要管到。
const roots = () => [document, ...all("template").map(t => t.content)];

async function pictures() {
    const urls = P.map(d => {
        const [head, body] = [d.slice(5, d.indexOf(";")), d.slice(d.indexOf(",") + 1)];
        return URL.createObjectURL(new Blob([Uint8Array.from(atob(body), c => c.charCodeAt(0))], { type: head }));
    });
    // 先都装一遍，后面用到时马上就有。
    await Promise.all(urls.map(u => {
        const i = new Image();
        i.src = u;
        return i.decode().catch(() => 0);
    }));
    const waits = [];
    for (const r of roots()) {
        for (const e of all("[data-p]", r)) {
            const u = urls[+e.dataset.p];
            if (e.localName == "img") {
                e.src = u;
                if (r == document) waits.push(e.decode().catch(() => 0));
            } else {
                e.setAttribute("href", u);
            }
        }
    }
    await Promise.all(waits);
    await Promise.all([...document.fonts].map(f => f.load().catch(() => 0)));
}

// 每种字：一行自然有多高、什么字体。
const natural = new Map();
const sheet = new Map();
const SLIDES = document.body.classList.contains("slides"), LIBRE = SLIDES && document.body.classList.contains("open");
function measure(root) {
    const need = new Set();
    for (const t of all(".t", root)) if (!natural.has(t.className)) need.add(t.className);
    if (!need.size) return;
    const box = document.createElement("div");
    box.style.cssText = "position:absolute;visibility:hidden;left:0;top:0";
    for (const c of need) {
        const d = document.createElement("div");
        const s = document.createElement("span");
        s.className = c;
        s.style.cssText = "display:block;line-height:normal;vertical-align:baseline;letter-spacing:0;width:99px;border:0";
        s.textContent = "x";
        d.append(s);
        box.append(d);
        // 幻灯片还要知道基线在哪：行高 100 时标记落在 50 + 偏移。
        if (SLIDES) {
            const m = document.createElement("span");
            m.className = c;
            m.style.cssText = "display:block;line-height:100px;vertical-align:baseline;letter-spacing:0;border:0";
            m.innerHTML = 'x<i style="display:inline-block"></i>';
            d.append(m);
        }
    }
    document.body.append(box);
    const flow = document.body.classList.contains("flow");
    [...need].forEach((c, i) => {
        const s = box.children[i].firstChild, cs = getComputedStyle(s);
        let h = s.getBoundingClientRect().height;
        // 中日韩字体的行高，Word 另有算法。
        const k = flow && H[c.split(" ").find(n => H[n])];
        if (k) h = parseFloat(cs.fontSize) * k;
        const f = { h, family: cs.fontFamily, size: cs.fontSize };
        if (SLIDES) {
            const m = s.nextSibling;
            f.h = parseFloat(cs.fontSize) * (parseFloat(cs.getPropertyValue("--h")) || 1.2);
            f.down = f.h * (1 - (parseFloat(cs.getPropertyValue("--b")) || .8));
            f.off = m.lastChild.getBoundingClientRect().bottom - m.getBoundingClientRect().top - 50;
        }
        natural.set(c, f);
    });
    box.remove();
}

// PowerPoint 的行：基线以下是固定的，行距多了少了都加减在字的上面；框里第一行另有一条规矩。
// LibreOffice 的一样，只是不到一倍的时候上下一起缩，第一行也不特殊。
function seat(p, L, f) {
    if (getComputedStyle(p).writingMode != "horizontal-tb") return;
    const drop = L / 2 - f.off - f.down * (LIBRE ? Math.min(1, L / f.h) : 1);
    if (Math.abs(drop) > .2) p.style.cssText += `;position:relative;top:${drop.toFixed(2)}px`;
    if (LIBRE || p.previousElementSibling) return;
    const first = Math.max(.75 * L, Math.min(L - f.down, f.h - f.down)) - (L - f.down);
    if (Math.abs(first) > .2) p.style.marginTop = first.toFixed(2) + "px";
}

// 段落自己的，不算里面文本框的。
const own = (sel, p) => {
    const v = all(sel, p);
    return p.querySelector("[data-l]") ? v.filter(e => e.parentElement.closest("[data-l]") == p) : v;
};

// data-l：m1.5 几倍行距，x12 固定值，a12 最小值；后面 g15.6 是文档网格的行距。
// 一行有多高由段落自己撑着，字体不同的字不各撑各的，不然基线对不齐，行会变高。
function heights(root) {
    measure(root);
    const open = document.body.classList.contains("open"), flow = document.body.classList.contains("flow");
    for (const p of all("[data-l]", root)) {
        const m = /^([mxa])([\d.]+)(?:g([\d.]+))?/.exec(p.dataset.l);
        const v = +m[2], grid = m[3] ? +m[3] * PX : 0;
        const of = n => {
            if (m[1] == "x") return v * PX;
            if (grid) n = Math.max(1, Math.ceil(n / grid - .02)) * grid;
            return m[1] == "m" ? n * v : Math.max(n, v * PX);
        };
        const ts = own(".t", p), share = new Map();
        let sum = 0;
        for (const t of ts) {
            const n = t.textContent.length || 1;
            sum += n;
            share.set(t.className, (share.get(t.className) || 0) + n);
        }
        if (!sum) continue;
        let kinds = [...share].map(([c, n]) => ({ c, n, h: of(natural.get(c).h) }));
        const broken = p.querySelector("br") && kinds.length > 1;
        kinds.sort((a, b) => broken ? (b.n >= sum * .2) - (a.n >= sum * .2) || a.h - b.h : b.n - a.n);
        const lead = kinds[0];
        let f = natural.get(lead.c);
        if (LIBRE && kinds.length > 1) {
            // 一行里几种字体，上沿、下沿各取最大的；偶尔冒出来一两个字的不算。
            const all = kinds.filter(k => k.n >= sum * .08).map(k => natural.get(k.c));
            const down = Math.max(...all.map(k => k.down)), h = down + Math.max(...all.map(k => k.h - k.down));
            f = { ...f, h, down };
            lead.h = of(h);
        }
        p.style.fontFamily = f.family;
        p.style.fontSize = f.size;
        p.style.lineHeight = lead.h + "px";
        // LibreOffice 把多出来的行距全放在字的下面。
        if (SLIDES) seat(p, lead.h, f);
        const more = open && flow && m[1] == "m" ? lead.h - lead.h / v : 0;
        if (more > .5 && !p.querySelector("svg,img,.s")) p.style.translate = `0 ${-more / 2}px`;
        const tall = new Map(kinds.filter(k => k.h > lead.h * 1.001).map(k => [k.c, k.h]));
        if (tall.size) for (const t of ts) if (tall.has(t.className)) t.style.lineHeight = tall.get(t.className) + "px";
    }
}

// 制表符：一轮处理每段的第 k 个，量和改分开，少排几次版。
const LEAD = { dot: ".", middleDot: "·", hyphen: "-", underscore: "_", heavy: "_" };
function tabs(list) {
    const ps = [];
    for (const r of list) {
        const v = r.dataset && r.dataset.t ? [r] : [];
        for (const p of v.concat(all("[data-t]", r))) {
            ps.push({ p, tabs: own(".tab", p), stops: JSON.parse(p.dataset.t), step: +p.dataset.d || 36 });
        }
    }
    for (let k = 0; ; k++) {
        const jobs = [];
        for (const { p, tabs, stops, step } of ps) {
            const t = tabs[k];
            if (!t) continue;
            const box = p.getBoundingClientRect(), cs = getComputedStyle(p);
            const zoom = p.offsetWidth ? box.width / p.offsetWidth : 1;
            const shift = parseFloat(cs.marginLeft) / PX;
            const x = (t.getBoundingClientRect().left - box.left) / zoom / PX + shift;
            const room = box.width / zoom / PX - parseFloat(cs.paddingRight) / PX + shift;
            // 悬挂缩进的位置也算一个制表位。
            const hang = parseFloat(cs.paddingLeft) / PX + shift;
            const own = stops.filter(s => s[0] > x + .3);
            if (parseFloat(cs.textIndent) < 0 && hang > x + .3) own.push([hang, "left", ""]);
            own.sort((a, b) => a[0] - b[0]);
            let stop = own[0];
            if (!stop) {
                let at = Math.floor(x / step + 1.001) * step;
                while (at <= x + .3) at += step;
                stop = [at, "left", ""];
            }
            let w = stop[0] - x;
            const kind = stop[1];
            if (/^(r|right|end|ctr|center|dec|decimal|num)$/.test(kind)) {
                const r = document.createRange();
                r.setStartAfter(t);
                const next = tabs[k + 1];
                if (next) r.setEndBefore(next); else r.setEnd(p, p.childNodes.length);
                // 只量同一行的。
                const y = t.getBoundingClientRect();
                let wide = 0, left = Infinity, right = -Infinity;
                for (const q of r.getClientRects()) {
                    if (q.width && q.bottom > y.top - 1 && q.top < y.bottom + 1) { left = Math.min(left, q.left); right = Math.max(right, q.right); }
                }
                if (right > left) wide = (right - left) / zoom / PX;
                if (/^dec|^num/.test(kind)) {
                    const s = r.toString(), i = s.search(/[.．]/);
                    if (i >= 0) wide *= i / s.length;
                }
                const end = Math.min(stop[0], room > x ? room : stop[0]);
                w = end - x - (/^c/.test(kind) ? wide / 2 : wide);
            } else if (stop[0] > room + 200) {
                w = Math.max(room - x, 0);
            }
            jobs.push([t, Math.max(w, 1), stop[2]]);
        }
        if (!jobs.length) break;
        for (const [t, w, lead] of jobs) {
            t.style.width = w + "pt";
            const c = LEAD[lead], near = t.closest(".t");
            const line = near && getComputedStyle(near).textDecorationLine.includes("underline");
            t.innerHTML = c ? `<span class="ld">${c.repeat(Math.min(500, Math.ceil(w / 1.5)))}</span>` : line ? '<span class="ud"></span>' : "";
        }
    }
}

// 字符缩放、艺术字：量了才知道缩多少。
function squeeze(root) {
    const v = all(".nar:not([style])", root).map(e => [e, e.getBoundingClientRect().width]);
    for (const [e, w] of v) e.style.cssText = `width:${w * e.dataset.k}px;transform:scaleX(${e.dataset.k})`;
    for (const e of all(".art:not([transform])", root)) {
        const b = e.getBBox();
        if (b.width && b.height) e.setAttribute("transform", `scale(${e.dataset.w / b.width} ${e.dataset.h / b.height}) translate(${-b.x} ${-b.y})`);
    }
}

// “溢出时缩小文字”，但文件里没写缩了多少。
function fit() {
    for (const b of all(".fit")) {
        const i = b.firstElementChild;
        // PowerPoint 缩过就会写下比例；没写又只多出一点，多半是字体量出来的差别，不缩。
        const room = b.getBoundingClientRect().height;
        if (i.getBoundingClientRect().height <= room * 1.08 + 2) continue;
        for (let k = 1; k > .3 && i.getBoundingClientRect().height > room + 2;) {
            k -= .05;
            i.style.zoom = k;
        }
    }
}

async function lay() {
    await pictures();
    let seen = { marks: [] };
    if (document.body.classList.contains("flow")) {
        seen = await flow();
    } else {
        heights(document);
        tabs([document]);
        squeeze(document);
        fit();
    }
    links();
    return seen;
}

// 超链接最后才套上：前面分页、切段都当它们不存在。
function links() {
    const list = all("[data-h]");
    if (!list.length) return;
    const spots = new Map(), pages = all(".page");
    for (const e of all("[data-m]")) for (const n of e.dataset.m.split(" ")) if (!spots.has(n)) spots.set(n, e);
    const bare = s => s.replace(/^[\d.\s]+/, "").replace(/[\s_]+/g, "").toLowerCase();
    let titles = null;
    // LibreOffice 的目录可以直接指着标题的文字。
    const title = s => {
        if (!titles) {
            titles = new Map();
            for (const e of all("[data-o]")) {
                const k = bare(JSON.parse(e.dataset.o.slice(e.dataset.o.indexOf(",") + 1)));
                if (!titles.has(k)) titles.set(k, e);
            }
        }
        return titles.get(bare(s));
    };
    let made = 0;
    for (const e of list) {
        let to = e.dataset.h;
        if (!/^\w+:/.test(to)) {
            const here = pages.indexOf(e.closest(".page"));
            const at = to == "first" ? pages[0] : to == "last" ? pages[pages.length - 1] : /^[+-]1$/.test(to) ? pages[here + +to]
                : spots.get(to.slice(1)) || (to.endsWith("|outline") ? title(to.slice(1, -8)) : null);
            if (!at) continue;
            at.id ||= "to" + ++made;
            to = "#" + at.id;
        }
        const a = document.createElement("a");
        a.href = to;
        if (e.classList.contains("ov")) {
            a.className = "ov";
            e.replaceWith(a);
        } else {
            e.replaceWith(a);
            a.append(e);
        }
    }
}

// ---------------------------------------------------------------- 分页

const div = (cls, css = "") => {
    const d = document.createElement("div");
    d.className = cls;
    d.style.cssText = css;
    return d;
};

// 一段一段地喂进来，几百页的文档也不用一次全排。
class Feed {
    constructor(content, stage) {
        this.rest = [...content.children];
        this.at = 0;
        this.el = div("feed");
        stage.append(this.el);
    }
    more(n = 160) {
        if (this.at >= this.rest.length) return false;
        const some = this.rest.slice(this.at, this.at += n);
        const f = document.createDocumentFragment();
        f.append(...some);
        heights(f);
        this.el.append(f);
        for (const e of some) if (e.isConnected) squeeze(e);
        tabs(some);
        return true;
    }
    get left() { return this.rest.length - this.at; }
}

// 段落里排成行的东西：文字，和当一个字用的图片、公式。浮动的不算。
function leaves(p, out = []) {
    for (const c of p.childNodes) {
        if (c.nodeType == 3) { if (c.data.length) out.push(c); }
        else if (c.nodeType == 1) {
            if (/\b(il|tab|over|nar)\b/.test(c.className) || /^(img|math|ruby|br)$/i.test(c.localName)) out.push(c);
            else if (!/\b(an|fl|drop)\b/.test(c.className)) leaves(c, out);
        }
    }
    return out;
}

// 一段里的每一行：字的底边，和这一行占到哪儿。
function lines(p) {
    const r = document.createRange();
    const h = parseFloat(getComputedStyle(p).lineHeight) || 16;
    const b = leaves(p).flatMap(n => {
        if (n.nodeType == 1) return [n.getBoundingClientRect()];
        r.selectNodeContents(n);
        return [...r.getClientRects()];
    }).filter(q => q.height > 0).map(q => q.bottom).sort((a, b) => a - b);
    const out = [];
    let start = -Infinity;
    for (const y of b) {
        if (y - start > h * .6) { out.push({ y, start: y }); start = y; } else out[out.length - 1].y = y;
    }
    if (out.length) {
        const cs = getComputedStyle(p);
        const end = p.getBoundingClientRect().bottom - parseFloat(cs.paddingBottom) - parseFloat(cs.borderBottomWidth);
        const extra = end - out[out.length - 1].start;
        for (const l of out) l.bottom = l.start + extra;
    }
    return out;
}

// 从第 k 行起切成两段。
function cut(p, ls, k) {
    const edge = (ls[k - 1].start + ls[k].start) / 2;
    const r = document.createRange();
    const low = (n, a, b) => {
        r.setStart(n, a);
        r.setEnd(n, b);
        const q = r.getClientRects();
        return q.length ? q[q.length - 1].bottom : -Infinity;
    };
    let at = null;
    for (const n of leaves(p)) {
        if (n.nodeType == 1) {
            if (n.localName != "br" && n.getBoundingClientRect().bottom > edge) { at = [n, -1]; break; }
            continue;
        }
        const len = n.data.length;
        if (low(n, 0, len) <= edge) continue;
        let [a, b] = [0, len - 1];
        while (a < b) {
            const m = (a + b) >> 1;
            // 没有形状的字（折掉的空格）跟着后面走。
            let y = -Infinity, e = m;
            while (e <= b && y == -Infinity) y = low(n, e, ++e);
            if (y > edge) b = m; else a = m + 1;
        }
        // 别从一个字的中间切开。
        if (a > 0 && /[\uDC00-\uDFFF]/.test(n.data[a])) a--;
        at = [n, a];
        break;
    }
    if (!at) return null;
    if (at[1] < 0) r.setStartBefore(at[0]); else r.setStart(at[0], at[1]);
    r.setEnd(p, p.childNodes.length);
    const frag = r.extractContents();
    if (!frag.textContent && !frag.querySelector(".il,img,math")) { p.append(frag); return null; }
    const rest = p.cloneNode(false);
    rest.append(frag);
    delete rest.dataset.o;
    rest.style.textIndent = "0";
    rest.style.marginTop = "0";
    rest.style.borderTop = "0";
    rest.style.paddingTop = "0";
    p.style.borderBottom = "0";
    p.style.paddingBottom = "0";
    if (getComputedStyle(p).textAlign == "justify" && !/<br><\/span>$/.test(p.innerHTML)) p.style.textAlignLast = "justify";
    p.after(rest);
    return rest;
}

const noteRefs = e => (e.classList.contains("fn") ? [e] : []).concat(all(".fn", e));

// 把 `e` 切在 `ok` 说放得下的最后一处；放不下一点就返回 false。
// `ok(y, 到这里为止的脚注)`，`force` 是不管孤行也得放一点。
function split(e, ok, force) {
    if (e.localName == "table") return splitTable(e, ok, force);
    if (!e.classList.contains("p") || e.querySelector(":scope > .an table")) return false;
    const ls = lines(e), n = ls.length;
    if (n < 2) return false;
    const refs = noteRefs(e).map(f => [f, f.getBoundingClientRect().bottom]);
    let k = 0;
    while (k < n && ok(ls[k].bottom, refs.filter(f => k + 1 >= n || f[1] < (ls[k].start + ls[k + 1].start) / 2).map(f => f[0]))) k++;
    if (k >= n) k = n - 1;
    if (!force) {
        if (e.classList.contains("kl")) return false;
        if (!e.classList.contains("nw")) {
            if (n - k == 1) k--;
            if (k < 2) return false;
        }
    }
    if (force && !k) k = 1;
    return k > 0 && !!cut(e, ls, k);
}

function splitTable(t, ok, force) {
    const rows = [...t.rows];
    let r = 0;
    const seen = [];
    for (; r < rows.length; r++) {
        const refs = noteRefs(rows[r]);
        if (!ok(rows[r].getBoundingClientRect().bottom, seen.concat(refs))) break;
        seen.push(...refs);
    }
    if (r >= rows.length) return false;
    let head = 0;
    while (head < rows.length && rows[head].classList.contains("th")) head++;
    if (head == rows.length) head = 0;
    const row = rows[r];
    let extra = null;
    // 行里放得下几行字，就从行中间断开。
    if (r >= head && !row.classList.contains("cs")) extra = splitRow(row, (y, f) => ok(y, seen.concat(f)), force && r == 0);
    if (!extra) {
        if (r <= head) {
            if (!force) return false;
            if (r == head) { if (rows.length == head + 1) return false; r = head + 1; }
        }
    }
    const rest = t.cloneNode(false);
    for (const c of t.children) if (c.localName == "colgroup") rest.append(c.cloneNode(true));
    const body = document.createElement("tbody");
    rest.append(body);
    if (r >= head) for (const h of rows.slice(0, head)) body.append(h.cloneNode(true));
    const tail = rows.slice(extra ? r + 1 : r);
    if (extra) tail.unshift(extra);
    // 跨行的格子断开，下半截留个空格子。
    const to = extra ? r + 1 : r;
    rows.slice(0, to).forEach((w, i) => {
        for (const c of [...w.cells]) {
            // 还要盖住第 r 行起的几行。
            const over = i + c.rowSpan - r;
            if (c.rowSpan > 1 && i < r && over > 0) {
                const n = c.cloneNode(false);
                n.rowSpan = over;
                c.rowSpan = to - i;
                const first = tail[0];
                const after = [...first.cells].find(d => +d.dataset.c > +c.dataset.c);
                first.insertBefore(n, after || null);
            }
        }
    });
    if (!tail.length) return false;
    body.append(...tail);
    rest.style.marginTop = "0";
    t.after(rest);
    return true;
}

function splitRow(row, ok, force) {
    const plan = [];
    let some = false, more = false;
    for (const c of row.cells) {
        const kids = [...c.children];
        const pad = parseFloat(getComputedStyle(c).paddingBottom);
        const fits = (y, f) => ok(y + pad, f);
        let i = 0;
        while (i < kids.length && fits(kids[i].getBoundingClientRect().bottom, noteRefs(kids[i]))) i++;
        if (c.rowSpan > 1 && i < kids.length) return null;
        if (i < kids.length && i == 0 && !kids[0].textContent && kids.length == 1) i = 1;
        plan.push([c, kids, i, fits]);
        if (i > 0) some = true;
        if (i < kids.length) more = true;
    }
    if (!more) return null;
    // 先试着切，哪一格连一行都放不下，整行就挪到下一页。
    const cuts = [];
    for (const [c, kids, i, fits] of plan) {
        if (i >= kids.length) { cuts.push(false); continue; }
        const done = split(kids[i], fits, force && i == 0);
        if (!done && i == 0 && !force) {
            // 前面切开的拼回去。
            return undo(cuts, plan);
        }
        cuts.push(done);
        if (done) some = true;
    }
    if (!some) return null;
    const rest = row.cloneNode(false);
    rest.style.height = "";
    row.style.height = "";
    plan.forEach(([c, kids, i], k) => {
        const n = c.cloneNode(false);
        let e = i < kids.length ? (cuts[k] ? kids[i].nextElementSibling : kids[i]) : null;
        while (e) { const x = e.nextElementSibling; n.append(e); e = x; }
        rest.append(n);
    });
    return rest;
}

function undo(cuts, plan) {
    cuts.forEach((done, k) => {
        if (!done) return;
        const e = plan[k][1][plan[k][2]], r = e.nextElementSibling;
        if (e.localName == "table") {
            const same = [...r.rows].filter(w => !w.classList.contains("th"));
            e.tBodies[0].append(...same);
        } else e.append(...r.childNodes);
        r.remove();
    });
    return null;
}

const same = (a, b) => a && a.w == b.w && a.h == b.h;

async function flow() {
    const stage = div("stage"), open = document.body.classList.contains("open");
    document.body.append(stage);
    const hfs = all("template.hf"), noteText = all("template.note");
    const secs = all("template.sec").map(t => ({ ...JSON.parse(t.dataset.s), content: t.content }));
    for (const s of secs.flatMap(s => s.lead ? [s, s.lead] : [s])) {
        for (const k of ["w", "h", "mt", "mr", "mb", "ml", "hd", "ft"]) s[k] *= PX;
        s.cols = s.cols.map(c => c.map(v => v * PX));
    }
    const css = document.createElement("style"), sizes = new Map();
    document.head.append(css);
    const pages = [], marks = [];
    let page = null, number = 0;

    // 脚注按正文的宽度排好，记下多高。
    const notes = new Map();
    const note = (n, w) => {
        const key = n + "/" + w;
        if (!notes.has(key)) {
            const d = div("note", `width:${w}px`);
            d.append(noteText[n - 1].content.cloneNode(true));
            heights(d);
            stage.append(d);
            squeeze(d);
            tabs([d]);
            notes.set(key, { h: d.getBoundingClientRect().height, d });
            d.remove();
        }
        return notes.get(key);
    };
    const noteHeight = (refs, s) => {
        const w = s.w - s.ml - s.mr;
        return refs.reduce((h, f) => h + note(+f.dataset.n, w).h, 0);
    };

    // 页眉页脚：每节每种排一次，每页拿一份拷贝。
    const heads = new Map();
    const head = (s, which, kind) => {
        const i = s[which][kind];
        if (i === undefined || !hfs[i]) return null;
        const w = s.w - s.ml - s.mr, key = [i, which, w, s.ml, s.h, s.hd, s.ft, s.number % 2].join();
        if (!heads.has(key)) {
            const d = div("hf", `left:${s.ml}px;width:${w}px`);
            d.append(hfs[i].content.cloneNode(true));
            heights(d);
            stage.append(d);
            squeeze(d);
            tabs([d]);
            const h = d.getBoundingClientRect().height;
            const top = which == "head" ? s.hd : s.h - s.ft - h;
            d.style.top = top + "px";
            const float = div("layer");
            for (const a of all(".an", d)) if (!a.parentElement.closest(".an")) nest(a);
            const box = d.getBoundingClientRect();
            const moves = all(".an", d).filter(a => !a.parentElement.closest(".an")).map(a => {
                const p = a.closest(".p").getBoundingClientRect();
                return [a, p.top - box.top + top, a.offsetWidth, a.offsetHeight];
            });
            // 页眉自己的底色在整页的底上面，在浮动的东西下面。
            const band = d.querySelector(".band");
            if (band && getComputedStyle(band).backgroundColor != "rgba(0, 0, 0, 0)") {
                const r = band.getBoundingClientRect();
                float.append(div("shade", `left:${s.ml + r.left - box.left}px;top:${top + r.top - box.top}px;width:${r.width}px;height:${r.height}px;background:${band.style.background}`));
                band.style.background = "none";
            }
            for (const [a, y, aw, ah] of moves) {
                const [x, v] = where(JSON.parse(a.dataset.a), s, { x: s.ml, w }, y, aw, ah);
                a.style.left = x + "px";
                a.style.top = v + "px";
                if (JSON.parse(a.dataset.a).z < 0) a.style.zIndex = -2;
                float.append(a);
            }
            d.remove();
            heads.set(key, { d, float, h });
        }
        return heads.get(key);
    };

    // 浮动的框里还嵌着浮动的东西：按所在的那一格摆，框里的字绕开它。
    function nest(a) {
        for (const b of all(".an", a)) {
            if (b.parentElement.closest(".an") != a) continue;
            nest(b);
            const d = JSON.parse(b.dataset.a), host = b.closest(".p"), td = b.closest("td");
            const o = a.getBoundingClientRect(), p = host.getBoundingClientRect(), cs = td && getComputedStyle(td);
            const box = td ? td.getBoundingClientRect() : o;
            const x0 = box.left - o.left + (td ? parseFloat(cs.paddingLeft) : 0);
            const w = td ? td.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight) : o.width;
            const bw = b.offsetWidth, bh = b.offsetHeight, y0 = p.top - o.top;
            const at = (v, from, room, size) => typeof v == "number" ? from + v * PX
                : v[0] == "%" ? from + room * v.slice(1) : v == "center" ? from + (room - size) / 2 : v == "right" || v == "bottom" || v == "outside" ? from + room - size : from;
            const para = d.vr == "paragraph" || d.vr == "line";
            const x = at(d.x, x0, w, bw), y = para ? typeof d.y == "number" ? y0 + d.y * PX : y0 : at(d.y, 0, o.height, bh);
            b.style.left = x + "px";
            b.style.top = y + "px";
            if (d.wrap == "none" || !para) continue;
            const [gt, gr, gb, gl] = d.gap.map(v => v * PX);
            const L = x - x0, R = w - L - bw, left = d.side == "right" || d.side != "left" && L <= R;
            const whole = d.wrap == "topAndBottom" || Math.max(L, R) < 48;
            const t = Math.max(0, y - gt - y0), h = y + bh + gb - y0 - t;
            if (h <= 0) continue;
            const f = document.createDocumentFragment();
            const put = css => { const e = document.createElement("span"); e.className = "fl"; e.style.cssText = css; f.append(e); };
            const side = left ? "left" : "right";
            if (t > 0) put(`float:${side};width:0;height:${t}px`);
            put(`float:${side};clear:${side};width:${whole ? "100%" : (left ? L + bw + gr : R + bw + gl) + "px"};height:${h}px`);
            host.prepend(f);
        }
    }

    function where(a, s, col, y, w, h) {
        const H = { page: [0, s.w], margin: [s.ml, s.w - s.mr], leftMargin: [0, s.ml], rightMargin: [s.w - s.mr, s.w], insideMargin: [0, s.ml], outsideMargin: [s.w - s.mr, s.w] }[a.hr] || [col.x, col.x + col.w];
        const V = { page: [0, s.h], margin: [s.top ?? Math.abs(s.mt), s.bot ?? s.h - Math.abs(s.mb)], topMargin: [0, s.mt], bottomMargin: [s.h - s.mb, s.h], insideMargin: [0, s.mt], outsideMargin: [s.h - s.mb, s.h] }[a.vr];
        // 内侧、外侧看是单数页还是双数页。
        const low = s.number % 2 ? "inside" : "outside";
        const at = (v, [p, q], size) => typeof v == "number" ? p + v * PX : v[0] == "%" ? p + (q - p) * v.slice(1) : v == "left" || v == "top" || v == low ? p : v == "center" ? (p + q - size) / 2 : q - size;
        const x = at(a.x, H, w);
        // 跟着段落走的，跑出页面底边就往上收。
        const top = V ? at(a.y, V, h) : Math.max(0, Math.min(y + (typeof a.y == "number" ? a.y * PX : 0), s.h - h));
        return [x, top];
    }

    function newPage(s, first) {
        const from = s;
        // 首页可以有自己的纸和边距。
        if (first && s.lead) s = { ...s, ...s.lead };
        number = first && s.start != null ? s.start : number + 1;
        const key = s.w + "x" + s.h;
        if (!sizes.has(key)) {
            const n = "z" + sizes.size;
            sizes.set(key, n);
            css.textContent += `@page ${n}{margin:0;size:${s.w}px ${s.h}px}.${n}{page:${n};width:${s.w}px;height:${s.h}px}`;
        }
        s = { ...s, number };
        if (s.mirror && number % 2 == 0) s = { ...s, ml: s.mr, mr: s.ml, swapped: true };
        const el = div("page " + sizes.get(key));
        const kind = first && s.title ? "first" : s.even && number % 2 == 0 ? "even" : "default";
        const [h, f] = [head(s, "head", kind), head(s, "foot", kind)];
        const back = div("layer"), front = div("layer"), body = div("body");
        el.append(back, body, front);
        for (const x of [h, f]) if (x) back.append(x.float.cloneNode(true), x.d.cloneNode(true));
        if (s.edges) back.append(div("edge", s.edges));
        const top = s.mt >= 0 ? Math.max(s.mt, h ? s.hd + h.h : 0) : -s.mt;
        const bottom = s.h - (s.mb >= 0 ? Math.max(s.mb, f ? s.ft + f.h : 0) : -s.mb);
        Object.assign(s, { top, bot: bottom });
        page = { from, el, back, front, body, top, bottom, y: top, s, notes: [], notesH: 0, number, cols: [] };
        pages.push(page);
    }

    // 浮动的东西所在的栏，在表格里就是那一格。
    const cell = (a, x, w, top0) => {
        const td = a.closest("td");
        if (!td) return { x, w };
        const cs = getComputedStyle(td), l = parseFloat(cs.paddingLeft);
        return { x: td.getBoundingClientRect().left - top0.left + l + x, w: td.clientWidth - l - parseFloat(cs.paddingRight) };
    };

    // 收下一栏的内容，浮动的东西摆到页面上。
    function take(nodes, x, y, w, top0, s) {
        const col = div("col", `left:${x}px;top:${y}px;width:${w}px`);
        const moves = [];
        for (const n of nodes) {
            for (const o of (n.dataset.o ? [n] : []).concat(all("[data-o]", n))) {
                const i = o.dataset.o.indexOf(",");
                marks.push([JSON.parse(o.dataset.o.slice(i + 1)), +o.dataset.o.slice(0, i), pages.length - 1]);
            }
            for (const a of all(".an", n)) {
                if (a.parentElement.closest(".an")) continue;
                const p = a.closest(".p").getBoundingClientRect();
                moves.push([a, cell(a, x, w, top0), p.top - top0.top + y, a.offsetWidth, a.offsetHeight]);
            }
        }
        col.append(...nodes);
        for (const [a, c, py, aw, ah] of moves) {
            const d = JSON.parse(a.dataset.a);
            const [ax, ay] = where(d, s, c, py, aw, ah);
            a.style.left = ax + "px";
            a.style.top = ay + "px";
            a.style.zIndex = d.z;
            (d.behind ? page.back : page.front).append(a);
        }
        page.body.append(col);
        page.cols.push(col);
    }

    // 文字要绕开的东西：在段落里垫上空的浮动块，把地方占住。东西本身不动，翻到这页时再摆。
    function wrapAround(p, x, y, w, top0, s) {
        const jobs = new Map();
        for (const a of all(".an:not([data-ok])", p)) {
            a.dataset.ok = "";
            if (a.parentElement.closest(".an")) continue;
            const d = JSON.parse(a.dataset.a), host = a.closest(".p"), c = cell(a, x, w, top0);
            let aw = a.offsetWidth, ah = a.offsetHeight;
            const table = p.classList.contains("ft") && a.querySelector("table");
            const py = host.getBoundingClientRect().top - top0.top + y;
            let [ax, ay] = where(d, s, c, py, aw, ah);
            // 表格太大就排进正文里，能跨页；LibreOffice 的框不这样。
            if (table && !open && (ah > (page.bottom - page.top) * .5 || aw > w * .7)) {
                table.style.marginLeft = ax - x + "px";
                p.replaceWith(table);
                return true;
            }
            if (!a.dataset.nest && a.querySelector(".an")) {
                a.dataset.nest = "";
                nest(a);
                [aw, ah] = [a.offsetWidth, a.offsetHeight];
                [ax, ay] = where(d, s, c, py, aw, ah);
            }
            if (d.wrap == "none" || a.closest("td") && d.vr != "paragraph" && d.vr != "line") continue;
            const [gt, gr, gb, gl] = d.gap.map(v => v * PX);
            const [L, R] = [ax - c.x, c.x + c.w - ax - aw];
            if (L >= c.w || R >= c.w || ay + ah + gb <= py && d.vr == "paragraph" || ay > page.bottom) continue;
            // 按页面定位的，占的地方可能在前面几段旁边，从最早碰到的那段让起。
            let to = host;
            if (d.vr != "paragraph" && d.vr != "line" && !a.closest("td")) {
                for (let q = p.previousElementSibling; q && /^(p|gap)\b/.test(q.className); q = q.previousElementSibling) {
                    if (q.getBoundingClientRect().bottom - top0.top + y <= ay - gt) break;
                    if (q.classList.contains("p")) to = q;
                }
            }
            const ty = to.getBoundingClientRect().top - top0.top + y;
            if (ay + ah + gb <= ty) continue;
            const cs = getComputedStyle(to);
            const pad = k => parseFloat(cs["padding" + k]) + parseFloat(cs["margin" + k]);
            // 两边都不到一英寸，Word 就不往旁边放字了。
            const whole = d.wrap == "topAndBottom" || Math.max(L - gl, R - gr) < 96;
            const left = d.side == "right" || d.side != "left" && L <= R;
            const size = left ? L + aw + gr - pad("Left") : R + aw + gl - pad("Right");
            if (!jobs.has(to)) jobs.set(to, []);
            jobs.get(to).push({ side: whole ? "both" : left ? "left" : "right", t: Math.max(0, ay - gt - ty), b: ay + ah + gb - ty, size, host });
        }
        for (const [host, list] of jobs) {
            list.sort((a, b) => a.t - b.t);
            // 同一边上下重叠的并成一块。
            for (let i = 1; i < list.length;) {
                const [p, q] = [list.slice(0, i).find(o => o.side == list[i].side && o.b > list[i].t), list[i]];
                if (!p) { i++; continue; }
                p.b = Math.max(p.b, q.b);
                p.size = Math.max(p.size, q.size);
                list.splice(i, 1);
            }
            const f = document.createDocumentFragment(), low = { left: 0, right: 0 };
            const put = (side, clear, width, h) => {
                const e = document.createElement("span");
                e.className = "fl";
                e.style.cssText = `float:${side};clear:${clear};width:${width};height:${h}px`;
                f.append(e);
            };
            let from = 0;
            for (const j of list) {
                const side = j.side == "both" ? "left" : j.side;
                const t = Math.max(j.t, j.side == "both" ? Math.max(low.left, low.right) : low[side]);
                if (t >= j.b || j.size <= 0) continue;
                // 浮动块不会比前一块更高，空档从前一块的顶边量起。
                if (j.t > from) put(side, "none", "0", j.t - from);
                put(side, j.side, j.side == "both" ? "100%" : j.size + "px", j.b - t);
                from = t;
                if (j.side == "both") low.left = low.right = j.b; else low[side] = j.b;
            }
            // 图形所在的段挪到下一页时，垫在别的段里的也要一起撤掉。
            for (const j of list) if (j.host != host) (j.host.far ||= []).push(...f.children);
            host.prepend(f);
        }
        return false;
    }
    const unwrap = p => {
        for (const a of all(".an[data-ok]", p)) delete a.dataset.ok;
        for (const f of all(".fl", p)) if (!f.closest(".an")) f.remove();
        for (const e of [p, ...all(".p", p)]) {
            for (const f of e.far || []) f.remove();
            delete e.far;
        }
    };

    // 装满一栏。`fresh`：这一栏从页面顶上开始。
    function fill(feed, s, x, y, w, room, fresh, auto) {
        const b = feed.el;
        b.style.width = w + "px";
        if (!b.children.length) feed.more();
        const lead = b.firstElementChild;
        if (auto && lead) lead.style.marginTop = "0";
        if (auto && lead && lead.classList.contains("gap")) lead.remove();
        const top0 = b.getBoundingClientRect();
        const refs = [];
        let need = 0;
        const cost = f => f.length ? noteHeight(f, s) + (page.notes.length ? 0 : 12) : 0;
        const done = (i, why) => {
            const nodes = [...b.children].slice(0, i);
            const last = nodes[nodes.length - 1];
            const h = last ? Math.max(0, last.getBoundingClientRect().bottom - top0.top) : 0;
            const used = nodes.flatMap(noteRefs);
            take(nodes, x, y, w, top0, s);
            if (used.length) {
                if (!page.notes.length) page.notesH += 12;
                page.notes.push(...used);
                page.notesH += noteHeight(used, s);
            }
            return { why, h, n: i };
        };
        for (let i = 0; ;) {
            const c = b.children[i];
            if (!c) {
                if (feed.more()) continue;
                return done(i, "end");
            }
            if (c.classList.contains("brk")) {
                const kind = c.dataset.b;
                c.remove();
                if (kind == "before" && i == 0 && fresh) continue;
                return done(i, kind == "column" ? "column" : "page");
            }
            if (c.querySelector(".an:not([data-ok])") && wrapAround(c, x, y, w, top0, s)) continue;
            const f = noteRefs(c);
            const fits = (py, more) => py - top0.top + (more.length || need ? cost(refs.concat(more)) : 0) <= room + .7;
            if (fits(c.getBoundingClientRect().bottom, f)) {
                refs.push(...f);
                if (f.length) need = 1;
                i++;
                continue;
            }
            const first = i == 0 && fresh;
            if (split(c, fits, false)) return done(i + 1, "full");
            // 和下一段连在一起的标题，跟着挪过去。
            let j = i;
            while (j > 0 && (b.children[j - 1].classList.contains("kn") || b.children[j - 1].classList.contains("gap"))) j--;
            if (j == 0 && fresh) j = i;
            if (j > 0 || !first) {
                for (const n of [...b.children].slice(j, i + 1)) if (n.querySelector("[data-ok]")) unwrap(n);
                return done(j, "full");
            }
            if (split(c, fits, true)) return done(1, "full");
            return done(1, "full");
        }
    }

    // 最后一段分栏：各栏拉平。
    function balance(feed, s, y, room) {
        if (feed.left > 400 || s.cols.some(c => Math.abs(c[0] - s.cols[0][0]) > 1)) return null;
        while (feed.more(400));
        const b = feed.el, n = s.cols.length;
        if (b.querySelector(".brk,.fn") || all(".an", b).some(a => JSON.parse(a.dataset.a).wrap != "none")) return null;
        const w = s.w - s.ml - s.mr;
        const css = `width:${w}px;columns:${n};column-gap:${s.cols[0][1]}px;column-fill:balance;max-height:${room}px`;
        b.style.cssText = css;
        const ok = b.scrollWidth <= b.clientWidth + 2 && b.scrollHeight <= b.clientHeight + 2;
        const h = b.getBoundingClientRect().height, top0 = b.getBoundingClientRect();
        if (ok) {
            take([...b.children], s.ml, y, w, top0, s);
            page.cols[page.cols.length - 1].style.cssText += ";" + css;
            let x = s.ml;
            if (s.sep) for (const [w, gap] of s.cols.slice(0, -1)) {
                page.back.append(div("sep", `left:${x + w + gap / 2}px;top:${y}px;height:${h}px`));
                x += w + gap;
            }
        }
        b.style.cssText = "";
        return ok ? h : null;
    }

    for (let si = 0; si < secs.length; si++) {
        let s = secs[si];
        const next = secs[si + 1];
        const joined = s.type == "continuous" && same(page && page.from, s);
        if (!joined) {
            newPage(s, true);
            const odd = page.number % 2;
            if (si && s.start == null && (s.type == "oddPage" && !odd || s.type == "evenPage" && odd)) newPage(s, true);
        }
        const feed = new Feed(s.content, stage);
        let auto = false;
        for (let guard = 0; guard < 20000; guard++) {
            const live = page.from == s ? page.s : s, cols = live.cols;
            const p = { ...live, number: page.number, ml: page.s.ml, mr: page.s.mr, top: page.top, bot: page.bottom };
            const room = () => page.bottom - page.y - page.notesH;
            const y0 = page.y, fresh = y0 <= page.top + .5;
            let x = p.ml, low = 0, why = "full";
            if (cols.length > 1 && s.level && next && next.type == "continuous" && same(s, next)) {
                const h = balance(feed, p, y0, room());
                if (h != null) { page.y = y0 + h; why = "end"; break; }
            }
            for (const [k, [w, gap]] of cols.entries()) {
                const r = fill(feed, p, x, y0, w, room(), fresh, auto);
                low = Math.max(low, r.h);
                why = r.why;
                auto = why == "full";
                if (s.sep && k + 1 < cols.length) page.back.append(div("sep", `left:${x + w + gap / 2}px;top:${y0}px;height:${page.bottom - y0}px`));
                x += w + gap;
                if (why == "end" || why == "page") break;
            }
            page.y = y0 + low;
            if (why == "end") break;
            newPage(s, false);
        }
        feed.el.remove();
    }
    if (!pages.length) newPage({ w: 794, h: 1123, mt: 96, mb: 96, ml: 96, mr: 96, hd: 48, ft: 48, head: {}, foot: {} }, true);

    // 收尾：脚注、页码、竖直居中。
    const total = pages.length;
    const count = new Map();
    for (const p of pages) count.set(p.s.content, (count.get(p.s.content) || 0) + 1);
    const late = [];
    for (const p of pages) {
        const s = p.s;
        if (p.notes.length) {
            const box = div("notes", `left:${s.ml}px;width:${s.w - s.ml - s.mr}px;bottom:${s.h - p.bottom}px`);
            box.append(div("rule"));
            p.notes.forEach((f, i) => {
                const n = note(+f.dataset.n, s.w - s.ml - s.mr).d.cloneNode(true);
                if (s.each && f.textContent) {
                    const mark = s.marks ? s.marks[i] || i + 1 : i + 1;
                    f.textContent = mark;
                    for (const r of all(".fr", n)) r.textContent = mark;
                }
                box.append(n);
            });
            p.el.append(box);
        }
        for (const e of all(".pg", p.el)) {
            const n = e.dataset.f == "NUMPAGES" ? total : e.dataset.f == "SECTIONPAGES" ? count.get(s.content) : s.names ? s.names[p.number - 1] || p.number : p.number;
            e.textContent = n;
            const t = e.closest("[data-t]");
            if (t && !late.includes(t)) late.push(t);
        }
        if (s.va == "center" || s.va == "bottom") {
            const free = Math.max(0, p.bottom - p.notesH - p.y) / (s.va == "center" ? 2 : 1);
            for (const c of p.cols) c.style.transform = `translateY(${free}px)`;
        }
    }
    stage.remove();
    for (const t of all("template")) t.remove();
    document.body.append(...pages.map(p => p.el));
    // 页码的位数定了，靠右的制表符重新算。
    for (const t of late) for (const b of own(".tab", t)) { b.style.width = ""; b.innerHTML = ""; }
    tabs(late);
    return { marks };
}
