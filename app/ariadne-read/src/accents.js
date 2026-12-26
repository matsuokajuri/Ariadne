// 带音调的字母。先不带参数跑一遍，说出每种字体写法用到了哪些；
// 知道哪些显示不好以后，再带着替它们的字体跑一遍（见 accents.rs）。
(async mend => {
    const ANY = /[\u00c0-\u1fff\u3099\u309a]/;
    const EACH = /[^\p{M}]\p{M}+|[\u00c0-\u024f\u0370-\u04ff\u1e00-\u1fff]/gu;
    const MINE = 'ariadne-accents-';
    const whole = s => {
        const c = s.normalize('NFC');
        return [...c].length == 1 && c.normalize('NFD') != c ? c : '';
    };
    // Word 文档的正文还在 <template> 里，那里头不算样式：照着外面各层搭一副空架子，放到页面上问。
    const stage = document.createElement('div');
    const frame = e => {
        const up = [];
        for (let a = e; a; a = a.parentElement) up.unshift(a);
        const key = up.map(a => [a.localName, a.getAttribute('class'), a.getAttribute('style')].join('|')).join('\n');
        if (!chains.has(key)) {
            let at = stage;
            for (const a of up) {
                const c = at.appendChild(document.createElementNS(a.namespaceURI, a.localName));
                for (const k of ['class', 'style']) if (a.hasAttribute(k)) c.setAttribute(k, a.getAttribute(k));
                at = c;
            }
            chains.set(key, getComputedStyle(at).fontFamily);
        }
        return chains.get(key);
    };
    const chains = new Map();
    const chain = e => {
        if (!chains.has(e)) chains.set(e, e.ownerDocument == document ? getComputedStyle(e).fontFamily : frame(e));
        return chains.get(e);
    };
    const texts = [];
    const roots = [document, ...[...document.querySelectorAll('template:is(.sec,.hf,.note)')].map(t => t.content)];
    for (const root of roots) {
        const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        for (let n; (n = walk.nextNode());) {
            const e = n.parentElement;
            if (e && ANY.test(n.data) && !/^(script|style|title|noscript)$/.test(e.localName)) texts.push(n);
        }
    }
    if (roots.length > 1) document.body.append(stage);
    if (!mend) {
        const used = new Map();
        for (const n of texts) {
            for (const m of n.data.match(EACH) || []) {
                const c = whole(m), k = c && chain(n.parentElement);
                if (c) used.set(k, (used.get(k) || new Set()).add(c));
            }
        }
        // 网页自带的字体这边看不到，用了它们的不动。`i` 加数字是我们自己起的别名。
        stage.remove();
        const own = [...document.fonts].map(f => f.family.replace(/["']/g, '')).filter(f => !/^i\d+$/.test(f));
        return { used: [...used].map(([k, v]) => [k, [...v].join('')]), own };
    }
    const to = new Map(), fonts = [];
    for (const [k, parts] of mend) {
        const names = parts.map(([letters, faces]) => {
            const name = MINE + fonts.length;
            const unicodeRange = [...letters].map(c => 'U+' + c.codePointAt(0).toString(16)).join();
            for (const [full, weight, style] of faces) {
                fonts.push(new FontFace(name, `local("${full}")`, { unicodeRange, weight: String(weight), style }));
            }
            return `"${name}"`;
        });
        to.set(k, names.join() + ',' + k);
    }
    // 先都问完再改，免得改了外面的，里面的跟着变。
    const all = texts.map(n => [n, to.get(chain(n.parentElement))]);
    stage.remove();
    for (const [n, family] of all) {
        if (!family) continue;
        n.data = n.data.replace(EACH, m => whole(m) || m);
        n.parentElement.style.setProperty('font-family', family, 'important');
    }
    for (const f of fonts) document.fonts.add(f);
    await Promise.all(fonts.map(f => f.load().catch(() => 0)));
})
