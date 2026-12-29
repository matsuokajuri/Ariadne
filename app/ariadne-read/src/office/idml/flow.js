// 一篇篇文章流进一个个文本框：拉宽的字、制表位、分栏分页、脚注、首行的位置、上下对齐。
"use strict";
const PT = 96 / 72;
const pen = document.createElement("canvas").getContext("2d");
const span = document.createRange();

/// 横着拉宽或者压窄的字，一个词一个盒子。
function stretch(root) {
    for (const e of root.querySelectorAll("[data-sx]")) {
        const k = +e.dataset.sx;
        const texts = [];
        const walker = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) texts.push(walker.currentNode);
        e.removeAttribute("data-sx");
        for (const t of texts) {
            const words = document.createDocumentFragment();
            for (const word of t.data.match(/\s+|\S+/g) || []) {
                const s = document.createElement("span");
                s.className = "s";
                s.style.whiteSpace = "pre";
                s.textContent = word;
                words.append(s);
            }
            const made = [...words.childNodes];
            t.replaceWith(words);
            const widths = made.map(s => s.getBoundingClientRect().width);
            made.forEach((s, i) => {
                s.style.width = widths[i] * k + "px";
                s.style.transform = "scaleX(" + k + ")";
            });
        }
    }
}

const end = r => r.right;
/// 从 `a` 后面到 `b` 前面这一截有多宽；`sign` 是只到这个字为止。
function wide(a, b, p, sign) {
    span.setStartAfter(a);
    if (b) span.setEndBefore(b);
    else span.setEndAfter(p.lastChild);
    if (sign) {
        const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
            const t = walker.currentNode;
            if (!span.intersectsNode(t)) continue;
            const i = t.data.indexOf(sign);
            if (i >= 0) {
                span.setEnd(t, i);
                break;
            }
        }
    }
    const all = [...span.getClientRects()].filter(r => r.width);
    return all.length ? Math.max(...all.map(end)) - Math.min(...all.map(r => r.left)) : 0;
}

function tabs(p) {
    const all = [...p.querySelectorAll(".tab,br")];
    if (!all.some(e => e.className == "tab")) return;
    const own = getComputedStyle(p), box = p.getBoundingClientRect();
    const up = own.writingMode != "horizontal-tb";
    const stops = JSON.parse(p.dataset.tabs || "[]").map(([at, ...rest]) => [at * PT, ...rest]);
    if (parseFloat(own.textIndent) < 0) stops.push([parseFloat(own.paddingInlineStart), "l", "", ""]);
    // 旁边有东西挡着的，从挡开以后的地方量起。
    let shift = 0;
    if (!up && !/center|end|right/.test(own.textAlign)) {
        const first = document.createElement("span");
        first.className = "tab";
        p.prepend(first);
        shift = first.getBoundingClientRect().left - box.left - parseFloat(own.paddingInlineStart) - parseFloat(own.textIndent);
        first.remove();
        if (shift < 1) shift = 0;
    }
    stops.sort((a, b) => a[0] - b[0]);
    const last = stops.length ? stops[stops.length - 1][0] : 0;
    const right = (up ? box.height : box.width) - parseFloat(own.paddingInlineEnd);
    all.forEach((t, i) => {
        if (t.className != "tab") return;
        const r = t.getBoundingClientRect();
        const x = up ? r.top - box.top : r.left - box.left - shift;
        let [at, kind, sign, fill] = stops.find(s => s[0] > x + 0.5) || [];
        if (t.hasAttribute("data-end")) [at, kind, fill] = [right - shift, "r", fill || ""];
        if (at === undefined) {
            const every = 36 * PT;
            at = Math.max(last, (Math.floor((x + 0.5) / every) + 1) * every);
        }
        let more = at - x;
        if (kind && kind != "l" && !up) {
            const w = wide(t, all[i + 1], p, kind == "d" ? sign || "." : "");
            // 少一丝，不然凑满一行的会被挤到下一行。
            more -= (kind == "c" ? w / 2 : w) + 0.3;
        }
        t.style.width = Math.max(more, 1) + "px";
        // 小数点有自己的宽度，凑够整数个，右边对齐。
        if (fill) {
            pen.font = getComputedStyle(t).font;
            const n = Math.floor(more / (pen.measureText(fill).width || 1));
            t.style.textAlign = "right";
            t.textContent = n > 0 ? fill.repeat(Math.min(n, 2000)) : "";
        }
    });
}

function ready(p) {
    stretch(p);
    if (p.tagName == "P") tabs(p);
    for (const q of p.querySelectorAll("td p,.frame p")) tabs(q);
    for (const f of p.querySelectorAll(".frame")) {
        first(f);
        settle(f);
    }
}

/// 第一行的基线离框顶多远，照文本框的设置。
function first(frame) {
    const c = frame.firstElementChild;
    const p = c.querySelector("p");
    if (!p || frame.classList.contains("v")) return;
    const [mode, least] = frame.dataset.first.split(" ");
    const mark = document.createElement("span");
    mark.style.cssText = "display:inline-block;width:0;height:0;text-indent:0";
    const line = p.firstElementChild?.matches(".ra,.rb,.sh,.b") ? p : p.firstElementChild || p;
    p.prepend(mark);
    const base = mark.getBoundingClientRect().bottom - frame.getBoundingClientRect().top;
    const top = mark.getBoundingClientRect().bottom;
    mark.remove();
    // 第一行里最大的字说了算。
    let up = 0;
    const seen = new Set();
    const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
        const t = walker.currentNode, e = t.parentElement;
        if (!t.data.trim()) continue;
        span.selectNodeContents(t);
        const r = span.getClientRects()[0];
        if (r && r.top > top) break;
        const css = getComputedStyle(e);
        const key = css.font;
        if (seen.has(key)) continue;
        seen.add(key);
        const size = parseFloat(css.fontSize);
        pen.font = css.font;
        const of = s => pen.measureText(s).actualBoundingBoxAscent;
        up = Math.max(up, {
            d: () => of("d"), cap: () => of("H"), x: () => of("x"), em: () => size * 0.88,
            lead: () => parseFloat(getComputedStyle(line).lineHeight) || size * 1.2,
            fixed: () => 0,
        }[mode]());
    }
    if (!up && mode != "fixed") return;
    up = Math.max(up, least * PT);
    if (Math.abs(up - base) < 200) c.style.marginTop = up - base + "px";
}

/// 字要让开的地方：两边各一个浮着的盒子，盒子的边照要让多少一级一级地走。`skip` 是框顶上已经
/// 占掉了多少。
function guard(frame, skip = 0) {
    const c = frame.firstElementChild;
    for (const e of c.querySelectorAll(":scope>.w")) e.remove();
    if (!frame.dataset.off) return;
    const full = frame.getBoundingClientRect().width, made = [];
    let run = [], most = [0, 0];
    const box = (h, name, css = "") => {
        const e = document.createElement("div");
        e.className = name;
        e.style.cssText = `height:${h}px;${css}`;
        made.push(e);
    };
    const close = () => {
        const high = run.reduce((n, b) => n + b[0], 0);
        for (const k of run.length ? [0, 1] : []) {
            const w = most[k], x = v => (k ? w - v : v) + "px ";
            let y = 0;
            const edge = [x(0) + "0"];
            for (const b of run) {
                edge.push(x(b[k + 1]) + y + "px", x(b[k + 1]) + (y + b[0]) + "px");
                y += b[0];
            }
            edge.push(x(0) + y + "px");
            const even = run.every(b => b[k + 1] == w);
            box(high, k ? "w e" : "w", `width:${w}px` + (even ? "" : `;shape-outside:polygon(${edge})`));
        }
        [run, most] = [[], [0, 0]];
    };
    for (const band of JSON.parse(frame.dataset.off)) {
        let [h, a, b] = band.map(v => v * PT);
        const less = Math.min(h, skip);
        skip -= less;
        h -= less;
        if (!h) continue;
        const none = a + b > full - 15;
        if (none || Math.max(most[0], a) + Math.max(most[1], b) > full) close();
        if (none) box(h, "w f");
        else {
            run.push([h, a, b]);
            most = [Math.max(most[0], a), Math.max(most[1], b)];
        }
    }
    close();
    c.prepend(...made);
}

const blocks = c => [...c.children].filter(e => !e.classList.contains("w"));

/// 能放字的地方到哪儿为止，返回看一个方块是不是在外面。
function edge(frame) {
    const box = frame.getBoundingClientRect();
    if (frame.classList.contains("v")) return r => r.left < box.left - 1;
    const notes = frame.querySelector(":scope>.notes");
    const low = notes ? notes.getBoundingClientRect().top : box.bottom;
    return r => r.bottom > low + 1;
}

function lines(p) {
    span.selectNodeContents(p);
    const all = [...span.getClientRects()];
    return all.length ? all : [p.getBoundingClientRect()];
}

const outside = (p, out) => {
    const pad = parseFloat(getComputedStyle(p).paddingBlockEnd) || 0;
    const r = p.getBoundingClientRect();
    if (!out({ bottom: r.bottom, left: r.left + pad })) return false;
    return p.tagName == "TABLE" ? out(r) : lines(p).some(out);
};

/// 从头一行在外面的地方剪开，返回剪下来的；整段都在外面的返回 `null`。
function cut(p, out) {
    if (p.tagName == "TABLE") return cutTable(p, out);
    const nodes = [];
    const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT, {
        acceptNode: n => n.parentElement.closest(".b,.in,.up,.off,rt") ? 2 : 1,
    });
    while (walker.nextNode()) nodes.push(walker.currentNode);
    const rects = (n, a, b) => {
        span.setStart(n, a);
        span.setEnd(n, b);
        return [...span.getClientRects()];
    };
    let found = null;
    for (const n of nodes) {
        if (!rects(n, 0, n.length).some(out)) continue;
        let lo = 0, hi = n.length - 1;
        while (lo < hi) {
            const mid = (lo + hi) >> 1;
            if (rects(n, lo, mid + 1).some(out)) hi = mid;
            else lo = mid + 1;
        }
        found = [n, lo];
        break;
    }
    if (!found) return null;
    // 同一行上小一点的字可能还在里面：从这一行的头剪起。
    const at = rects(found[0], found[1], found[1] + 1)[0];
    if (at && !p.closest(".v")) {
        const same = r => r.width && r.bottom > (at.top + at.bottom) / 2;
        for (const n of nodes) {
            if (!rects(n, 0, n.length).some(same)) continue;
            let lo = 0, hi = n.length - 1;
            while (lo < hi) {
                const mid = (lo + hi) >> 1;
                if (rects(n, lo, mid + 1).some(same)) hi = mid;
                else lo = mid + 1;
            }
            found = [n, lo];
            break;
        }
    }
    const [n, i] = found;
    if (n == nodes[0] && !i) return null;
    span.setStart(n, i);
    const before = n.previousSibling;
    if (!i && before && before.className == "tab") span.setStartBefore(before);
    // 剪开的地方在一层层的样式里面，两半都要留着。
    span.setEndAfter(p.lastChild);
    const rest = p.cloneNode(false);
    rest.classList.add("cont");
    rest.classList.remove("top");
    rest.removeAttribute("data-start");
    rest.append(span.extractContents());
    for (const e of p.querySelectorAll(":scope>.sh")) rest.prepend(e.cloneNode(true));
    p.classList.add("more");
    // 行尾的空格不算字，留着这一行就不会撑满。
    const tail = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    let end = null;
    while (tail.nextNode()) if (tail.currentNode.data) end = tail.currentNode;
    if (end && / $/.test(end.data)) {
        end.data = end.data.replace(/ +$/, "");
        rest.dataset.space = "";
    }
    p.style.paddingBlockEnd = "0";
    p.style.textAlignLast = getComputedStyle(p).textAlign == "justify" ? "justify" : "";
    return rest;
}

/// 剪下来的 `rest` 接回 `p` 后面。
function join(p, rest) {
    if (p.tagName == "TABLE") {
        p.tBodies[p.tBodies.length - 1].append(...[...rest.rows].filter(r => r.className != "head"));
        return;
    }
    for (const e of rest.querySelectorAll(":scope>.sh")) e.remove();
    if (rest.dataset.space !== undefined) p.append(" ");
    p.append(...rest.childNodes);
}

/// 表格从头一个放不下的行剪开；表头每一截都有。
function cutTable(t, out) {
    const rows = [...t.rows];
    const head = rows.filter(r => r.className == "head").length;
    let i = rows.findIndex(r => out(r.getBoundingClientRect()));
    if (i < 0) return null;
    // 跨行的单元格不剪开。
    for (let y = i - 1; y >= head; y--) {
        if ([...rows[y].cells].some(c => y + c.rowSpan > i)) i = y;
    }
    if (i <= head) return null;
    const rest = t.cloneNode(false);
    rest.append(t.querySelector("colgroup").cloneNode(true));
    const body = document.createElement("tbody");
    for (const r of rows.slice(0, head)) body.append(r.cloneNode(true));
    body.append(...rows.slice(i));
    rest.append(body);
    return rest;
}

/// 把一篇文章的脚注放到框底：`p` 里引用到的，返回放了哪几条。
function notes(frame, p, bodies) {
    const refs = [...p.querySelectorAll(".fn[data-n]")];
    const made = [];
    for (const r of refs) {
        const body = bodies.get(r.dataset.n);
        if (!body) continue;
        let box = frame.querySelector(":scope>.notes");
        if (!box) {
            box = document.createElement("div");
            box.className = "notes";
            frame.append(box);
        }
        box.append(body);
        for (const q of body.querySelectorAll("p")) ready(q);
        made.push(r.dataset.n);
    }
    return made;
}
function back(frame, bodies, which) {
    const box = frame.querySelector(":scope>.notes");
    for (const n of which) bodies.get(n)?.remove();
    if (box && !box.children.length) box.remove();
}

/// `frames` 一个个填，填不下的留在 `queue` 里。
function fill(frames, queue, bodies, state) {
    for (const frame of frames) {
        if (!queue.length) break;
        const c = frame.firstElementChild;
        let none = true;
        while (queue.length) {
            const p = queue[0], start = p.dataset.start;
            if (start && !state.none) {
                if (!none) break;
                if (start != "column" && frame.dataset.k != "0") break;
                const page = frame.dataset.page;
                if (["page", "odd", "even"].includes(start) && page == state.page) break;
                if (start == "odd" && !(page % 2) || start == "even" && page % 2) {
                    if (page % 1 == 0) break;
                }
            }
            c.append(p);
            if (none) p.classList.add("top");
            ready(p);
            if (none) first(frame);
            let refs = notes(frame, p, bodies);
            let out = edge(frame);
            if (!outside(p, out)) {
                queue.shift();
                none = state.none = false;
                state.page = frame.dataset.page;
                continue;
            }
            // 放不下：先不算脚注剪一刀，留下来的那些引用再把脚注放回来，直到都放得下。
            back(frame, bodies, refs);
            let rest = null, kept = true;
            for (let i = 0; i < 6; i++) {
                out = edge(frame);
                if (i && !outside(p, out)) break;
                const more = cut(p, out);
                if (!more) {
                    kept = false;
                    break;
                }
                if (rest) {
                    // 两次剪下来的接回一段。
                    join(more, rest);
                }
                rest = more;
                back(frame, bodies, refs);
                refs = notes(frame, p, bodies);
                if (!refs.length) break;
            }
            const least = +p.dataset.lines || 0;
            if (kept && least > 1 && !none) {
                const tops = new Set(lines(p).filter(r => r.width).map(r => Math.round(r.bottom / 3)));
                kept = tops.size >= least;
            }
            if (!kept) {
                back(frame, bodies, refs);
                if (rest) {
                    // 剪开过又不要了，接回原样。
                    join(p, rest);
                    p.classList.remove("more");
                    p.style.paddingBlockEnd = p.style.textAlignLast = "";
                }
                p.classList.remove("top");
                p.remove();
                // 跟着下一段走的标题，不能留在框底。
                while (!none) {
                    const last = blocks(c).pop();
                    if (!last || last.dataset.keep === undefined || blocks(c).length < 2) break;
                    back(frame, bodies, [...last.querySelectorAll(".fn[data-n]")].map(e => e.dataset.n));
                    queue.unshift(last);
                    last.remove();
                }
                break;
            }
            queue[0] = rest;
            state.none = false;
            state.page = frame.dataset.page;
            break;
        }
    }
    return queue;
}

/// 一段横跨几栏的，放在这几栏的最上面，各栏往下让。
function across(group, queue, state) {
    if (group.length < 2 || group[0].classList.contains("v")) return;
    const box = document.createElement("div");
    const [a, z] = [group[0], group[group.length - 1]];
    const own = a.getBoundingClientRect(), to = z.getBoundingClientRect();
    box.className = "frame span";
    box.dataset.first = a.dataset.first;
    box.style.cssText = `left:${a.style.left};top:${a.style.top};width:${to.right - own.left}px;height:${own.height}px`;
    const c = document.createElement("div");
    c.className = "c";
    box.append(c);
    a.before(box);
    while (queue.length && queue[0].dataset.span !== undefined) {
        const p = queue[0];
        if (p.dataset.start && !state.none && c.children.length) break;
        c.append(p);
        ready(p);
        if (c.children.length == 1) {
            p.classList.add("top");
            first(box);
        }
        if (outside(p, edge(box))) {
            p.remove();
            break;
        }
        queue.shift();
        state.none = false;
        state.page = a.dataset.page;
    }
    if (!c.children.length) return box.remove();
    const used = c.getBoundingClientRect().bottom - own.top;
    box.style.height = used + "px";
    for (const f of group) {
        f.style.top = parseFloat(f.style.top) * PT + used + "px";
        f.style.height = parseFloat(f.style.height) * PT - used + "px";
        guard(f, used);
    }
}

/// 几栏一样长：找最矮的、还放得下全部的高度。
function even(group, saved, bodies, state) {
    const full = group[0].getBoundingClientRect().height;
    const set = h => group.forEach(f => f.style.height = h + "px");
    const all = saved.map(p => p.cloneNode(true));
    const lay = h => {
        set(h);
        for (const f of group) for (const p of blocks(f.firstElementChild)) p.remove();
        return fill(group, all.map(p => p.cloneNode(true)), bodies, { ...state }).length == 0;
    };
    let lo = full / group.length / 2, hi = full;
    for (let i = 0; i < 9; i++) {
        const mid = (lo + hi) / 2;
        if (lay(mid)) hi = mid;
        else lo = mid;
    }
    lay(hi);
    set(full);
}

/// 框里的字上下怎么摆。
function settle(frame) {
    const c = frame.firstElementChild, v = frame.classList;
    const mode = ["mid", "end", "all"].find(k => v.contains(k));
    if (!mode || v.contains("v")) return;
    if (c.querySelector(":scope>.w")) return;
    const all = blocks(c);
    if (!all.length) return;
    const box = frame.getBoundingClientRect();
    const notes = frame.querySelector(":scope>.notes");
    const last = all[all.length - 1];
    const pad = parseFloat(getComputedStyle(last).paddingBlockEnd) || 0;
    const low = last.tagName == "P" ? Math.max(...lines(last).map(r => r.bottom)) : last.getBoundingClientRect().bottom - pad;
    const free = (notes ? notes.getBoundingClientRect().top : box.bottom) - low;
    if (free <= 0) return;
    const top = parseFloat(c.style.marginTop) || 0;
    if (mode == "end") c.style.marginTop = top + free + "px";
    else if (mode == "mid") c.style.marginTop = top + free / 2 + "px";
    else all.slice(1).forEach(p => p.style.marginTop = free / (all.length - 1) + "px");
}

function flow() {
    const root = document.body;
    root.classList.add("measure");
    let over = 0;
    const groups = new Map();
    for (const f of root.querySelectorAll(".frame[data-g]")) {
        const g = f.dataset.g;
        if (groups.has(g)) groups.get(g).push(f);
        else groups.set(g, [f]);
    }
    for (const f of root.querySelectorAll(".frame[data-off]")) guard(f);
    for (const s of root.querySelectorAll(".story")) {
        const list = s.dataset.frames.split(" ").map(g => groups.get(g)).filter(Boolean);
        const bodies = new Map([...s.children].filter(e => e.className == "note").map(e => [e.dataset.n, e]));
        const queue = [...s.children].filter(e => e.className != "note");
        const total = queue.reduce((n, p) => n + p.textContent.trim().length, 0);
        const state = { none: true, page: "" };
        list.forEach((g, i) => {
            if (!queue.length) return;
            if (queue[0].dataset.span !== undefined) across(g, queue, state);
            const saved = "even" in g[0].dataset && !bodies.size ? queue.map(p => p.cloneNode(true)) : null;
            const was = { ...state };
            fill(g, queue, bodies, state);
            if (saved && !queue.length) even(g, saved, bodies, was);
            // 文章比文本框多的：再接一页一样的。
            if (queue.length && i == list.length - 1 && s.hasAttribute("data-more")) {
                for (let n = 0; queue.length && n < 5000; n++) g = again(g, queue, bodies, state);
            }
        });
        // 这台电脑上的字体和原来的宽窄不全一样：多出来一点照样显示，多得多的才算放不下。
        const left = queue.reduce((n, p) => n + p.textContent.trim().length, 0);
        const last = list.length && list[list.length - 1];
        if (left && last) {
            if (left <= Math.max(80, total * 0.15)) {
                const c = last[last.length - 1].firstElementChild;
                for (const p of queue) {
                    const own = blocks(c).pop();
                    // 剪开过的，接回那一段后面。
                    if (p.classList.contains("cont") && own?.classList.contains("more")) {
                        join(own, p);
                        own.classList.remove("more");
                        own.style.textAlignLast = "";
                    } else {
                        c.append(p);
                        ready(p);
                    }
                }
            } else over++;
        }
        s.remove();
    }
    for (const g of groups.values()) g.forEach(settle);
    for (const f of root.querySelectorAll(".frame[data-page]")) {
        for (const e of f.querySelectorAll(".pn")) e.textContent = f.dataset.page;
    }
    for (const e of root.querySelectorAll("[data-copy]")) {
        const from = document.getElementById(e.dataset.copy);
        if (!from) continue;
        const twin = from.cloneNode(true);
        for (const k of twin.querySelectorAll("[id]")) k.removeAttribute("id");
        e.append(...twin.childNodes);
    }
    root.classList.remove("measure");
    return over;
}

/// 照这一页再接一页，返回上面的框。
function again(group, queue, bodies, state) {
    const sheet = group[0].closest(".sheet");
    const next = sheet.cloneNode(true);
    for (const e of next.querySelectorAll("[id]")) e.removeAttribute("id");
    for (const e of next.querySelectorAll(".story,.notes,.span")) e.remove();
    const page = +group[0].dataset.page + 1;
    const frames = [...next.querySelectorAll(".frame[data-g]")];
    for (const f of frames) {
        f.dataset.page = page;
        for (const p of blocks(f.firstElementChild)) p.remove();
    }
    sheet.after(next);
    fill(frames, queue, bodies, state);
    // 一样都放不下，再接也没有用。
    if (!frames.some(f => blocks(f.firstElementChild).length)) {
        frames[0].firstElementChild.append(...queue.splice(0));
    }
    return frames;
}
