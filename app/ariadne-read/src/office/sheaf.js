// 在 Edge 里跑：给图片填上内容，量出每页多大，再定纸张。
"use strict";
const mime = d => d.slice(5, d.indexOf(";"));
const bytes = d => Uint8Array.from(atob(d.slice(d.indexOf(",") + 1)), c => c.charCodeAt(0));

async function lay() {
    const urls = P.map(d => d && URL.createObjectURL(new Blob([bytes(d)], { type: mime(d) })));
    let lost = 0;
    const waits = [];
    for (const e of document.querySelectorAll('[src^="pic:"],[href^="pic:"]')) {
        const by = e.hasAttribute("src") ? "src" : "href";
        const url = urls[+e.getAttribute(by).slice(4)];
        const probe = new Image();
        probe.src = url || "data:,";
        waits.push(probe.decode().then(() => e.setAttribute(by, url), () => {
            // 留一个写明了的框，不能像什么都没有一样。
            lost++;
            if (by == "href") return e.removeAttribute(by);
            const box = document.createElement("div");
            box.className = "miss " + e.className;
            box.style.cssText = e.style.cssText;
            box.textContent = LOST;
            e.replaceWith(box);
        }));
    }
    await Promise.all(waits);
    await Promise.all([...document.images].map(i => i.decode().catch(() => 0)));
    await Promise.all([...document.fonts].map(f => f.load().catch(() => 0)));
    const over = typeof flow == "function" ? flow() : 0;
    const css = document.createElement("style");
    const pages = [...document.querySelectorAll("body>.sheet")];
    const sizes = pages.map(p => {
        const e = p.firstElementChild, has = p.getBoundingClientRect();
        if (!GROW || !e) return [has.width, has.height];
        // 字比估计的宽、高的，纸跟着大。
        return [Math.max(has.width, e.scrollWidth), Math.max(has.height, e.scrollHeight)];
    });
    pages.forEach((p, i) => {
        const [w, h] = sizes[i];
        css.textContent += `@page s${i}{margin:0;size:${w}px ${h}px}.s${i}{page:s${i};width:${w}px!important;height:${h}px!important}`;
        p.classList.add("s" + i);
    });
    document.head.append(css);
    return { lost, over };
}
