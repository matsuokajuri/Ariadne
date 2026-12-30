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
    // 日期换成了脚本里的日期对象，显示出来带着时分秒和时区；照原文留着。日期、日期时间各一处。
    ['this[sl]=e?new Date(e):null}', 'this[sl]=e||null}'],
    ['this[sl]=e?new Date(e):null}', 'this[sl]=e||null}'],
    // 表单合并了数据、还没有排版的时候，先跑里面的脚本。名字是压缩以后的，换了版本要重新对。
    [
        '_createPagesHelper(){const e=this.form[of]();',
        'async _createPagesHelper(){await globalThis.formBound(this.form,this.root,{kids:jl,kind:Ll,text:sl,up:Nf,' +
            'push:Jo,drop:Jl,put:Fl,copy:al,id:hf,value:nf,data:rl,plain:rf,word:createText,' +
            'make:(k,a)=>Object.hasOwn(TemplateNamespace,k)?TemplateNamespace[k](a):null});const e=this.form[of]();',
    ],
    // 存表单时记下的样子，它自己不看。
    [
        'if(!a.has(s))continue;const r=this.xref.fetchIfRef(t[e+1]);',
        'const r=this.xref.fetchIfRef(t[e+1]);if("form"===s&&r instanceof BaseStream)' +
            'globalThis.formState??=stringToUTF8String(r.getString());if(!a.has(s))continue;',
    ],
    [
        'static _createDocument(e){return e.get("/xdp:xdp")?e.values().join(""):e.get("xdp:xdp")}',
        'static _createDocument(e){return e.get("/xdp:xdp")?e.values().join(""):globalThis.formState=e.get("xdp:xdp")}',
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

// 脚本在自己的线程里跑，这么久还没有完就不等了。
const PATIENCE = 5000;
// 一份表单里最多照着改出这么多新的来。
const MOST = 20000;
let scripts = null;
const ask = (message) =>
    new Promise((done) => {
        if (!scripts) return done(null);
        const late = setTimeout(() => {
            scripts?.terminate();
            scripts = null;
            done(null);
        }, PATIENCE);
        const answer = (v) => {
            clearTimeout(late);
            done(v);
        };
        scripts.onmessage = (e) => answer(e.data);
        scripts.onerror = (e) => answer({ broken: e.message });
        scripts.postMessage(message);
    });

const told = { ran: 0, failed: [] };
const hear = (answer) => {
    if (!answer || answer.broken) {
        told.failed.push(answer?.broken ?? 'timeout');
        return null;
    }
    told.failed.push(...answer.failed.filter((f) => !told.failed.includes(f)));
    return answer;
};
let real = [];
let shown = new Map();
let waits = new Set();

const savedState = () => {
    const text = globalThis.formState;
    if (!text?.includes('xfa-form')) return null;
    const xml = new DOMParser().parseFromString(text, 'application/xml');
    const form = [...xml.getElementsByTagName('*')].find((e) => e.localName === 'form' && /xfa-form/.test(e.namespaceURI));
    const plain = (e) => [
        e.localName,
        Object.fromEntries([...e.attributes].map((a) => [a.name, a.value])),
        e.children.length ? null : e.textContent,
        [...e.children].map(plain),
    ];
    return form ? plain(form) : null;
};

globalThis.formBound = async (form, root, N) => {
    const copy = (x, kind) => {
        real.push(x);
        const attrs = {};
        for (const k of Object.getOwnPropertyNames(x)) {
            const v = x[k];
            if (typeof v === 'string' || typeof v === 'number') attrs[k] = v;
            else if (v && Object.hasOwn(v, 'r') && Object.hasOwn(v, 'b')) attrs[k] = [v.r, v.g, v.b].join();
        }
        if (kind === 'node') attrs.name = x[N.kind];
        let text = x[N.text];
        if (text && typeof text === 'object') text = x[N.plain]();
        text = text === undefined || text === null ? null : x[N.kind] === 'image' ? '' : String(text);
        const kids = x[N.kids]();
        const kept = x[N.data] && kind !== 'node' ? !!x[N.data][N.plain]()?.trim() : false;
        return [kind ?? x[N.kind], attrs, kids.length && kind === 'node' ? null : text, kids.map((k) => copy(k, kind === 'node' ? kind : undefined)), kept];
    };
    const job = { form: copy(form, 'form'), template: copy(root.template) };
    real.push(null);
    job.data = root.datasets?.data ? copy(root.datasets.data, 'node') : ['node', { name: 'data' }, null, []];
    const top = form.subform?.children?.[0];
    if (top?.restoreState === 'auto') job.saved = savedState();
    job.locale = [top?.locale].find((l) => l && l !== 'ambient') ?? '';
    const code = ['pictures', 'formcalc', 'scripts', 'calc', 'thread'].map((id) => document.getElementById(id).textContent);
    scripts = new Worker(URL.createObjectURL(new Blob(code.map((c) => `${c}\n`), { type: 'text/javascript' })));
    const answer = hear(await ask({ open: job }));
    if (!answer) return;
    told.ran = answer.ran;
    let made = 0;
    const join = (up, x) => {
        const kind = x[N.kind];
        if (up[kind]?.isXFAObjectArray) up[kind].push(x);
        else if (up[kind] === null) up[kind] = x;
    };
    const does = {
        attr(id, name, value) {
            const x = real[id];
            const like = x && Object.hasOwn(x, name) && N.make(x[N.kind], { [name]: value });
            if (like) x[name] = like[name];
        },
        text(id, value) {
            if (real[id]) real[id][N.text] = String(value);
        },
        new(up, id, kind, attrs, text) {
            const x = real[up] && N.make(kind, attrs);
            if (!x || made++ > MOST) return;
            if (text !== null) x[N.text] = text;
            join(real[up], x);
            real[up][N.push](x);
            real[id] = x;
        },
        gone(id) {
            const x = real[id];
            const up = x?.[N.up];
            if (!up) return;
            up[N.drop](x);
            const list = up[x[N.kind]];
            if (list?.isXFAObjectArray) list.children.splice(list.children.indexOf(x), 1);
            else if (list === x) up[x[N.kind]] = null;
        },
        copy(from, up, where, id) {
            if (!real[from] || !real[up]) return;
            const x = real[from][N.copy]();
            join(real[up], x);
            real[up][N.put](where, x);
            const walk = (y) => {
                made++;
                real[id++] = y;
                y[N.kids]().forEach(walk);
            };
            if (made < MOST) walk(x);
        },
        move(id, where) {
            const x = real[id];
            const up = x?.[N.up];
            if (!up) return;
            up[N.drop](x);
            up[N.put](where, x);
        },
    };
    for (const [what, ...op] of answer.ops) if (Object.hasOwn(does, what)) does[what](...op);
    for (const [id, text] of answer.values) real[id]?.[N.value](N.word(String(text)));
    const named = (id) => real[id]?.[N.id];
    shown = new Map(answer.shown.map(([id, text]) => [named(id), text]));
    waits = new Set(answer.waits);
    globalThis.nameOf = named;
};

// 把字写进排好的一处：输入框里的，或者一段说明。
const put = (x, text) => {
    if (x.name === 'textarea') x.attributes.textContent = text;
    else if (x.name === 'input' && !/checkbox|radio/.test(x.attributes.type ?? '')) x.attributes.value = text;
    else if (typeof x.value === 'string') x.value = text;
    else return (x.children ?? []).some((k) => k && put(k, text));
    return true;
};
const settle = async (pages) => {
    const at = new Map();
    pages.forEach((page, i) => {
        const walk = (x) => {
            const id = x?.attributes?.id;
            if (id) at.set(id, [...(at.get(id) ?? []), [i, x]]);
            x?.children?.forEach(walk);
        };
        walk(page);
    });
    const waiting = {};
    for (const id of waits) {
        const own = at.get(nameOf(id));
        if (own) waiting[id] = own.map(([i]) => i);
    }
    const late = Object.keys(waiting).length ? hear(await ask({ place: { at: waiting, count: pages.length } })) : null;
    scripts?.terminate();
    for (const [id, text] of shown) for (const [, x] of at.get(id) ?? []) put(x, text);
    for (const [page, id, text, presence] of late?.placed ?? []) {
        const all = at.get(nameOf(id)) ?? [];
        const own = all.filter(([i]) => i === page);
        for (const [, x] of own.length ? own : all) {
            if (text !== null) put(x, text);
            if (presence !== null) x.attributes.style.visibility = presence === 'visible' ? 'visible' : 'hidden';
        }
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
    if (!doc.isPureXfa) return { pages: 0 };
    const pages = doc.allXfaHtml?.children ?? [];
    // PDF 的页面最多 200 英寸；更大的是文件坏了，会一直印不完。放得太远的也一样。
    const fits = (v) => parseFloat(v) > 0 && parseFloat(v) <= 14400;
    const sides = pages.flatMap((p) => [p.attributes.style.width, p.attributes.style.height]);
    const near = (x) =>
        Object.values(x?.attributes?.style ?? {}).every((v) => !(Math.abs(parseFloat(v)) > 1e5)) &&
        (x?.children ?? []).every(near);
    if (!sides.every(fits) || !pages.every(near)) return { pages: 0 };
    await settle(pages);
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
    return { pages: pages.length, ...told };
};
