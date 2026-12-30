// 在 Edge 里跑：给图片上内容、算行高和制表符，文字文档还要分页。
// 长度一律用 CSS 像素，1pt = 4/3px。
"use strict";
const PX = 4 / 3;
const all = (s, e = document) => [...e.querySelectorAll(s)];

// 不在文档树里的内容（模板）也要管到。
const roots = () => [document, ...all("template").map(t => t.content)];

// 解不开的图片：第几张。
const broken = new Set();
async function pictures() {
    const urls = P.map(d => {
        const [head, body] = [d.slice(5, d.indexOf(";")), d.slice(d.indexOf(",") + 1)];
        return URL.createObjectURL(new Blob([Uint8Array.from(atob(body), c => c.charCodeAt(0))], { type: head }));
    });
    // 先都装一遍，后面用到时马上就有。
    await Promise.all(urls.map((u, n) => {
        const i = new Image();
        i.src = u;
        return i.decode().catch(() => { if (!i.naturalWidth) broken.add(n); });
    }));
    // 字里填的图片在样式里用变量引用；解不开的换成字自己的颜色。
    urls.forEach((u, n) => document.documentElement.style.setProperty(
        "--p" + n, broken.has(n) ? "linear-gradient(currentcolor,currentcolor)" : `url("${u}")`));
    const waits = [];
    for (const r of roots()) {
        for (const e of all("[data-p]", r)) {
            const u = urls[+e.dataset.p];
            if (broken.has(+e.dataset.p)) {
                // 留一个写明了的框，不能像什么都没有一样。
                const box = document.createElement(e.localName == "img" ? "div" : "span");
                if (e.localName == "img") {
                    box.className = "miss " + e.className;
                    box.style.cssText = e.style.cssText;
                    box.textContent = LOST;
                    e.replaceWith(box);
                } else {
                    const g = e.closest("svg"), up = g && g.parentElement;
                    if (up && !up.querySelector(":scope>.lost")) {
                        box.className = "miss lost";
                        box.textContent = LOST;
                        g.after(box);
                    }
                }
                continue;
            }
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

// 整节竖排时，草稿台逆时针转了 90 度，量出来的方块就和横排的一样；
// 不跟着转的几样（`offsetWidth` 这些）从这里拿。
let V = false;
const longOf = e => V ? e.offsetHeight : e.offsetWidth, innerOf = e => V ? e.clientHeight : e.clientWidth;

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
        const f = { h, raw: s.getBoundingClientRect().height, family: cs.fontFamily, size: cs.fontSize, up: flow && cs.getPropertyValue("--up") == "1" };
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

// 挨着的标点，Word 收掉中间的半个空：句读和右括号后面跟着标点，收它的右半；
// 冒号、左括号后面跟着左括号，收那个左括号的左半。
const SET = document.getElementById("set") && document.getElementById("set").dataset;
const SHUT = "、。，．）》」』】〕〉｝］”’", OPEN = "（《「『【〔〈｛［“‘", MID = "：；·";
const PAIR = new RegExp(`[${SHUT}][${SHUT}${OPEN}${MID}]|[${OPEN}${MID}][${OPEN}]`);
function snug(ts) {
    let last = null;
    for (const t of ts) {
        const texts = leaves(t);
        for (const n of texts) {
            if (n.nodeType != 3 || n.parentElement.classList.contains("hw")) { last = null; continue; }
            // 引号用的是西文字体的时候本来就窄。
            const wide = c => "e" in t.dataset || !"“”‘’·".includes(c);
            const s = n.data;
            if (last && wide(s[0]) && PAIR.test(last.data.slice(-1) + s[0])) pinch(last, last.data.length - 1);
            for (let i = s.length - 1; i > 0; i--)
                if (PAIR.test(s[i - 1] + s[i]) && wide(s[i - 1]) && wide(s[i])) pinch(n, i - 1);
            last = s && wide(s.slice(-1)) ? tail(t) : null;
        }
    }
}

// 两端对齐的段落，Word 断行时会为行末的标点破例：
// 一是伸出去，只差最后一个标点放不下，就让它站到边界外面；
// 二是挤一挤，这一行的标点每个最多让出半格（文件里说了“压缩标点”才行），
// 西文空格每个最多让出四分之一（Word 2013 起的文件才行），能多放一个字就多放。
// 做法是给标点加负的字距（行末的负边距浏览器不认），让浏览器自己把后面的字提上来。先按左对齐排，才看得出一行还空多少。
const HANG = SET && SET.ja == "1" ? "、。，．）」』】”’,." : "、。，．：；！？）》」』】〕〉｝］”’％℃),.!?;:%";
const LAST = "、。，．：；！？）》」』】〕〉｝］”’％℃),.!?;:%…—～ーヽヾゝゞ々", GIVE = SHUT + OPEN + MID;
const HANGS = new RegExp(`[${HANG.replace(/[\]]/, "\\]")}]`), GIVES = new RegExp(`[${GIVE}]`);
function trim(list) {
    if (!SET) return;
    const jobs = [];
    for (const r of list) for (const p of (r.matches("[data-l]") ? [r] : []).concat(all("[data-l]", r))) {
        const s = p.textContent;
        if (s.length < 8 || !HANGS.test(s) && !GIVES.test(s) && !(SET.lean == "1" && s.includes(" "))) continue;
        for (const e of own(".hg", p)) relax(e);
        const cs = getComputedStyle(p);
        if (cs.textAlign != "justify" || cs.writingMode != (V ? "vertical-rl" : "horizontal-tb") || cs.direction == "rtl") continue;
        jobs.push({ p, size: parseFloat(cs.fontSize), end: parseFloat(cs.paddingInlineEnd) + parseFloat(cs.borderInlineEndWidth), at: 0 });
    }
    if (!jobs.length) return;
    for (const j of jobs) j.p.classList.add("loose");
    for (const j of jobs) {
        const h = j.p.getBoundingClientRect().height;
        j.line = parseFloat(getComputedStyle(j.p).lineHeight) || j.size * 1.3;
        j.over = h < j.line * 1.5;
    }
    let live = jobs.filter(j => !j.over);
    const r = document.createRange();
    for (let round = 0; live.length && round < 400; round++) {
        for (const j of live) j.act = step(j, r);
        live = live.filter(j => j.act);
        for (const j of live) j.act = j.act.map(([i, w]) => {
            // 从后往前包，前面的位置才不会变。
            const [n, from] = j.find(i);
            const e = n.data.length == 1 && /\b(hw|px)\b/.test(n.parentElement.className) ? n.parentElement : pinch(n, i - from, "px");
            e.dataset.was = e.style.letterSpacing;
            e.classList.add("hg");
            e.style.letterSpacing = w.toFixed(3) + "px";
            return e;
        });
        // 空格整行一起压。
        for (const j of live) if (j.blank) {
            const [from, to, w] = j.blank;
            j.blank = null;
            j.read();
            for (const [n, at] of j.leaves) {
                if (n.nodeType != 3 || at >= to || at + n.data.length <= from) continue;
                const a = Math.max(0, from - at), b = Math.min(n.data.length, to - at);
                if (!n.data.slice(a, b).includes(" ")) continue;
                const e = pinch(n, a, "ws hg", b - a);
                e.style.wordSpacing = w.toFixed(3) + "px";
                j.act.push(e);
            }
        }
    }
    for (const j of jobs) j.p.classList.remove("loose");
}
const relax = e => {
    e.style.letterSpacing = e.dataset.was || "";
    e.style.wordSpacing = "";
    e.classList.remove("hg");
};
// 从 `j.at` 那一行往下看，找到第一处要破例的；没有就返回 null。
function step(j, r) {
    const read = j.read = () => {
        j.leaves = [];
        j.text = "";
        for (const n of leaves(j.p)) {
            j.leaves.push([n, j.text.length]);
            j.text += n.nodeType == 3 ? n.data : "\uFFFC";
        }
    };
    if (!j.leaves || j.act) read();
    const find = j.find = i => {
        let [a, b] = [0, j.leaves.length - 1];
        while (a < b) { const m = (a + b + 1) >> 1; if (j.leaves[m][1] <= i) a = m; else b = m - 1; }
        return j.leaves[a];
    };
    const box = i => {
        const [n, from] = find(i);
        if (n.nodeType == 1) return n.getBoundingClientRect();
        r.setStart(n, i - from);
        r.setEnd(n, i - from + 1);
        return r.getBoundingClientRect();
    };
    const T = j.text, N = T.length;
    // 折掉的空格没有形状，看下一个。
    const low = i => { for (let q; i < N; i++) if ((q = box(i)).height) return q.bottom; return Infinity; };
    // 上一轮提上来的字，真提上来了没有。
    if (j.act) {
        const [s, e] = j.moved;
        if (low(s) > j.base + j.line * .5) {
            j.act.forEach(relax);
            j.at = s;
        } else j.at = e;
        j.base = null;
    }
    while (j.at < N) {
        const at = j.at, base = j.base ?? low(at);
        const same = i => low(i) <= base + j.line * .5;
        if (!isFinite(base)) return null;
        // 下一行从哪个字开始：先按上一行的字数猜。
        let a = at, b = N, go = j.per || Math.max(4, Math.floor(longOf(j.p) / j.size));
        for (let i = Math.min(N - 1, at + go), k = 2; ; ) {
            if (same(i)) { a = i; if (i == N - 1) return null; i = Math.min(N - 1, i + k); k *= 2; if (b < N) break; }
            else { b = i; if (i - k <= a) break; i -= k; k *= 2; if (a > at) break; }
        }
        while (b - a > 1) { const m = (a + b) >> 1; if (same(m)) a = m; else b = m; }
        const s = b;
        j.per = Math.max(2, s - at);
        j.at = s;
        j.base = null;
        // 不能拆开的一块：前面的左括号、一个字（或一个词）、后面跟着的标点。
        let e = s;
        while (e < N && OPEN.includes(T[e])) e++;
        if (west(T[e])) while (e < N && west(T[e]) && !(T[e - 1] == "-" && e > s + 1)) e++; else e++;
        while (e < N && LAST.includes(T[e])) e++;
        if (e > N || e - s > 40 || T.slice(s, e).includes("\uFFFC") || T[s - 1] == "\uFFFC") continue;
        const hang = HANG.includes(T[e - 1]) && !j.p.classList.contains("nh");
        const soft = SET.squeeze == "1", lean = SET.lean == "1";
        if (!hang && !soft && !lean) continue;
        let t = s - 1;
        while (t > at && T[t] == " ") t--;
        const edge = j.edge ??= j.p.getBoundingClientRect().right - j.end;
        let room = edge - box(t).right;
        // 数一数能省出多少，怎么都不够的就不细量了。
        let han = 0, give = 0;
        for (let i = s; i < e; i++) if (HAN.test(T[i])) han += j.size * .98;
        for (let i = at; i < e; i++) if (soft && GIVE.includes(T[i])) give += j.size * .52; else if (lean && T[i] == " ") give += j.size * .16;
        if (han - room > Math.max(give, hang ? j.size * .05 : 0)) continue;
        const first = box(s), last = box(e - 1);
        if (Math.abs(first.bottom - last.bottom) > j.line * .5) continue;
        // 空格都一样宽，量一个就够。
        const inner = T.slice(at, t).indexOf(" ") + at, blanks = s - 1 - t;
        const blank = inner >= at ? box(inner).width : blanks ? j.size / 4 : 0;
        const wide = last.right - first.left + blanks * blank;
        // 放得下却没放，是被别的东西挡住的。
        if (wide <= room - .5) continue;
        // 汉字和西文之间还有一道空。
        const kind = c => /[A-Za-z0-9\u00C0-\u024F]/.test(c) ? 1 : HAN.test(c) ? 2 : 0;
        if (kind(T[s - 1]) + kind(T[s]) == 3) room -= j.size / 8;
        const act = [], now = i => {
            const e = find(i)[0].parentElement, v = parseFloat(getComputedStyle(e).letterSpacing) || 0;
            return [v, e.classList.contains("hw")];
        };
        if (hang && e - s > 1 && wide - last.width <= room + .05) act.push([e - 1, now(e - 1)[0] - last.width]);
        else if (soft || lean) {
            const all = [];
            let most = 0;
            if (soft) for (let i = at; i < e; i++) if (GIVE.includes(T[i])) {
                const w = box(i).width, [v, half] = now(i);
                if (w < j.size * .8 || half) continue;
                all.push([i, v]);
                most += w / 2;
            }
            const need = Math.max(0, wide - room) + .1, spaces = lean ? T.slice(at, e).split(" ").length - 1 : 0;
            most += spaces * blank * .243;
            if (need > most + .1) continue;
            const k = need / most;
            for (const [i, v] of all) act.push([i, v - k * box(i).width / 2]);
            if (spaces) j.blank = [at, e, -k * blank * .243];
        }
        if (!act.length && !j.blank) continue;
        j.base = base;
        j.moved = [s, e];
        return act.reverse();
    }
    return null;
}
const HAN = /[\u2E80-\u2FFF\u3040-\u9FFF\uF900-\uFAFF]/;
// 西文的词：到空格或者汉字、全角标点为止。
const west = c => !!c && c != " " && c != "\u3000" && c != "\uFFFC" && !HAN.test(c) && !SHUT.includes(c) && !OPEN.includes(c) && !/[\u2010-\u3040\uFF00-\uFFEF]/.test(c);
const tail = t => { while (t && t.nodeType != 3) t = t.lastChild; return t; };
function pinch(n, i, name = "hw", count = 1) {
    const c = n.splitText(i);
    c.splitText(count);
    const e = document.createElement("span");
    e.className = name;
    c.replaceWith(e);
    e.append(c);
    // 这一段自己另有字距的，在那上面减。
    if (name == "hw") {
        const cs = getComputedStyle(e.parentElement), v = parseFloat(cs.letterSpacing);
        if (v) e.style.letterSpacing = v - parseFloat(cs.fontSize) / 2 + "px";
    }
    return e;
}

// 比字高的东西（图片、公式、注音）所在的行：文档有网格时，行高也凑成网格的整数倍，东西居中。
// 没有网格的，公式也不能只占笔画那么高：上下留一点空，至少有文字的一行高，不然会压到邻行。
// 单独一行的公式太宽，就在等号、加减号前面断开。
function roomy(list) {
    if (SLIDES) return;
    const jobs = [];
    for (const r of list) {
        for (const m of (r.matches(".mp") ? [r] : []).concat(all(".mp", r))) for (const e of [...m.children]) {
            const p = m.closest("[data-l]");
            if (e.localName != "math" || !p || !e.querySelector(".bk")) continue;
            const row = e.firstElementChild, box = m.getBoundingClientRect();
            if (row.getBoundingClientRect().width && Math.max(e.scrollWidth, row.scrollWidth, wideOf(e)) <= box.width + 1) continue;
            jobs.push([e]);
        }
    }
    for (const [e] of jobs) {
        const s = document.createElement("span");
        s.className = "mw";
        for (const row of [...e.children]) {
            const m = document.createElementNS("http://www.w3.org/1998/Math/MathML", "math");
            m.setAttribute("displaystyle", "true");
            m.append(row);
            s.append(m);
        }
        e.replaceWith(s);
    }
    const grown = [];
    for (const r of list) for (const p of (r.matches("[data-l]") ? [r] : []).concat(all("[data-l]", r))) {
        const m = /^([ma])([\d.]+)(?:g([\d.]+))?/.exec(p.dataset.l);
        if (!m) continue;
        const grid = m[3] ? m[3] * PX : 0, least = m[1] == "a" ? m[2] * PX : 0;
        const things = own(grid ? ".il,img,math,ruby" : "math", p).filter(e => !e.closest(".nb") && !e.parentElement.closest(".il,.an,math,ruby"));
        if (!things.length) continue;
        const t = own(".t", p).find(t => t.textContent.trim() && !t.querySelector(".il,img,math,ruby")) || own(".t", p)[0];
        const f = t && natural.get(t.className);
        const size = f ? parseFloat(f.size) : t && parseFloat(getComputedStyle(t).fontSize) || 14, h = f ? f.h : size * 1.29;
        const bare = !leaves(p).some(n => n.nodeType == 3 && /[^\s\u200B]/.test(n.data));
        for (const e of things) {
            const k = m[1] == "m" ? +m[2] : 1;
            if (e.getAttribute("display") == "block") { grown.push({ e, block: true, size, h, grid, least, k }); continue; }
            const box = document.createElement("span"), s = document.createElement("span");
            box.className = "nb";
            s.className = "su";
            e.replaceWith(box);
            box.append(s, e);
            grown.push({ e, s, p, size, h, bare: bare && e.localName != "math" && e.localName != "ruby", grid, least, k });
        }
    }
    let line = null;
    for (const g of grown) {
        if (g.block) {
            const n = g.e.getBoundingClientRect().height;
            g.more = (g.grid ? Math.max(Math.ceil(n / g.grid - .005) * g.grid, g.grid * g.k)
                : Math.max((n + g.size * .24) * g.k, g.h * g.k, g.least)) - n;
            continue;
        }
        const base = g.s.getBoundingClientRect().bottom, q = g.e.getBoundingClientRect();
        let top = base - q.top, low = q.bottom - base;
        if (g.e.localName == "ruby") {
            const t = g.e.querySelector("rt");
            top = t ? parseFloat(getComputedStyle(t.querySelector(".t") || t).fontSize) * 1.15 : 0;
            const down = g.size * .141 + (g.h - g.size) / 2;
            top += g.h - down;
            low = down;
        } else if (!g.bare) {
            const down = g.size * .141 + (g.h - g.size) / 2;
            if (!g.grid) {
                top += g.size * .12;
                low += g.size * .12;
                g.one = top <= g.h - down + .5 && low <= down + .5;
            }
            top = Math.max(top, g.h - down);
            low = Math.max(low, down);
        }
        // 一行里有几个高东西的，合起来算。
        g.of = line && line.p == g.p && Math.abs(line.base - base) < 2 ? line : line = { p: g.p, base, top: 0, low: 0 };
        line.top = Math.max(line.top, top);
        line.low = Math.max(line.low, low);
    }
    for (const g of grown) if (!g.block) {
        const { top, low } = g.of, n = top + low;
        if (!g.grid) {
            g.H = Math.max(n * g.k, g.least);
            g.low = low + (g.H - n) / 2;
            continue;
        }
        const H = Math.max(Math.ceil(n / g.grid - .005), 1) * g.grid;
        g.H = Math.max(H, g.grid * g.k);
        g.low = low + (g.H - n) / 2;
        g.one = H <= g.grid * 1.01;
    }
    for (const g of grown) if (g.block) {
        if (g.more > .5) g.e.style.marginBlock = (g.more / 2).toFixed(2) + "px";
    } else if (!g.one) {
        g.s.style.blockSize = g.H.toFixed(2) + "px";
        g.s.style.verticalAlign = (-g.low).toFixed(2) + "px";
    }
}
const wideOf = e => {
    let a = Infinity, b = -Infinity;
    for (const c of e.children) { const q = c.getBoundingClientRect(); a = Math.min(a, q.left); b = Math.max(b, q.right); }
    return b - a;
};

// Hangul 的行：字和当成一个字的图都靠着行的上沿，多出来的 `more` 在下面。
// 一栏、一格的最后一行，下面不留这些。
function lift(p, ts, more) {
    const half = more / 2 + "px", up = e => { e.style.position = "relative"; e.style.insetBlockStart = "-" + half; };
    const pics = own(".il", p);
    for (const e of pics) {
        const cs = getComputedStyle(e), side = n => parseFloat(cs["margin" + n]) || 0;
        // 图的底边比字的基线低，低整个高度的百分之十五。
        const h = e.offsetHeight + side("Top") + side("Bottom");
        e.style.marginTop = side("Top") + more / 2 + "px";
        e.style.marginBottom = side("Bottom") + more / 2 + "px";
        e.style.verticalAlign = -(h * .15 + more / 2) + "px";
        up(e);
    }
    for (const e of own("math", p)) e.style.marginBlock = half;
    if (pics.length || "x" in p.dataset || p.querySelector(".an")) {
        for (const t of ts) if (!t.parentElement.closest(".t")) up(t);
    } else up(p);
    if (!p.nextElementSibling && p.parentElement?.closest("td,.tx,.hf")) p.style.marginBlockEnd = -more + "px";
    else p.dataset.s = more;
}

// data-l：m1.5 几倍行距，x12 固定值，a12 最小值；后面 g15.6 是文档网格的行距。
// 一行有多高由段落自己撑着，字体不同的字不各撑各的，不然基线对不齐，行会变高。
function heights(root) {
    measure(root);
    const open = document.body.classList.contains("open"), flow = document.body.classList.contains("flow");
    for (const p of all("[data-l]", root)) {
        const m = /^([mxahsfl])([\d.]+)(?:g([\d.]+))?/.exec(p.dataset.l);
        const v = +m[2], grid = m[3] ? +m[3] * PX : 0;
        // Hangul 的行距按字号算，不按字体的行高算；字靠着行的上沿。
        const top = "hsfl".includes(m[1]);
        const of = (n, size) => {
            if (m[1] == "h") return size * v;
            if (m[1] == "s") return size + v * PX;
            if (m[1] == "f") return v * PX;
            if (m[1] == "l") return Math.max(size, v * PX);
            if (m[1] == "x") return v * PX;
            if (grid) {
                n = Math.max(1, Math.ceil(n / grid - .02)) * grid;
                // 有网格时，几倍行距说的是几倍网格，不是几倍字高。
                if (m[1] == "m") return Math.max(n, grid * v);
            }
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
        let kinds = [...share].map(([c, n]) => ({ c, n, h: of(natural.get(c).h, parseFloat(natural.get(c).size)) }));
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
        const more = top ? lead.h - parseFloat(f.size) : open && flow && m[1] == "m" ? lead.h - lead.h / v : 0;
        if (top && more > .5) lift(p, ts, more);
        else if (more > .5 && !p.querySelector("svg,img,.s")) {
            // 有底色、边框的，框不动，只把字往上提。
            if ("x" in p.dataset) for (const t of ts) t.style.cssText += `;position:relative;top:${-more / 2}px`;
            else p.style.translate = `0 ${-more / 2}px`;
        }
        const tall = new Map(kinds.filter(k => k.h > lead.h * 1.001).map(k => [k.c, k.h]));
        if (tall.size) for (const t of ts) if (tall.has(t.className)) t.style.lineHeight = tall.get(t.className) + "px";
        // 升高、降低的字，行跟着长高；写死了行高的不管。
        if (flow && m[1] != "x") for (const t of ts) if (natural.get(t.className).up) t.style.lineHeight = natural.get(t.className).h + "px";
        if (flow) for (const t of ts) if ("h" in t.dataset) {
            const more = ((tall.get(t.className) || lead.h) - natural.get(t.className).raw) / 2;
            if (more > .2) t.style.paddingBlock = more.toFixed(2) + "px";
        }
        if (flow && PAIR.test(p.textContent) && SET && SET.kern == "1") snug(ts);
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
            const box = p.getBoundingClientRect(), cs = getComputedStyle(p), rtl = cs.direction == "rtl";
            const zoom = longOf(p) ? box.width / longOf(p) : 1;
            const shift = parseFloat(cs.marginInlineStart) / PX, here = t.getBoundingClientRect();
            const x = (rtl ? box.right - here.right : here.left - box.left) / zoom / PX + shift;
            const room = box.width / zoom / PX - parseFloat(cs.paddingInlineEnd) / PX + shift;
            // 悬挂缩进的位置也算一个制表位。
            const hang = parseFloat(cs.paddingInlineStart) / PX + shift;
            const own = stops.filter(s => s[0] > x + .3);
            if (parseFloat(cs.textIndent) < 0 && hang > x + (t.classList.contains("in") ? -.3 : .3)) own.push([hang, "left", ""]);
            own.sort((a, b) => a[0] - b[0]);
            let stop = own[0];
            if (t.dataset.pt) {
                // 按版心或段落的边对齐的制表符，不看制表位。
                const [to, side, lead] = t.dataset.pt.split(","), up = getComputedStyle(p.parentElement);
                const [a, b] = to == "indent" ? [hang, room] : [0, (innerOf(p.parentElement) - parseFloat(up.paddingInlineStart) - parseFloat(up.paddingInlineEnd)) / PX];
                stop = [side == "center" ? (a + b) / 2 : side == "right" ? b : a, side || "left", lead];
            } else if (!stop) {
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
                const end = t.dataset.pt ? stop[0] : Math.min(stop[0], room > x ? room : stop[0]);
                w = end - x - (/^c/.test(kind) ? wide / 2 : wide);
            } else if (stop[0] > room + 200) {
                w = Math.max(room - x, 0);
            }
            jobs.push([t, Math.max(w, 1), stop[2]]);
        }
        if (!jobs.length) break;
        for (const [t, w, lead] of jobs) {
            t.style.inlineSize = w + "pt";
            const c = LEAD[lead], near = t.closest(".t");
            const line = near && getComputedStyle(near).textDecorationLine.includes("underline");
            t.innerHTML = c ? `<span class="ld">${c.repeat(Math.min(500, Math.ceil(w / 1.5)))}</span>` : line ? '<span class="ud"></span>' : "";
        }
    }
}

// 字符缩放、艺术字：量了才知道缩多少。
function squeeze(root) {
    const v = all(".nar:not([style])", root).map(e => [e, e.getBoundingClientRect().width]);
    for (const [e, w] of v) e.style.cssText = `inline-size:${w * e.dataset.k}px;transform:${V ? "scaleY" : "scaleX"}(${e.dataset.k})`;
    // 调整宽度：短的拉开字距，长的压扁。
    const fixed = all(".fw:not([style])", root).map(e => [e, e.getBoundingClientRect().width, e.dataset.w * PX]);
    for (const [e, w, to] of fixed) {
        const n = [...e.textContent].length;
        e.style.cssText = `inline-size:${to}px;` + (w > to ? `transform:${V ? "scaleY" : "scaleX"}(${to / w})` : n > 1 ? `letter-spacing:${(to - w) / (n - 1)}px` : "");
    }
    for (const e of all(".art:not([transform])", root)) {
        const b = e.getBBox();
        if (b.width && b.height) e.setAttribute("transform", `scale(${e.dataset.w / b.width} ${e.dataset.h / b.height}) translate(${-b.x} ${-b.y})`);
    }
}

// 竖排的格子：一行字的长短是格子的高，格子有多高听别的格子的；那样放不下的，再把这一行撑高。
function stand(root) {
    const list = all("td>.turn", root).filter(e => e.isConnected);
    if (!list.length) return;
    for (const e of list) e.style.cssText += ";position:absolute;height:0";
    const room = td => {
        const s = getComputedStyle(td);
        return [td.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight), td.clientHeight - parseFloat(s.paddingTop) - parseFloat(s.paddingBottom)];
    };
    const sizes = list.map(e => room(e.parentElement));
    list.forEach((e, i) => {
        const [w, h] = sizes[i];
        const put = h => { e.style.height = h + "px"; };
        e.style.width = w + "px";
        const wide = h => {
            put(h);
            const all = [...e.children].map(c => c.getBoundingClientRect());
            return Math.max(...all.map(r => r.right)) - Math.min(...all.map(r => r.left)) <= w + 1;
        };
        let [a, b] = [h, h];
        if (!e.classList.contains("fixed")) {
            // 至少放得下最长的一个词，最多撑到一行写完。
            e.style.height = "min-content";
            [a, b] = [Math.max(h, e.offsetHeight), 1200];
        }
        if (b > a && e.children.length && !wide(a)) {
            if (wide(b)) while (b - a > 2) { const m = (a + b) / 2; if (wide(m)) b = m; else a = m; }
            a = b;
        }
        put(a);
        e.style.position = "";
    });
}

// 跟着文字变高的框：存下来的高放不下，就按量出来的加高，形状一起拉长。
function grow(root) {
    const jobs = [];
    for (const t of all(".tx.grow", root)) {
        const s = t.parentElement, box = s.parentElement;
        // 组合里的不动，动了和别的对不上。
        if (!box || !/\b(il|an)\b/.test(box.className) || box.children.length > 1) continue;
        const more = t.firstElementChild.offsetHeight - t.offsetHeight;
        if (more > 1) jobs.push([t, s, box, more]);
    }
    for (const [t, s, box, more] of jobs) {
        t.classList.remove("grow");
        const g = s.querySelector(":scope > .g"), high = parseFloat(s.style.height) * PX;
        const to = (e, h) => { e.style.height = h + "px"; };
        to(box, parseFloat(box.style.height) * PX + more);
        to(t, parseFloat(t.style.height) * PX + more);
        to(s, high + more);
        if (!g || !(high > 0)) continue;
        const k = (high + more) / high, view = g.getAttribute("viewBox").split(" ");
        view[3] *= k;
        g.setAttribute("viewBox", view.join(" "));
        g.setAttribute("height", (high + more) / PX + "pt");
        for (const e of [...g.children]) {
            if (e.localName == "defs") continue;
            e.setAttribute("transform", `scale(1 ${k}) ` + (e.getAttribute("transform") || ""));
            for (const p of [e, ...e.querySelectorAll("*")]) if (p.hasAttribute("stroke")) p.setAttribute("vector-effect", "non-scaling-stroke");
        }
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

// LibreOffice 存成 doc 时把行里的文本框拆成前后挨着的两个：形状留在行里，字另放在一个透明的浮动框里。合回去。
function reunite(r) {
    for (const a of all(".an", r)) {
        const f = a.nextElementSibling, s = a.firstElementChild;
        if (!f || !f.classList.contains("il") || !f.querySelector(":scope > .s > .g") || f.querySelector(".tx")) continue;
        const d = JSON.parse(a.dataset.a);
        if (d.wrap != "none" || d.behind || d.vr != "paragraph" || d.hr != "character" && d.hr != "column") continue;
        const clear = [...a.querySelectorAll(":scope > .s > .g *")].every(p => /,0\)$/.test(p.getAttribute("fill")) && !p.hasAttribute("stroke"));
        if (!clear || !s || !s.querySelector(":scope > .tx")) continue;
        const [w, h, W, H] = [a, f].flatMap(e => [parseFloat(e.style.width), parseFloat(e.style.height)]);
        const same = Math.abs(w - W) < 1 && Math.abs(h - H) < 1;
        if (!same && (d.hr != "character" || !(d.x >= 0 && d.y >= 0 && d.x + w < W + 1 && d.y + h < H + 1))) continue;
        s.style.left = (same ? 0 : d.x) + "pt";
        s.style.top = (same ? 0 : d.y) + "pt";
        f.append(s);
        a.remove();
    }
}

async function lay() {
    await pictures();
    let seen = { marks: [] };
    if (document.body.classList.contains("flow")) {
        for (const r of roots()) reunite(r);
        seen = await flow();
    } else {
        heights(document);
        tabs([document]);
        squeeze(document);
        stand(document);
        fit();
    }
    links();
    seen.lost = broken.size;
    seen.remarks = remarks();
    return seen;
}

// 批注、修订管着的字在哪一页的哪几块：编号、第几页、左上右下（占这一页的几分之几）。
function remarks() {
    const out = [];
    for (const [i, p] of all(".page").entries()) {
        const list = all("[data-rc],[data-rb],[data-ra]", p);
        if (!list.length) continue;
        const b = p.getBoundingClientRect();
        const last = new Map();
        const put = (id, l, t, r, m) => {
            const o = last.get(id);
            // 一行里挨着的几小段接成一块。
            if (o && Math.abs(o[3] - t) < 3 && Math.abs(o[5] - m) < 3 && l - o[4] < 3 && l >= o[2] - 1) {
                o[4] = Math.max(o[4], r);
                o[3] = Math.min(o[3], t);
                o[5] = Math.max(o[5], m);
                return;
            }
            const n = [+id, i, l, t, r, m];
            last.set(id, n);
            out.push(n);
        };
        for (const e of list) {
            const rects = [...e.getClientRects()].map(r => [r.left - b.left, r.top - b.top, r.right - b.left, r.bottom - b.top]);
            const some = rects.filter(r => r[2] > r[0]);
            const { rc, rb, ra } = e.dataset;
            const [a, z] = [some[0] || rects[0], some[some.length - 1] || rects[0]];
            if (!a) continue;
            for (const id of rb ? rb.split(" ") : []) put(id, a[0], a[1], a[0], a[3]);
            for (const id of rc ? rc.split(" ") : []) for (const r of some) put(id, ...r);
            for (const id of ra ? ra.split(" ") : []) put(id, z[2], z[1], z[2], z[3]);
        }
        for (const n of out) if (n[1] == i) {
            n[2] /= b.width; n[3] /= b.height; n[4] /= b.width; n[5] /= b.height;
        }
    }
    return out;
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

// 连在一起的文本框：前一个放不下的，接着写进后一个。
function chains() {
    const sets = new Map();
    for (const e of all("[data-lk]")) {
        const [id, n] = e.dataset.lk.split(",");
        if (!sets.has(id)) sets.set(id, []);
        sets.get(id).push([+n, e]);
    }
    for (const list of sets.values()) {
        list.sort((a, b) => a[0] - b[0]);
        for (let i = 0; i + 1 < list.length; i++) {
            const from = list[i][1], to = list[i + 1][1], box = from.closest(".tx") || from;
            const cs = getComputedStyle(box), low = box.getBoundingClientRect().bottom - parseFloat(cs.paddingBottom);
            const ok = y => y <= low + 1, kids = [...from.children];
            let k = 0;
            while (k < kids.length && ok(kids[k].getBoundingClientRect().bottom)) k++;
            if (k >= kids.length) break;
            if (split(kids[k], ok, k == 0)) k++;
            const rest = [...from.children].slice(k);
            if (!rest.length) break;
            to.prepend(...rest);
            trim(rest);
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
        for (const e of some) if (e.isConnected) { squeeze(e); stand(e); }
        tabs(some);
        for (const e of some) if (e.isConnected) grow(e);
        roomy(some);
        if (this.wide) trim(some);
        return true;
    }
    // 断行跟着栏宽走。
    fit(w) {
        if (this.wide == w) return;
        this.wide = w;
        trim([...this.el.children]);
    }
    get left() { return this.rest.length - this.at; }
}

// 段落里排成行的东西：文字，和当一个字用的图片、公式。浮动的不算。
function leaves(p, out = []) {
    for (const c of p.childNodes) {
        if (c.nodeType == 3) { if (c.data.length) out.push(c); }
        else if (c.nodeType == 1) {
            if (/\b(il|tab|over|nar|fw|tw|vt)\b/.test(c.className) || /^(img|math|ruby|br)$/i.test(c.localName)) out.push(c);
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
        const end = p.getBoundingClientRect().bottom - parseFloat(cs.paddingBlockEnd) - parseFloat(cs.borderBlockEndWidth);
        const extra = end - out[out.length - 1].start;
        for (const l of out) l.bottom = l.start + extra;
    }
    return out;
}

// 页眉页脚里引用的标题：这一页的第一个（`l` 是最后一个），这一页没有就往前找。
function refer(pages, late) {
    const refs = pages.flatMap((p, i) => all(".sr", p.el).map(e => [e, i]));
    if (!refs.length) return;
    const found = new Map();
    pages.forEach((p, i) => {
        for (const e of all("[data-y]:not(.sr)", p.el)) {
            const [id, words, label] = JSON.parse(e.dataset.y);
            if (!found.has(id)) found.set(id, []);
            const list = found.get(id), last = list[list.length - 1];
            // 同一处的几截字接起来。
            if (words === undefined && last && last.e.nextElementSibling == e) { last.words += e.textContent; last.e = e; }
            else list.push({ i, e, words: words ?? e.textContent, label: label || "" });
        }
    });
    for (const [e, i] of refs) {
        const list = found.get(JSON.parse(e.dataset.y)) || [], how = e.dataset.w, here = list.filter(x => x.i == i);
        const hit = (how.includes("l") ? here[here.length - 1] : here[0]) || list.filter(x => x.i < i).pop() || list[0];
        if (!hit) continue;
        let text = /[nrw]/.test(how) ? hit.label : hit.words;
        if (how.includes("t")) text = text.replace(/[^\d.]/g, "");
        const t = e.querySelector(".t") || document.createElement("span");
        if (!t.className) t.className = "t " + e.dataset.k;
        t.textContent = text;
        e.replaceChildren(t);
        const p = e.closest("[data-t]");
        if (p && !late.includes(p)) late.push(p);
    }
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
    delete rest.dataset.y;
    rest.style.textIndent = "0";
    rest.style.marginBlockStart = "0";
    rest.style.borderBlockStart = "0";
    rest.style.paddingBlockStart = "0";
    p.style.borderBlockEnd = "0";
    p.style.paddingBlockEnd = "0";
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
    // 被跨行的格子撑高的行，自己的内容放得下就留在这一页。
    const spans = rows.flatMap((w, i) => [...w.cells].filter(c => c.rowSpan > 1).map(c => [i, c]));
    const fine = c => topped([c], () => {
        const k = c.lastElementChild;
        return !k || whole(k) || ok(k.getBoundingClientRect().bottom + parseFloat(getComputedStyle(c).paddingBlockEnd), seen);
    });
    while (r + 1 < rows.length && spans.some(([i, c]) => i <= r && i + c.rowSpan > r + 1)
        && ok(rows[r].getBoundingClientRect().top + (parseFloat(rows[r].style.blockSize) || 0) * PX, seen)
        && [...rows[r].cells].filter(c => c.rowSpan < 2).concat(spans.filter(([i, c]) => i + c.rowSpan == r + 1).map(s => s[1])).every(fine)) {
        seen.push(...noteRefs(rows[r]));
        r++;
    }
    let head = 0;
    while (head < rows.length && rows[head].classList.contains("th")) head++;
    if (head == rows.length) head = 0;
    // 标题行自己就放不下，不当标题行。
    if (r < head) head = 0;
    const row = rows[r], must = force && r <= head;
    let extra = null;
    // 行里放得下几行字，就从行中间断开；说了不许断的，一整页都放不下也只能断。
    if (!row.classList.contains("cs") || must) extra = splitRow(row, (y, f) => ok(y, seen.concat(f)), must);
    if (!extra && r <= head) {
        if (!force) return false;
        if (rows.length == head + 1) return false;
        r = head + 1;
    }
    const rest = t.cloneNode(false);
    for (const c of t.children) if (c.localName == "colgroup") rest.append(c.cloneNode(true));
    const body = document.createElement("tbody");
    rest.append(body);
    for (const h of rows.slice(0, head)) body.append(h.cloneNode(true));
    const tail = rows.slice(extra ? r + 1 : r);
    if (extra) tail.unshift(extra);
    // 跨行的格子断开，放不下的内容挪到下半截里去。
    const to = extra ? r + 1 : r, stood = [];
    rows.slice(0, to).forEach((w, i) => {
        for (const c of [...w.cells]) {
            // 还要盖住第 r 行起的几行。
            const over = i + c.rowSpan - r;
            if (c.rowSpan > 1 && i < r && over > 0) {
                const n = c.cloneNode(false);
                n.rowSpan = over;
                n.append(...overflow(c, y => ok(y, seen)));
                c.rowSpan = to - i;
                if (c.querySelector(":scope>.turn")) stood.push(c);
                const first = tail[0];
                const after = [...first.cells].find(d => +d.dataset.c > +c.dataset.c);
                first.insertBefore(n, after || null);
            }
        }
    });
    if (!tail.length) return false;
    body.append(...tail);
    rest.style.marginBlockStart = "0";
    t.after(rest);
    for (const c of stood) stand(c.parentElement);
    return true;
}

// 一条注从第 `y` 像素处切开，切下来的装进新的一份；一行也留不下就返回 null。
function cutNote(d, y) {
    const top = d.getBoundingClientRect().top, ok = b => b - top <= y + .5;
    const kids = [...d.children];
    let i = 0;
    while (i < kids.length && ok(kids[i].getBoundingClientRect().bottom)) i++;
    if (i >= kids.length) return null;
    if (split(kids[i], ok, false)) i++;
    if (!i) return null;
    const rest = d.cloneNode(false);
    rest.append(...[...d.children].slice(i));
    return rest;
}

// 一条注至少要放下多高：头两行；三行以内的不切。
function least(d) {
    const h = d.getBoundingClientRect(), p = d.firstElementChild;
    if (!p) return h.height;
    const ls = p.classList.contains("p") ? lines(p) : [];
    if (ls.length > 3) return ls[1].bottom - h.top;
    return d.children.length > 1 ? p.getBoundingClientRect().bottom - h.top : h.height;
}

// 量的时候都靠上，不然竖直居中的格子量不准。
const topped = (cells, f) => {
    const was = cells.map(c => c.style.verticalAlign);
    for (const c of cells) c.style.verticalAlign = "top";
    const v = f();
    cells.forEach((c, i) => { c.style.verticalAlign = was[i]; });
    return v;
};

// 竖排的字不断开，跟着上半截，高矮回头再量。
const whole = e => e.classList.contains("turn");

// 格子里放不下的那些：能断的先断开。
function overflow(c, ok) {
    return topped([c], () => {
        const kids = [...c.children], pad = parseFloat(getComputedStyle(c).paddingBlockEnd);
        const fits = y => ok(y + pad);
        let i = 0;
        while (i < kids.length && (whole(kids[i]) || fits(kids[i].getBoundingClientRect().bottom))) i++;
        if (i < kids.length && split(kids[i], fits, false)) i++;
        return [...c.children].slice(i);
    });
}

function splitRow(row, ok, force) {
    return topped([...row.cells], () => splitCells(row, ok, force));
}

function splitCells(row, ok, force) {
    const plan = [];
    let some = false, more = false;
    for (const c of row.cells) {
        const kids = [...c.children];
        const pad = parseFloat(getComputedStyle(c).paddingBlockEnd);
        const fits = (y, f) => ok(y + pad, f);
        let i = 0;
        while (i < kids.length && (whole(kids[i]) || fits(kids[i].getBoundingClientRect().bottom, noteRefs(kids[i])))) i++;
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
    rest.style.blockSize = "";
    row.style.blockSize = "";
    plan.forEach(([c, kids, i], k) => {
        const n = c.cloneNode(false);
        let e = i < kids.length ? (cuts[k] ? kids[i].nextElementSibling : kids[i]) : null;
        while (e) { const x = e.nextElementSibling; n.append(e); e = x; }
        // 还要跨下面几行的，由下半截去跨。
        c.rowSpan = 1;
        n.style.verticalAlign = "";
        rest.append(n);
    });
    stand(row);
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
    const flat = div("stage"), upright = div("stage v"), open = document.body.classList.contains("open");
    document.body.append(flat, upright);
    let stage = flat;
    const turn = on => { V = !!on; stage = V ? upright : flat; };
    // 版面上的一块：竖排的一节，行首在上，第一行在右。
    const put = (x, y, w, h) => (V ? `top:${x}px;right:${y}px;height:${w}px` : `left:${x}px;top:${y}px;width:${w}px`)
        + (h == null ? "" : `;${V ? "width" : "height"}:${h}px`);
    const paper = document.querySelector("template.paper");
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
    // 上一页没放完的注；行号数到几了。
    let carry = [], count = { n: 0, sec: null, page: null };

    // 脚注按正文的宽度排好，记下多高。
    const notes = new Map();
    const note = (n, w) => {
        const key = n + "/" + w + V;
        if (!notes.has(key)) {
            const d = div("note", `inline-size:${w}px`);
            d.append(noteText[n - 1].content.cloneNode(true));
            heights(d);
            stage.append(d);
            squeeze(d);
            stand(d);
            tabs([d]);
            grow(d);
            trim([d]);
            notes.set(key, { h: d.getBoundingClientRect().height, least: least(d), d });
            d.remove();
        }
        return notes.get(key);
    };
    const noteHeight = (refs, w) => refs.reduce((h, f) => h + note(+f.dataset.n, w).h, 0);
    // 放注的一块：在这一栏的底下，从下往上长；`h` 是已经占掉的高。
    const shelf = (x, w, base) => {
        const b = { x, w, base, h: 0, list: [] };
        page.notes.push(b);
        return b;
    };
    const store = (b, item, h) => {
        if (!b.list.length) b.h += 12;
        b.list.push(item);
        b.h += h;
    };
    // 上一页没放完的先放；还是太长就再切，给正文留几行。
    const resume = (b, room) => {
        const list = carry;
        carry = [];
        for (const [i, d] of list.entries()) {
            if (i && carry.length) { carry.push(d); continue; }
            stage.append(d);
            const free = room - b.h - 12 - (b.list.length ? 0 : 56);
            let h = d.getBoundingClientRect().height;
            if (h > free) {
                const rest = cutNote(d, free);
                if (rest) { carry.push(rest); h = d.getBoundingClientRect().height; }
                else if (b.list.length) { d.remove(); carry.push(d); continue; }
            }
            d.remove();
            store(b, { d, more: true }, h);
        }
    };

    // 页眉页脚：每节每种排一次，每页拿一份拷贝。
    const heads = new Map();
    const head = (s, which, kind) => {
        const i = s[which][kind];
        if (i === undefined || !hfs[i]) return null;
        const w = s.w - s.ml - s.mr, key = [i, which, w, s.ml, s.h, s.hd, s.ft, s.number % 2].join();
        if (!heads.has(key)) {
            const was = V;
            turn(false);
            const d = div("hf", `left:${s.ml}px;width:${w}px`);
            d.append(hfs[i].content.cloneNode(true));
            heights(d);
            stage.append(d);
            squeeze(d);
            stand(d);
            tabs([d]);
            grow(d);
            const h = d.getBoundingClientRect().height;
            const top = which == "head" ? s.hd : s.h - s.ft - h;
            d.style.top = top + "px";
            const float = div("layer");
            for (const a of all(".an", d)) if (!a.parentElement.closest(".an")) nest(a);
            const box = d.getBoundingClientRect();
            const moves = all(".an", d).filter(a => !a.parentElement.closest(".an")).map(a => {
                const p = a.closest(".p").getBoundingClientRect(), q = a.getBoundingClientRect();
                return [a, p.top - box.top + top, a.offsetWidth, a.offsetHeight, { ch: s.ml + q.left - box.left, line: q.top - box.top + top }];
            });
            // 页眉自己的底色在整页的底上面，在浮动的东西下面。
            const band = d.querySelector(".band");
            if (band && getComputedStyle(band).backgroundColor != "rgba(0, 0, 0, 0)") {
                const r = band.getBoundingClientRect();
                float.append(div("shade", `left:${s.ml + r.left - box.left}px;top:${top + r.top - box.top}px;width:${r.width}px;height:${r.height}px;background:${band.style.background}`));
                band.style.background = "none";
            }
            for (const [a, y, aw, ah, at] of moves) {
                const [x, v] = where(JSON.parse(a.dataset.a), s, { ...at, x: s.ml, w }, y, aw, ah);
                a.style.left = x + "px";
                a.style.top = v + "px";
                a.style.zIndex = JSON.parse(a.dataset.a).z;
                float.append(a);
            }
            d.remove();
            heads.set(key, { d, float, h });
            turn(was);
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
            b.style.zIndex = d.z;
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
        // 相对于所在的字、所在的行。
        if (a.hr == "character" && col.ch != null) H.fill(col.ch);
        if (a.vr == "line" && col.line != null) y = col.line;
        const x = at(a.x, H, w);
        // 跟着段落走的，跑出页面底边就往上收。
        const top = V ? at(a.y, V, h) : Math.max(0, Math.min(y + (typeof a.y == "number" ? a.y * PX : 0), s.h - h));
        return [x, top];
    }

    function newPage(s, first) {
        const from = s;
        turn(false);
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
        if (paper) for (const c of paper.content.children) { const n = c.cloneNode(true); n.classList.add("whole"); back.append(n); }
        for (const x of [h, f]) if (x) back.append(x.float.cloneNode(true), x.d.cloneNode(true));
        if (s.edges && (!s.only || (s.only == 1) == !!first)) back.append(div("edge", s.edges));
        const top = s.mt >= 0 ? Math.max(s.mt, h ? s.hd + h.h : 0) : -s.mt;
        const bottom = s.h - (s.mb >= 0 ? Math.max(s.mb, f ? s.ft + f.h : 0) : -s.mb);
        Object.assign(s, { top, bot: bottom });
        page = { from, el, back, front, body, top, bottom, y: top, s, notes: [], notesH: 0, number, cols: [] };
        pages.push(page);
        if (!s.tb) return;
        // 竖排：换成横排的说法，纸转过来，行首是上边距，第一行挨着右边距。
        turn(true);
        const flip = { ...s, flat: s, w: s.h, h: s.w, ml: top, mr: s.h - bottom, mt: s.mr, mb: s.ml, top: s.mr, bot: s.w - s.ml };
        Object.assign(page, { s: flip, top: flip.top, bottom: flip.bot, y: flip.top });
    }

    // 浮动的东西所在的栏，在表格里就是那一格。
    const cell = (a, x, y, w, top0) => {
        const td = a.closest("td"), q = a.getBoundingClientRect();
        const at = V ? {} : { ch: q.left - top0.left + x, line: q.top - top0.top + y };
        if (!td) return { ...at, x, w };
        const cs = getComputedStyle(td), l = parseFloat(cs.paddingInlineStart), r = parseFloat(cs.paddingInlineEnd);
        const left = td.getBoundingClientRect().left - top0.left + x;
        return { ...at, x: left + (cs.direction == "rtl" ? r : l), w: innerOf(td) - l - r };
    };

    // 浮动的东西在纸上的位置；竖排的一节里，栏和段落的位置先从横排的说法换回来。
    const spot = (d, s, c, py, aw, ah) => {
        if (!V) return where(d, s, c, py, aw, ah);
        const f = s.flat;
        return where(d, { ...f, number: s.number }, { x: f.ml, w: f.w - f.ml - f.mr }, c.x, aw, ah);
    };

    // 行号写在正文的左边，每栏自己的一列。
    function tally(nodes, x, y, w, top0, s) {
        const l = s.ln;
        if (l.mode == "newPage" && count.page != page || l.mode == "newSection" && count.sec != s.content) count.n = 0;
        count.sec = s.content;
        count.page = page;
        const gap = l.gap != null ? l.gap * PX : s.cols.length > 1 ? 12 : 24;
        for (const p of nodes) {
            if (!p.classList.contains("p") || "u" in p.dataset || p.querySelector(":scope>.an table")) continue;
            const high = parseFloat(getComputedStyle(p).lineHeight) || 16;
            for (const q of lines(p)) {
                const n = l.from + count.n++;
                if (n % l.by) continue;
                const e = div("ln " + l.class, put(Math.max(0, x - gap - 60), y + q.bottom - top0.top - high, 60, high) + `;line-height:${high}px`);
                e.textContent = l.names ? l.names[n - 1] || n : n;
                if (V) e.classList.add("v");
                page.back.append(e);
            }
        }
    }

    // 收下一栏的内容，浮动的东西摆到页面上。
    function take(nodes, x, y, w, top0, s) {
        const col = div(V ? "col v" : "col", put(x, y, w));
        if (s.ln) tally(nodes, x, y, w, top0, s);
        const moves = [];
        for (const n of nodes) {
            for (const o of (n.dataset.o ? [n] : []).concat(all("[data-o]", n))) {
                const i = o.dataset.o.indexOf(",");
                marks.push([JSON.parse(o.dataset.o.slice(i + 1)), +o.dataset.o.slice(0, i), pages.length - 1]);
            }
            for (const a of all(".an", n)) {
                if (a.parentElement.closest(".an")) continue;
                const p = a.closest(".p").getBoundingClientRect();
                moves.push([a, cell(a, x, y, w, top0), p.top - top0.top + y, a.offsetWidth, a.offsetHeight]);
            }
        }
        col.append(...nodes);
        for (const [a, c, py, aw, ah] of moves) {
            const d = JSON.parse(a.dataset.a);
            const [ax, ay] = spot(d, s, c, py, aw, ah);
            a.style.left = ax + "px";
            a.style.top = ay + "px";
            a.style.zIndex = d.z;
            (d.behind ? page.back : page.front).append(a);
        }
        page.body.append(col);
        page.cols.push(col);
    }

    // 两边都放字的图：碰到它的每一行切成两截，左边一截装进定宽的框里，右边一截接在图的后面。
    const heal = p => {
        for (const h of all(".ho", p)) h.replaceWith(...h.childNodes);
        p.normalize();
    };
    const PIECE = /[\u2e80-\u9fff\uac00-\ud7af\uf900-\ufaff\uff00-\uffef]/;
    const parts = (t, i) => {
        if (i <= 0) return true;
        const [a, b] = [t[i - 1], t[i]];
        if (/\s/.test(a)) return !/\s/.test(b);
        if (/[,.;:!?)\]}%，。、；：！？）］｝〉》」』】〕”’…—～·ー々]/.test(b) || /[([{（［｛〈《「『【〔“‘]/.test(a)) return false;
        return PIECE.test(a) || PIECE.test(b) || a == "-";
    };
    // 从 `n` 的第 `i` 个字起，把 `p` 切开，返回后一半在 `p` 里的第一个孩子。
    const rift = (p, n, i) => {
        if (n.nodeType == 3 && i > 0) n = n.splitText(i);
        while (n.parentNode != p) {
            const up = n.parentNode;
            if (up.firstChild == n) { n = up; continue; }
            const c = up.cloneNode(false);
            for (let q = n; q;) { const next = q.nextSibling; c.append(q); q = next; }
            up.after(c);
            n = c;
        }
        return n;
    };
    function pierce(p, holes, x, y, top0) {
        const cs = getComputedStyle(p), high = parseFloat(cs.lineHeight) || 16;
        if (cs.direction == "rtl") return false;
        const box = p.getBoundingClientRect(), dx = x - top0.left, dy = y - top0.top;
        if (!holes.some(h => box.bottom + dy > h.t && box.top + dy < h.b)) return false;
        const edge = box.left + parseFloat(cs.paddingLeft) + parseFloat(cs.borderLeftWidth);
        const plain = /^(start|left|justify|-webkit-auto)$/.test(cs.textAlign);
        const r = document.createRange();
        const char = (n, i) => {
            r.setStart(n, i);
            r.setEnd(n, i + 1);
            const v = r.getClientRects();
            return v.length ? v[v.length - 1] : null;
        };
        let from = -Infinity, any = false;
        for (let round = 0; round < 400; round++) {
            // 下一行：左右两头，和行里的一截截。
            let line = null;
            for (const n of leaves(p)) {
                let rects;
                if (n.nodeType == 1) rects = [n.getBoundingClientRect()];
                else { r.selectNodeContents(n); rects = [...r.getClientRects()]; }
                for (const q of rects) {
                    if (!q.height || !q.width || q.bottom < from + high * .6) continue;
                    if (line && q.bottom > line.bottom + high * .6) break;
                    line ||= { top: q.top, bottom: q.bottom, list: [] };
                    line.top = Math.min(line.top, q.top);
                    line.bottom = Math.max(line.bottom, q.bottom);
                    line.list.push([n, q]);
                }
            }
            if (!line || !holes.some(h => line.top + dy < h.b)) break;
            from = line.bottom;
            const h = holes.find(h => line.bottom + dy > h.t && line.top + dy < h.b);
            const base = line.list[0][1].left, end = Math.max(...line.list.map(l => l[1].right));
            const start = plain ? base : edge;
            if (!h || plain && end + dx <= h.x0 || start + dx >= h.x1) continue;
            const room = Math.max(0, h.x0 - start - dx);
            // 这一行从哪个字起、到哪个字放不下。
            const first = (n, q) => {
                if (n.nodeType == 1) return 0;
                let [a, b] = [0, n.length - 1];
                while (a < b) {
                    const m = a + b >> 1, c = char(n, m) || char(n, Math.max(0, m - 1));
                    if (c && c.bottom > q.bottom - high * .6) b = m; else a = m + 1;
                }
                return a;
            };
            const [n0, q0] = line.list[0], i0 = first(n0, q0);
            let stop = null;
            for (const [n, q] of line.list) {
                if (q.right - base <= room + .5) continue;
                if (n.nodeType == 1) { stop = [n, 0]; break; }
                const a = first(n, q);
                let i = a;
                for (; i < n.length; i++) {
                    const c = char(n, i);
                    if (c && (c.right - base > room + .5 || c.bottom > q.bottom + high * .6)) break;
                }
                while (i > a && !parts(n.data, i)) i--;
                if (i < n.length) { stop = [n, i]; break; }
            }
            // 先切后面，再切前面，前面的位置才不会变。
            const tail = stop && rift(p, ...stop);
            const same = stop && stop[0] == n0 && stop[1] == i0;
            const lead = same ? tail : rift(p, n0, i0);
            const ho = document.createElement("span");
            ho.className = "ho";
            lead.before(ho);
            if (!same) for (let q = lead; q && q != tail;) { const next = q.nextSibling; ho.append(q); q = next; }
            const last = plain ? tail && cs.textAlign == "justify" ? "justify" : "start" : cs.textAlign;
            ho.style.cssText = `inline-size:${room}px;margin-inline-end:${h.x1 - h.x0}px;text-align:${last};text-align-last:${last}`;
            any = true;
            const now = ho.getBoundingClientRect();
            from = Math.max(from, now.bottom);
        }
        return any;
    }

    // 文字要绕开的东西：在段落里垫上空的浮动块，把地方占住。东西本身不动，翻到这页时再摆。
    function wrapAround(p, x, y, w, top0, s, holes) {
        const jobs = new Map(), ahead = [];
        for (const a of all(".an:not([data-ok])", p)) {
            a.dataset.ok = "";
            if (a.parentElement.closest(".an")) continue;
            const d = JSON.parse(a.dataset.a), host = a.closest(".p"), c = cell(a, x, y, w, top0);
            let aw = a.offsetWidth, ah = a.offsetHeight;
            const table = p.classList.contains("ft") && a.querySelector("table");
            const py = host.getBoundingClientRect().top - top0.top + y;
            // 竖排时把纸上的方块换成横排的说法，后面照横排的算。
            const at = () => {
                [aw, ah] = [a.offsetWidth, a.offsetHeight];
                const [px, qy] = spot(d, s, c, py, aw, ah);
                if (!V) return [px, qy];
                const lie = [qy, s.flat.w - px - aw];
                [aw, ah] = [ah, aw];
                return lie;
            };
            let [ax, ay] = at();
            // 表格太大就排进正文里，能跨页；LibreOffice 的框不这样。
            if (table && !open && (ah > (page.bottom - page.top) * .5 || aw > w * .7)) {
                table.style.marginInlineStart = ax - x + "px";
                p.replaceWith(table);
                return true;
            }
            if (!a.dataset.nest && a.querySelector(".an")) {
                a.dataset.nest = "";
                nest(a);
                [ax, ay] = at();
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
            const rtl = cs.direction == "rtl";
            const pad = k => { const n = "Inline" + (k == "Left" != rtl ? "Start" : "End"); return parseFloat(cs["padding" + n]) + parseFloat(cs["margin" + n]); };
            const [x0, x1] = [ax - gl, ax + aw + gr];
            const both = /^both/.test(d.side) && d.wrap != "topAndBottom" && !V && !rtl && !a.closest("td");
            if (both && Math.min(L - gl - pad("Left"), R - gr - pad("Right")) >= 96) {
                holes.push({ x0, x1, t: ay - gt, b: ay + ah + gb });
                for (let q = to; q && q != p; q = q.nextElementSibling) if (q.classList.contains("p")) ahead.push(q);
                continue;
            }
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
                e.style.cssText = `float:${side};clear:${clear};inline-size:${width};block-size:${h}px`;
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
        if (jobs.size) trim([...jobs.keys()]);
        // 图按页面定位，占到了前面几段的地方。
        for (const q of new Set(ahead)) {
            heal(q);
            if (pierce(q, holes, x, y, top0)) (p.holed ||= []).push(q);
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
        for (const q of p.holed || []) heal(q);
        delete p.holed;
        trim([p]);
    };

    // 装满一栏。`fresh`：这一栏从页面顶上开始。
    // `shelf` 是放注的那一块；`dry` 只是试试放不放得下，不真放。
    function fill(feed, s, x, y, w, room, fresh, auto, shelf, dry) {
        const b = feed.el;
        b.style.inlineSize = w + "px";
        feed.fit(w);
        if (!b.children.length) feed.more();
        const lead = b.firstElementChild;
        if (auto && lead) lead.style.marginBlockStart = "0";
        if (auto && lead && lead.classList.contains("gap")) lead.remove();
        const top0 = b.getBoundingClientRect();
        const refs = [], holes = [], seen = new Set();
        const cost = f => f.length ? noteHeight(f, shelf.w) + (shelf.list.length ? 0 : 12) : 0;
        const done = (i, why) => {
            const nodes = [...b.children].slice(0, i);
            const last = nodes[nodes.length - 1];
            const h = last ? Math.max(0, last.getBoundingClientRect().bottom - top0.top) : 0;
            const used = nodes.flatMap(noteRefs);
            if (dry) {
                for (const n of nodes) n.remove();
                return { why, h, n: i };
            }
            take(nodes, x, y, w, top0, s);
            let free = room - h - (shelf.list.length ? 0 : 12);
            for (const f of used) {
                const { h: high, d } = note(+f.dataset.n, shelf.w), n = d.cloneNode(true);
                // 放不下的注切开，剩下的排到下一页。
                let now = high;
                if (high > free + 1) {
                    stage.append(n);
                    const rest = cutNote(n, free);
                    if (rest) { now = n.getBoundingClientRect().height; carry.push(rest); }
                    n.remove();
                }
                free -= now;
                store(shelf, { d: n, f }, now);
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
            // 指定了放在这一页上的，挂到这一页的头一段里。
            if (!dry && fresh && i == 0 && bound.has(pages.length - 1) && c.classList.contains("p")) {
                c.prepend(...bound.get(pages.length - 1));
                bound.delete(pages.length - 1);
            }
            if (c.querySelector(".an:not([data-ok])") && wrapAround(c, x, y, w, top0, s, holes)) continue;
            if (!seen.has(c)) {
                seen.add(c);
                if (c.querySelector(".ho")) heal(c);
                if (holes.length && c.classList.contains("p")) pierce(c, holes, x, y, top0);
                else if (holes.length && !c.classList.contains("gap")) {
                    // 表格不切开，排到图的下面去。
                    const q = c.getBoundingClientRect(), low = Math.max(...holes.map(h => q.top + y - top0.top < h.b && q.bottom + y - top0.top > h.t ? h.b : 0));
                    if (low) c.style.marginBlockStart = low - (q.top + y - top0.top) + (parseFloat(getComputedStyle(c).marginBlockStart) || 0) + "px";
                }
            }
            const f = noteRefs(c);
            const fits = (py, more) => {
                const all = refs.concat(more), at = py - top0.top - (+c.dataset.s || 0);
                if (at + cost(all) <= room + .7) return true;
                // 注太长：引用它的那一行留在这一页，注放得下多少放多少，后面的正文都到下一页去。
                const f = more[more.length - 1];
                if (!f || dry || carry.length) return false;
                const n = note(+f.dataset.n, shelf.w), q = f.getBoundingClientRect();
                const line = parseFloat(getComputedStyle(f.closest("[data-l]") || f).lineHeight) || 16;
                return n.least < n.h && py - q.bottom < line && at + cost(all) - n.h + n.least <= room + .7;
            };
            if (fits(c.getBoundingClientRect().bottom, f)) {
                refs.push(...f);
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

    // 各栏不一样宽，或者带着脚注、绕排的：一次次试，找到刚好放得下的高。
    function even(feed, s, y, room, fresh, auto) {
        if (feed.left > 400) return null;
        while (feed.more(400));
        const b = feed.el;
        if (b.children.length > 600 || b.querySelector(".brk")) return null;
        const copy = b.cloneNode(true), wide = feed.wide;
        const restore = () => { b.replaceChildren(...copy.cloneNode(true).childNodes); feed.wide = wide; };
        const fit = h => {
            restore();
            let x = s.ml, head = auto;
            for (const [w, gap] of s.cols) {
                const r = fill(feed, s, x, y, w, h, fresh, head, { w, list: [] }, true);
                if (r.why == "end") return true;
                head = true;
                x += w + gap;
            }
            return false;
        };
        let [a, b1] = [0, room];
        if (!fit(b1)) { restore(); return null; }
        while (b1 - a > 1.5) { const m = (a + b1) / 2; if (fit(m)) b1 = m; else a = m; }
        restore();
        return b1;
    }

    // 最后一段分栏：各栏拉平。
    function balance(feed, s, y, room) {
        if (V || s.rtl || s.ln || feed.left > 400 || s.cols.some(c => Math.abs(c[0] - s.cols[0][0]) > 1)) return null;
        while (feed.more(400));
        const b = feed.el, n = s.cols.length;
        if (b.querySelector(".brk,.fn") || all(".an", b).some(a => JSON.parse(a.dataset.a).wrap != "none")) return null;
        const w = s.w - s.ml - s.mr;
        const css = `width:${w}px;columns:${n};column-gap:${s.cols[0][1]}px;column-fill:balance;max-height:${room}px`;
        b.style.cssText = css;
        feed.fit(s.cols[0][0]);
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

    // 写明了在第几页的图形（从 0 数），先收起来，排到那一页再拿出来。
    const bound = new Map();
    for (const s of secs) for (const a of all(".an[data-on]", s.content)) {
        const n = Math.min(+a.dataset.on, 2000);
        if (!bound.has(n)) bound.set(n, []);
        bound.get(n).push(a);
        a.remove();
    }

    for (let si = 0; si < secs.length; si++) {
        let s = secs[si];
        const next = secs[si + 1];
        const joined = s.type == "continuous" && same(page && page.from, s) && !page.from.tb == !s.tb;
        if (!joined) {
            newPage(s, true);
            const odd = page.number % 2;
            if (si && s.start == null && (s.type == "oddPage" && !odd || s.type == "evenPage" && odd)) newPage(s, true);
        }
        turn(s.tb);
        const feed = new Feed(s.content, stage);
        let auto = false;
        for (let guard = 0; guard < 20000; guard++) {
            const live = page.from == s ? page.s : s, cols = live.cols;
            const p = { ...live, number: page.number, w: page.s.w, h: page.s.h, flat: page.s.flat, ml: page.s.ml, mr: page.s.mr, top: page.top, bot: page.bottom };
            const y0 = page.y, fresh = y0 <= page.top + .5;
            let room = page.bottom - page.y - page.notesH;
            let x = p.ml, low = 0, why = "full", line = page.bottom - y0;
            if (cols.length > 1 && s.level && next && next.type == "continuous" && same(s, next) && !carry.length) {
                const h = balance(feed, p, y0, room);
                if (h != null) { page.y = y0 + h; why = "end"; break; }
                const most = even(feed, p, y0, room, fresh, auto);
                if (most != null) line = room = most;
            }
            const shelves = [], whole = cols.length < 2;
            for (const [k, [w, gap]] of cols.entries()) {
                // 只有一栏的，注排在整页的底下；分了栏的，各栏放各栏的。
                const at = p.rtl ? p.w - p.mr - (x - p.ml) - w : x;
                const b = shelf(whole ? p.ml : at, whole ? p.w - p.ml - p.mr : w, page.notesH);
                shelves.push(b);
                if (carry.length) resume(b, room);
                const r = fill(feed, p, at, y0, w, room - b.h, fresh, auto, b);
                low = Math.max(low, r.h);
                why = r.why;
                auto = why == "full";
                if (s.sep && k + 1 < cols.length) page.back.append(div(V ? "sep v" : "sep", V ? `top:${x + w + gap / 2}px;right:${y0}px;width:${line}px` : `left:${(p.rtl ? at - gap : at + w) + gap / 2}px;top:${y0}px;height:${line}px`));
                x += w + gap;
                if (why == "end" || why == "page") break;
            }
            page.notesH += Math.max(...shelves.map(b => b.h));
            page.y = y0 + low;
            if (why == "end") break;
            newPage(s, false);
        }
        // 正文完了，注还没完：接着排满几页。
        for (let guard = 0; carry.length && guard < 500; guard++) {
            newPage(s, false);
            const b = shelf(page.s.ml, page.s.w - page.s.ml - page.s.mr, 0);
            resume(b, page.bottom - page.top);
            page.notesH = b.h;
        }
        feed.el.remove();
    }
    // 正文没排到那一页的，补上空页。
    for (const [n, list] of [...bound].sort((a, b) => a[0] - b[0])) {
        while (pages.length <= n && secs.length) newPage(secs[secs.length - 1], false);
        page = pages[n];
        const s = page.s, p = div("p");
        turn(s.tb);
        p.append(...list);
        stage.append(p);
        for (const a of list) if (a.querySelector(".an")) nest(a);
        take([p], s.ml, page.top, s.w - s.ml - s.mr, p.getBoundingClientRect(), s);
        page = pages[pages.length - 1];
    }
    if (!pages.length) newPage({ w: 794, h: 1123, mt: 96, mb: 96, ml: 96, mr: 96, hd: 48, ft: 48, head: {}, foot: {} }, true);

    // 收尾：脚注、页码、竖直居中。
    const total = pages.length;
    const each = new Map();
    for (const p of pages) each.set(p.s.content, (each.get(p.s.content) || 0) + 1);
    const late = [];
    refer(pages, late);
    for (const p of pages) {
        const s = p.s;
        let i = 0;
        turn(s.tb);
        for (const b of p.notes) {
            if (!b.list.length) continue;
            const away = s.h - p.bottom + b.base;
            const box = div(V ? "notes v" : "notes", V ? `top:${b.x}px;height:${b.w}px;left:${away}px` : `left:${b.x}px;width:${b.w}px;bottom:${away}px`);
            // 接着上一页的，横线画满。
            box.append(div(b.list[0].more ? "rule more" : "rule"));
            for (const { d, f } of b.list) {
                if (f && s.each && f.textContent) {
                    const n = s.from + i++, mark = s.marks ? s.marks[n - 1] || n : n;
                    f.textContent = mark;
                    for (const r of all(".fr", d)) r.textContent = mark;
                }
                box.append(d);
            }
            p.el.append(box);
        }
        turn(false);
        for (const e of all(".pg", p.el)) {
            const n = e.dataset.f == "NUMPAGES" ? total : e.dataset.f == "SECTIONPAGES" ? each.get(s.content) : p.number;
            const names = e.dataset.n ? JSON.parse(e.dataset.n) : e.dataset.f == "PAGE" ? s.names : null;
            e.textContent = names && names[n - 1] || n;
            const t = e.closest("[data-t]");
            if (t && !late.includes(t)) late.push(t);
        }
        if (s.va == "center" || s.va == "bottom") {
            const free = Math.max(0, p.bottom - p.notesH - p.y) / (s.va == "center" ? 2 : 1);
            for (const c of p.cols) c.style.transform = s.tb ? `translateX(${-free}px)` : `translateY(${free}px)`;
        }
    }
    flat.remove();
    upright.remove();
    for (const t of all("template")) t.remove();
    document.body.append(...pages.map(p => p.el));
    // 页码的位数定了，靠右的制表符重新算。
    for (const t of late) for (const b of own(".tab", t)) { b.style.inlineSize = ""; b.innerHTML = ""; }
    tabs(late.filter(t => !t.closest(".col.v")));
    chains();
    return { marks };
}
