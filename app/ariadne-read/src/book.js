// 在一章装好以后跑：垫上我们的底样，量一量这一章该印在多大的纸上。
(async o => {
    const d = document, X = 'http://www.w3.org/1999/xhtml', e = d.documentElement;
    if (!location.href.startsWith(o.host)) return { blank: 1 };
    if (d.getElementsByTagName('parsererror').length) return { again: 1 };
    const make = (tag, text) => {
        const n = d.createElementNS(X, tag);
        if (text) n.textContent = text;
        return n;
    };
    // 直接拿一张 SVG 当一页：固定版式的按它自己的大小，别的铺满一页。
    if (e.localName == 'svg') {
        const box = e.viewBox.baseVal, own = l => l.unitType != 2 && l.value > 0 ? l.value : 0;
        let w = own(e.width.baseVal), h = own(e.height.baseVal);
        if (!(w && h)) [w, h] = box?.width > 0 && box.height > 0 ? [box.width, box.height] : o.size;
        if (!e.hasAttribute('viewBox')) e.setAttribute('viewBox', `0 0 ${w} ${h}`);
        for (const side of ['width', 'height']) e.setAttribute(side, '100%'), e.style.setProperty(side, '100%', 'important');
        await d.fonts.ready;
        return o.fixed ? { size: [w, h] } : { full: 1 };
    }
    let head = d.head;
    if (!head) e.insertBefore(head = make('head'), e.firstChild);
    const b = d.body;
    if (!b) return { blank: 1 };
    if (!e.getAttribute('lang') && !e.getAttribute('xml:lang') && o.lang) e.setAttribute('lang', o.lang);
    // 书自己没说的才用这些；书说了的听书的。
    head.insertBefore(make('style', o.base), head.firstChild);

    const media = b.querySelector('video,audio') ? 1 : 0;
    const see = n => n.namespaceURI == X || n.localName != 'image';
    const pics = [...b.querySelectorAll('img,svg,object,video')].filter(n => see(n) && !n.parentElement.closest('svg'));
    const words = b.innerText.trim();
    if (!words && !pics.length) {
        const back = getComputedStyle(b).backgroundImage != 'none' || b.querySelector('hr,canvas,table,[style*=background]');
        if (!back && !o.fixed) return { blank: 1, media };
    }

    // 几章并在一起的：每章从新的一页开始，正文自己的上边距（只有第一页有）也一样。
    const starts = [...b.querySelectorAll(`:scope>div[id^="${o.chapter}"]`)];
    const own = getComputedStyle(b), num = s => parseFloat(s) || 0;
    const pad = num(own.paddingBlockStart) + num(own.borderBlockStartWidth), out = num(own.marginBlockStart);
    starts.forEach((m, i) => {
        const n = m.nextElementSibling;
        if (!i || !n || starts.includes(n)) return;
        const mine = num(getComputedStyle(n).marginBlockStart);
        n.style.setProperty('margin-block-start', (pad ? out + pad + mine : Math.max(out, mine)) + 'px', 'important');
        n.style.setProperty('break-before', 'page', 'important');
        if (/^(p|h[1-6]|div|section|article|header|blockquote)$/.test(n.localName)) n.prepend(m), m.style.cssText = 'height:0;position:absolute';
        else m.style.breakBefore = 'page';
    });

    // 别的章节、目录要跳到的地方：有人指着它，印出来的 PDF 里才有它的位置。
    const marks = make('div');
    marks.style.display = 'none';
    for (const id of o.marks) marks.append(Object.assign(make('a'), { href: '#' + encodeURIComponent(id) }));

    if (o.fixed) {
        const m = [...d.querySelectorAll('meta')].find(m => m.name == 'viewport');
        const num = k => parseFloat((m?.content || '').match(new RegExp('(?:^|[\\s,;])' + k + '\\s*=\\s*([\\d.]+)'))?.[1]);
        let w = num('width'), h = num('height');
        if (!(w > 0 && h > 0)) [w, h] = o.size;
        head.append(make('style', `@page{margin:0!important}html{width:${w}px;height:${h}px;overflow:hidden}body{margin:0;min-height:100%}`));
        b.append(marks);
        await d.fonts.ready;
        return { size: [w, h], media };
    }
    // 整章就是一张图（封面、插图页）：占满一页，不留边。
    const one = pics.length == 1 && !words && pics[0];
    if (one) {
        const own = one.localName == 'img' ? [one.naturalWidth, one.naturalHeight] : [one.getBoundingClientRect().width, 9e9];
        if (Math.min(...own) >= 300) {
            if (one.localName == 'svg') {
                if (!one.hasAttribute('viewBox')) {
                    const r = one.getBoundingClientRect();
                    one.setAttribute('viewBox', `0 0 ${r.width} ${r.height}`);
                }
                one.setAttribute('preserveAspectRatio', 'xMidYMid meet');
            }
            b.replaceChildren(one);
            for (const n of [e, b]) n.removeAttribute('class'), n.removeAttribute('style');
            one.removeAttribute('class');
            one.setAttribute('style', 'position:absolute!important;inset:0!important;margin:0!important;border:0!important;'
                + 'width:100vw!important;height:100vh!important;max-width:none!important;max-height:none!important;object-fit:contain!important');
            head.append(make('style', '@page{margin:0!important}html,body{margin:0!important;padding:0!important;writing-mode:horizontal-tb!important}'));
            return { full: 1, media };
        }
    }
    // 行距在书自己的上面放宽、收紧，标题和代码不动。先量完再改，不然会一层层乘下去。
    if (o.line != 1) {
        const all = [e, b, ...b.querySelectorAll('*')].filter(n => n.namespaceURI == X && !n.closest('h1,h2,h3,h4,h5,h6,pre'));
        const tall = all.map(n => {
            const s = getComputedStyle(n);
            return parseFloat(s.lineHeight) / parseFloat(s.fontSize) || 1.35;
        });
        all.forEach((n, i) => n.style.setProperty('line-height', tall[i] * o.line, 'important'));
    }
    head.append(make('style', o.last));
    b.append(marks);
    // 比纸还宽的公式缩小到放得下。纸比现在的窗口窄，外面缩进了多少是一样的。
    for (const m of b.querySelectorAll('math')) {
        const own = m.getAttribute('style');
        m.style.display = 'inline math';
        const w = m.getBoundingClientRect().width, box = m.parentElement.closest('p,div,li,blockquote,body');
        const room = m.closest('table') ? o.wide : o.wide - b.clientWidth + box.clientWidth;
        own == null ? m.removeAttribute('style') : m.setAttribute('style', own);
        if (w > room && room > 0) m.style.fontSize = Math.max(room / w * .98, .35) + 'em';
    }
    await d.fonts.ready;
    return { down: /^(vertical|tb)-rl/.test(getComputedStyle(b).writingMode) ? 1 : 0, media };
})
