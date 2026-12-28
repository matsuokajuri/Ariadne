// 动态表单排成一页页：排版的是 pdf.js（`components/`），这里只把它接上。
const bytes = (id) => Uint8Array.from(atob(document.getElementById(id).textContent), (c) => c.charCodeAt(0));
const program = (code) => import(URL.createObjectURL(new Blob([code], { type: 'text/javascript' })));

// 这一版 pdf.js 的两处错误，会让整份表单排不出来：量粗体、斜体的字要调用一个不存在的函数；
// 表单没有写字体资源时，不准备代替的字体。换了版本找不到原文，就照原样用。
const MENDED = [
    [
        'class TextMeasure{',
        'class TextMeasure{pushFont(e){this.pushData(e,{top:NaN,bottom:NaN,left:NaN,right:NaN},null)}',
    ],
    [
        'const n=await a.getAsync("DR");if(!(n instanceof Dict))return;',
        'let n=await a.getAsync("DR");n instanceof Dict||(n=Dict.empty);',
    ],
    [
        'const s=n.get("Font");if(!(s instanceof Dict))return;const r=Object.assign(',
        'let s=n.get("Font");s instanceof Dict||(s=Dict.empty);const r=Object.assign(',
    ],
];
const mended = (id) =>
    MENDED.reduce((code, [from, to]) => code.replace(from, () => to), new TextDecoder().decode(bytes(id)));

class Files {
    async fetch({ filename }) {
        if (!document.getElementById(filename)) throw new Error(filename);
        return bytes(filename);
    }
}
const links = {
    addLinkAttributes(a, url) {
        if (/^(https?|mailto):/i.test(url)) a.href = url;
    },
};

// pdf.js 给字体的名字加了引号，Edge 把引号也当成名字的一部分，就对不上了。
globalThis.FontFace = class extends FontFace {
    constructor(name, ...rest) {
        super(name.replace(/^(["'])(.*)\1$/, '$2'), ...rest);
    }
};

const lay = async () => {
    // 就在这一页里跑，不另开线程。
    globalThis.pdfjsWorker = await program(mended('worker'));
    const pdf = await program(bytes('program'));
    const task = pdf.getDocument({
        data: bytes('data'),
        enableXfa: true,
        isEvalSupported: false,
        useWorkerFetch: false,
        standardFontDataUrl: '/',
        BinaryDataFactory: Files,
        verbosity: 0,
    });
    const words = [...PASSWORDS];
    task.onPassword = (answer) => {
        const next = words.shift();
        if (next === undefined) task.destroy();
        else answer(next);
    };
    const doc = await task.promise.catch((e) => {
        // 它自己的错误不是 `Error`，不拆开就只剩一个名字。
        throw new Error([e.name, e.message, e.details].filter(Boolean).join('：'));
    });
    if (!doc.isPureXfa) return 0;
    const pages = doc.allXfaHtml?.children ?? [];
    const css = [];
    for (const [i, xfaHtml] of pages.entries()) {
        const { width, height } = xfaHtml.attributes.style;
        const size = `${parseFloat(width)}pt ${parseFloat(height)}pt`;
        const [w, h] = size.split(' ');
        const k = 96 / 72;
        const page = document.createElement('div');
        page.className = 'page';
        page.style.cssText = `width:${w};height:${h};page:p${i}`;
        css.push(`@page p${i}{size:${size}}`);
        const div = document.createElement('div');
        page.append(div);
        document.body.append(page);
        pdf.XfaLayer.render({
            viewport: { transform: [k, 0, 0, k, 0, 0] },
            div,
            xfaHtml,
            annotationStorage: doc.annotationStorage,
            linkService: links,
            intent: 'print',
        });
    }
    const style = document.createElement('style');
    style.textContent = css.join('');
    document.head.append(style);
    const pictures = [...document.images].map((i) => i.decode().catch(() => {}));
    await Promise.all([document.fonts.ready, ...pictures]);
    return pages.length;
};
