// 动态表单里的脚本。它们在一个单独的线程里跑：没有网络，碰不到排版的那一页，太久不停就整个停掉。
// 这里有的只是表单的一份抄本；脚本对它做的改动记成一条条，由排版那边照着改真的那份。
//
// 只跑打开时本来就会跑的：初始化、计算、表单就绪、排版就绪。点击、输入之类等人来做的不跑。

const HOLDS = new Set(['form', 'subform', 'subformSet', 'area', 'field', 'draw', 'exclGroup', 'pageSet', 'pageArea', 'contentArea']);
// 没有名字时，找里面的东西可以直接看穿它。
const CLEAR = new Set(['subform', 'subformSet', 'area', 'pageSet']);
const VALUED = new Set(['field', 'draw', 'exclGroup']);
const NUMBERS_IN = new Set(['decimal', 'float', 'integer']);
const RAW = Symbol('item');
// 一个空的重复几遍计算还没有定下来，就当它定不下来了。
const ROUNDS = 8;

const items = [];
let ops = [];
let failed = [];
let ran = 0;
let age = 0;
let locale = 'en_US';
let paging = null;

class Item {
    constructor(kind, attrs, text, up) {
        this.id = items.push(this) - 1;
        Object.assign(this, { kind, attrs, text, up, kids: [], tpl: null, own: null, kept: false, view: null });
    }
    get name() {
        return this.attrs.name ?? '';
    }
}

// 抄本送过来的样子：[种类, 属性, 文字, 里面的, 值是数据里存着的]。
const grown = ([kind, attrs, text, kids, kept], up) => {
    const x = new Item(kind, attrs, text, up);
    x.kept = !!kept;
    x.kids = kids.map((k) => grown(k, x));
    return x;
};

const holds = (x) => HOLDS.has(x.kind);
const part = (x, kind) => x?.kids.find((k) => k.kind === kind);
const parts = (x, ...path) => path.reduce(part, x);

const named = (x) => {
    if (x.seen !== age) {
        x.seen = age;
        x.names = new Map();
        const walk = (y) => {
            for (const k of y.kids) {
                if (!holds(k) && k.kind !== 'node') continue;
                if (k.name) x.names.set(k.name, [...(x.names.get(k.name) ?? []), k]);
                if (!k.name && CLEAR.has(k.kind)) walk(k);
            }
        };
        walk(x);
    }
    return x.names;
};
const find = (x, name) => named(x).get(name) ?? [];
const alike = (x) => (x.up ? (x.name ? x.up.kids.filter((k) => k.name === x.name && holds(k)) : x.up.kids.filter((k) => k.kind === x.kind)) : [x]);

// 改动

const change = (...op) => ops.push(op);

const setAttr = (x, name, value) => {
    const v = String(value);
    if (String(x.attrs[name] ?? '') === v) return;
    x.attrs[name] = v;
    change('attr', x.id, name, v);
};
const setText = (x, value) => {
    // 一个字段的值，不管从哪里写都是一回事。
    const own = x.up?.kind === 'value' && x.up.up;
    if (own && VALUED.has(own.kind)) return write(own, value);
    const v = value === null || value === undefined ? '' : String(value);
    if (x.text === v) return;
    x.text = v;
    change('text', x.id, v);
};
const create = (up, kind, attrs = {}, text = null) => {
    const x = new Item(kind, attrs, text, up);
    up.kids.push(x);
    change('new', up.id, x.id, kind, attrs, text);
    age++;
    return x;
};
const remove = (x) => {
    const i = x.up.kids.indexOf(x);
    if (i < 0) return;
    x.up.kids.splice(i, 1);
    change('gone', x.id);
    age++;
};
const need = (x, kind, attrs) => part(x, kind) ?? create(x, kind, attrs);

// 值

const content = (x) => {
    const v = part(x, 'value');
    return v?.kids.find((k) => k.kind !== 'image') ?? v?.kids[0] ?? null;
};
const choices = (x, saved) => {
    const lists = x.kids.filter((k) => k.kind === 'items');
    const own = saved ? lists.find((l) => +l.attrs.save === 1) ?? lists[0] : lists.find((l) => +l.attrs.save !== 1) ?? lists[0];
    return own?.kids.map((k) => k.text ?? '') ?? [];
};
const boxed = (x) => part(part(x, 'ui') ?? x, 'checkButton');

const read = (x) => {
    if (x.kind === 'exclGroup') {
        for (const k of x.kids) if (k.kind === 'field' && picked(k)) return read(k);
        return null;
    }
    const c = content(x);
    if (x.up?.kind === 'exclGroup' && !picked(x)) return null;
    const text = c?.text;
    if (text === null || text === undefined || text === '') return null;
    if (x.kind === 'field' && (NUMBERS_IN.has(c.kind) || part(part(x, 'ui') ?? x, 'numericEdit')) && Number.isFinite(+text)) return +text;
    return text;
};
const picked = (x) => {
    const v = content(x)?.text ?? '';
    return v !== '' && v === (choices(x)[0] ?? '1');
};
const touched = new Set();
const write = (x, value) => {
    touched.add(x);
    if (value !== null && typeof value === 'object' && value[RAW]) value = plain(value[RAW]);
    const v = value === null || value === undefined ? '' : String(value);
    if (x.kind === 'exclGroup') {
        for (const k of x.kids) if (k.kind === 'field') write(k, v);
        return;
    }
    x.was ??= content(x)?.text ?? '';
    const c = content(x);
    if (c) c.text = v;
    else {
        // 只记在抄本里：真的那份由最后的值决定。
        const up = part(x, 'value') ?? new Item('value', {}, null, x);
        if (!x.kids.includes(up)) x.kids.push(up);
        up.kids.push(new Item('text', {}, v, up));
    }
};
const plain = (x) => (VALUED.has(x.kind) ? read(x) : (x.text ?? null));

const formatted = (x) => {
    const v = read(x);
    const picture = parts(x, 'format', 'picture')?.text;
    if (!picture) return null;
    let own = '';
    for (let y = x; y && !own; y = y.up) own = y.attrs.locale ?? '';
    return written(picture, v, own && own !== 'ambient' ? own : locale);
};

// 能重复的子表单

const template = (up, name) => up.tpl?.kids.find((k) => k.name === name && holds(k));
const twin = (form, tpl) => {
    form.tpl = tpl;
    const left = new Map();
    for (const k of form.kids) {
        if (!holds(k)) continue;
        const key = `${k.kind}\n${k.name}`;
        const same = tpl.kids.filter((t) => t.kind === k.kind && t.name === k.name);
        const n = left.get(key) ?? 0;
        left.set(key, n + 1);
        const t = same[Math.min(n, same.length - 1)];
        if (t) twin(k, t);
    }
};
const copied = (tpl, up) => {
    const x = new Item(tpl.kind, { ...tpl.attrs }, tpl.text, up);
    x.tpl = tpl;
    x.kids = tpl.kids.map((k) => copied(k, x));
    return x;
};
const manager = (up, name) => {
    const tpl = template(up, name);
    const have = () => up.kids.filter((k) => k.name === name && holds(k));
    if (!tpl && !have().length) return undefined;
    const occur = () => part(tpl ?? have()[0], 'occur')?.attrs ?? {};
    const limit = (k, other) => (Number.isFinite(parseInt(occur()[k], 10)) ? parseInt(occur()[k], 10) : other);
    const add = (at) => {
        const source = tpl ?? have()[0];
        if (!source || (limit('max', 1) >= 0 && have().length >= limit('max', 1))) return null;
        const same = have();
        let where;
        if (at !== undefined && same[at]) where = up.kids.indexOf(same[at]);
        else if (same.length) where = up.kids.indexOf(same.at(-1)) + 1;
        else {
            // 一个也没有：放在模板里排在它前面的那一个后面。
            const before = tpl.up.kids.slice(0, tpl.up.kids.indexOf(tpl));
            const last = up.kids.findLast((k) => before.includes(k.tpl));
            where = last ? up.kids.indexOf(last) + 1 : 0;
        }
        const first = items.length;
        const x = copied(source, up);
        up.kids.splice(where, 0, x);
        change('copy', source.id, up.id, where, first);
        age++;
        if (started) wake(x);
        return view(x);
    };
    const drop = (n) => {
        const x = have()[n];
        if (x && have().length > limit('min', 0)) remove(x);
    };
    return {
        name: `_${name}`,
        className: 'instanceManager',
        get count() {
            return have().length;
        },
        set count(n) {
            this.setInstances(n);
        },
        get min() {
            return limit('min', 1);
        },
        get max() {
            return limit('max', 1);
        },
        addInstance: () => add(),
        insertInstance: (n) => add(n),
        removeInstance: drop,
        setInstances(n) {
            for (let c = have().length; c < n && add(); ) c = have().length;
            for (let c = have().length; c > n; c--) {
                drop(c - 1);
                if (have().length === c) break;
            }
        },
        moveInstance(from, to) {
            const same = have();
            const [x, y] = [same[from], same[to]];
            if (!x || !y || x === y) return;
            const list = up.kids;
            list.splice(list.indexOf(x), 1);
            list.splice(list.indexOf(y) + (from < to ? 1 : 0), 0, x);
            change('move', x.id, list.indexOf(x));
            age++;
        },
    };
};

// 按路径找：`form1.Page1.Row[2].Amount`、`..Total`、`#subform[0]`、`Row[*]`。

const STEP = /\s*(\.\.|\.)?\s*((?:#?(?:\\.|[^.[\]\\\s])+)|\*)?\s*(?:\[\s*([^\]]*?)\s*\])?/y;
const steps = (text) => {
    const out = [];
    STEP.lastIndex = 0;
    while (STEP.lastIndex < text.length) {
        const m = STEP.exec(text);
        if (!m || !m[0]) return null;
        if (m[2] || m[3]) out.push({ deep: m[1] === '..', name: (m[2] ?? '').replace(/\\(.)/g, '$1'), at: m[3] });
    }
    return out;
};
const below = function* (x) {
    for (const k of x.kids) {
        yield k;
        yield* below(k);
    }
};
const chosen = (list, at, from, name) => {
    if (at === undefined || at === '') return list.slice(0, 1);
    if (at === '*') return list;
    let n = parseInt(at, 10);
    if (/^[+-]/.test(at)) {
        let y = from;
        while (y && y.name !== name) y = y.up;
        n += y ? alike(y).indexOf(y) : 0;
    }
    return list[n] ? [list[n]] : [];
};
const under = (x, { deep, name }) => {
    if (!name) return [x];
    if (deep) return [...below(x)].filter((k) => k.name === name && (holds(k) || k.kind === 'node'));
    if (name === '*') return x.kids.filter((k) => holds(k) || k.kind === 'node');
    if (name[0] === '#') return x.kids.filter((k) => k.kind === name.slice(1));
    const list = find(x, name);
    if (list.length) return list;
    const one = name === 'parent' ? x.up : part(x, name);
    return one ? [one] : [];
};
const scoped = (name, from) => {
    for (let x = from; x; x = x.up) {
        const list = find(x, name);
        if (list.length) return list;
        if (x.name === name && holds(x)) return alike(x);
    }
    return [];
};
// 自己就在一个同名的里面时，说的是自己这一个。
const around = (name, from) => {
    for (let x = from; x; x = x.up) if (x.name === name && holds(x) && !find(from, name).length) return x;
    return null;
};
const START = { $: (x) => x, this: (x) => x, $form: () => form, $template: () => tpl, $data: () => data, $record: () => record(), '!': () => data.up };
const seek = (text, from) => {
    text = String(text).trim().replace(/^!/, '!.').replace(/^xfa\.(?:resolveNodes?|)$/, '');
    let path = steps(text);
    if (!path?.length) return [];
    let now;
    if (path[0].name === 'xfa') {
        path = path.slice(1);
        const first = path[0]?.name;
        now = [first === 'template' ? tpl : first === 'datasets' || first === 'data' ? data.up : form];
        if (['form', 'template', 'datasets'].includes(first)) path = path.slice(1);
    } else if (START[path[0].name] && path[0].name) {
        now = [START[path[0].name](from)].filter(Boolean);
        path = path.slice(1);
    } else {
        const [{ deep, name, at }] = path;
        if (deep || name === '*' || name[0] === '#' || !name) now = chosen(under(from, path[0]), at, from, name);
        else {
            const self = at === undefined && around(name, from);
            let list = self ? [self] : scoped(name, from);
            if (!list.length) list = under(from, path[0]);
            now = chosen(list, at, from, name);
        }
        path = path.slice(1);
    }
    for (const s of path) now = now.flatMap((x) => chosen(under(x, s), s.at, from, s.name));
    return now;
};

const listed = (xs) => {
    const list = xs.map(view);
    return Object.assign(list, {
        item: (i) => list[i] ?? null,
        namedItem: (n) => list.find((v) => v.name === n) ?? null,
    });
};

// 脚本看见的对象

const view = (x) => (x ? (x.view ??= new Proxy(x, trap)) : null);

const paint = (x, path, value) => {
    const to = path.reduce((y, k) => need(y, k), x);
    setAttr(to, 'value', String(value));
};
const paper = (x, path) => path.reduce((y, k) => (y ? part(y, k) : null), x)?.attrs.value ?? '';
const PAINTS = { fillColor: ['border', 'fill', 'color'], fontColor: ['font', 'fill', 'color'], borderColor: ['border', 'edge', 'color'] };
const chooseItem = (x, i) => write(x, choices(x, true)[i] ?? '');

const READS = {
    rawValue: (x) => plain(x),
    formattedValue: (x) => formatted(x) ?? plain(x) ?? '',
    editValue: (x) => plain(x) ?? '',
    name: (x) => x.name,
    className: (x) => x.kind,
    id: (x) => x.attrs.id ?? '',
    parent: (x) => view(x.up),
    parentSubform: (x) => {
        let y = x.up;
        while (y && y.kind !== 'subform') y = y.up;
        return view(y);
    },
    index: (x) => Math.max(0, alike(x).indexOf(x)),
    instanceIndex: (x) => Math.max(0, alike(x).indexOf(x)),
    classIndex: (x) => (x.up ? x.up.kids.filter((k) => k.kind === x.kind).indexOf(x) : 0),
    instanceManager: (x) => (x.up && x.name ? manager(x.up, x.name) : null),
    nodes: (x) => listed(holds(x) ? x.kids.filter(holds) : x.kids),
    all: (x) => listed(alike(x)),
    classAll: (x) => listed(x.up ? x.up.kids.filter((k) => k.kind === x.kind) : [x]),
    isContainer: (x) => holds(x),
    isNull: (x) => plain(x) === null,
    oneOfChild: (x) => view(x.kids[0]),
    somExpression: (x) => {
        const out = [];
        for (let y = x; y?.up; y = y.up) out.unshift(y.name ? `${y.name}[${alike(y).indexOf(y)}]` : `#${y.kind}[${alike(y).indexOf(y)}]`);
        return ['xfa[0]', 'form[0]', ...out].join('.');
    },
    presence: (x) => x.attrs.presence || 'visible',
    access: (x) => x.attrs.access || 'open',
    mandatory: (x) => part(x, 'validate')?.attrs.nullTest || 'disabled',
    selectedIndex: (x) => choices(x, true).indexOf(String(plain(x) ?? '')),
    length: (x) => choices(x).length,
    fillColor: (x) => paper(x, PAINTS.fillColor),
    fontColor: (x) => paper(x, PAINTS.fontColor),
    borderColor: (x) => paper(x, PAINTS.borderColor),
    borderWidth: (x) => String(parts(x, 'border', 'edge')?.attrs.thickness ?? ''),
    dataNode: (x) => view(x),
    model: () => view(form),
    ns: () => 'http://www.xfa.org/schema/xfa-template/3.0/',
    errorText: () => '',
    validationMessage: () => '',
};
const WRITES = {
    rawValue: write,
    formattedValue: write,
    editValue: write,
    selectedIndex: chooseItem,
    mandatory: () => {},
    errorText: () => {},
    validationMessage: () => {},
    fillColor: (x, v) => paint(x, PAINTS.fillColor, v),
    fontColor: (x, v) => paint(x, PAINTS.fontColor, v),
    borderColor: (x, v) => paint(x, PAINTS.borderColor, v),
    borderWidth: (x, v) => setAttr(need(need(x, 'border'), 'edge'), 'thickness', v),
};
const CALLS = {
    resolveNode: (x, text) => view(seek(text, x)[0]),
    resolveNodes: (x, text) => listed(seek(text, x)),
    execEvent: (x, name) => fire(x, (e) => e.attrs.activity === name),
    execInitialize: (x) => tree(x, (y) => fire(y, initial)),
    execCalculate: (x) => tree(x, reckon),
    execValidate: () => true,
    addItem: (x, text, value) => {
        const lists = x.kids.filter((k) => k.kind === 'items');
        const shown = lists.find((l) => +l.attrs.save !== 1) ?? lists[0] ?? create(x, 'items');
        create(shown, 'text', {}, String(text));
        const saved = lists.find((l) => +l.attrs.save === 1 && l !== shown);
        if (saved) create(saved, 'text', {}, String(value ?? text));
        else if (value !== undefined && value !== text) {
            const own = create(x, 'items', { save: '1' });
            for (const k of shown.kids.slice(0, -1)) create(own, 'text', {}, k.text);
            create(own, 'text', {}, String(value));
        }
    },
    clearItems: (x) => x.kids.filter((k) => k.kind === 'items').forEach((l) => [...l.kids].forEach(remove)),
    deleteItem: (x, i) => x.kids.filter((k) => k.kind === 'items').forEach((l) => l.kids[i] && remove(l.kids[i])),
    setItems: (x, text, wide = 1) => {
        CALLS.clearItems(x);
        const list = String(text).split(',');
        for (let i = 0; i < list.length; i += wide) CALLS.addItem(x, list[i], wide > 1 ? list[i + 1] : undefined);
    },
    getDisplayItem: (x, i) => choices(x)[i] ?? null,
    getSaveItem: (x, i) => choices(x, true)[i] ?? null,
    boundItem: (x, text) => choices(x, true)[choices(x).indexOf(String(text))] ?? text,
    getItemState: (x, i) => READS.selectedIndex(x) === i,
    setItemState: (x, i, on) => on && chooseItem(x, i),
    getAttribute: (x, name) => String(x.attrs[name] ?? ''),
    setAttribute: (x, value, name) => setAttr(x, name, value),
    getElement: (x, kind, i = 0) => view(x.kids.filter((k) => k.kind === kind)[i] ?? need(x, kind)),
    isPropertySpecified: (x, name) => !!(x.attrs[name] || part(x, name)),
    assignNode: (x, path, value) => {
        const to = seek(path, x)[0];
        if (to) write(to, value);
        return view(to);
    },
    item: (x, i) => view(x.kids[i]),
    namedItem: (x, name) => view(find(x, name)[0]),
    getInvalidObjects: () => listed([]),
    toString: (x) => String(plain(x) ?? '[object XFAObject]'),
    valueOf: (x) => plain(x),
    applyXSL: () => null,
    saveXML: () => '',
    loadXML: () => {},
    remerge: () => {},
    recalculate: () => {},
};
// 模板里能写、脚本常改的小部件：没有的时候现做一个。
const MAKES = new Set(
    'value caption border fill edge corner color font para margin ui assist toolTip text format picture bind items validate message occur textEdit keep'.split(' '),
);

const trap = {
    get(x, key) {
        if (key === RAW) return x;
        if (key === Symbol.toPrimitive) return () => plain(x) ?? (holds(x) && !VALUED.has(x.kind) ? '[object XFAObject]' : null);
        if (typeof key === 'symbol') return undefined;
        if (key === 'value' && !VALUED.has(x.kind)) {
            if (x.text !== null && x.text !== undefined) return x.text;
            if (x.kind === 'caption') return view(need(x, 'value'));
            if (!part(x, 'value')) return x.kind === 'node' ? x.text : (x.attrs.value ?? '');
        }
        if (Object.hasOwn(CALLS, key)) return (...a) => CALLS[key](x, ...a);
        const code = x.scripts?.get(key);
        if (code) return code;
        if (Object.hasOwn(READS, key)) return READS[key](x);
        const kid = find(x, key)[0];
        if (kid) return view(kid);
        if (key[0] === '_') {
            const m = manager(x, key.slice(1));
            if (m) return m;
        }
        if (key[0] === '#') return view(part(x, key.slice(1)));
        const own = part(x, key);
        if (own) return view(own);
        if (Object.hasOwn(x.attrs, key)) {
            const v = x.attrs[key];
            return typeof v === 'number' && /^(x|y|w|h|m(in|ax)[HW]|.*Inset|thickness|reserve|size|space.*|marginLeft|marginRight|textIndent|radius)$/.test(key)
                ? `${v}pt`
                : v;
        }
        if (x.more && Object.hasOwn(x.more, key)) return x.more[key];
        if (MAKES.has(key) && x.kind !== 'node') return view(need(x, key));
        return undefined;
    },
    set(x, key, value) {
        if (Object.hasOwn(WRITES, key)) WRITES[key](x, value);
        else if (key === 'value' && !VALUED.has(x.kind)) {
            if (x.text !== null && x.text !== undefined) setText(x, value);
            else if (x.kind === 'text' || NUMBERS_IN.has(x.kind) || x.kind === 'exData') setText(x, value);
            else setAttr(x, 'value', value);
        } else if (find(x, key)[0]) write(find(x, key)[0], value);
        else if (part(x, key) && VALUED.has(x.kind) && key === 'value') write(x, value);
        else if (Object.hasOwn(x.attrs, key) || key === 'presence' || key === 'access') setAttr(x, key, value);
        else (x.more ??= {})[key] = value;
        return true;
    },
    has: () => true,
};

// 脚本周围的东西

const nothing = () => {};
const box = (text, title, icon, buttons = 0) => [1, 1, 4, 4][buttons] ?? 1;
const host = {
    name: 'Acrobat', appType: 'Reader', version: '21.0', variation: 'Reader', platform: 'WIN', language: 'ENU',
    numPages: 1, currentPage: 0, title: '', calculationsEnabled: true, validationsEnabled: true,
    messageBox: box, response: () => null, beep: nothing, setFocus: nothing, getFocus: () => null, gotoURL: nothing,
    openList: nothing, resetData: nothing, print: nothing, importData: nothing, exportData: nothing, pageUp: nothing,
    pageDown: nothing, currentDateTime: () => new Date().toISOString().replace(/[-:]|\..*/g, ''), documentInBatch: () => 0,
    documentCountInBatch: () => 0, close: nothing,
};
const pagesOf = (v) => paging?.at[v?.[RAW]?.id] ?? [paging?.now ?? 0];
const layout = {
    ready: true,
    page: (v) => pagesOf(v)[0] + 1,
    absPage: (v) => pagesOf(v)[0],
    sheet: (v) => pagesOf(v)[0],
    absPageInBatch: (v) => pagesOf(v)[0],
    pageCount: () => paging?.count ?? 1,
    absPageCount: () => paging?.count ?? 1,
    sheetCount: () => paging?.count ?? 1,
    absPageCountInBatch: () => paging?.count ?? 1,
    pageSpan: (v) => pagesOf(v).length,
    absPageSpan: (v) => pagesOf(v).length,
    pageContent: () => listed([]),
    relayout: nothing, relayoutPageArea: nothing,
    h: () => 0, w: () => 0, x: () => 0, y: () => 0,
};
let event = {};
let form;
let tpl;
let data;
const record = () => data.kids[0] ?? data;
const xfa = {
    host, layout,
    get event() {
        return event;
    },
    get form() {
        return view(form);
    },
    get template() {
        return view(tpl);
    },
    get datasets() {
        return view(data.up);
    },
    get data() {
        return view(data);
    },
    get record() {
        return view(record());
    },
    resolveNode: (text) => view(seek(text, form)[0]),
    resolveNodes: (text) => listed(seek(text, form)),
    signature: {}, connectionSet: {}, sourceSet: {}, log: { message: nothing, traceEnabled: () => false },
};
const app = {
    alert: () => 1, response: () => null, beep: nothing, launchURL: nothing, execMenuItem: nothing, setTimeOut: nothing,
    setInterval: nothing, clearTimeOut: nothing, clearInterval: nothing, popUpMenu: () => null, popUpMenuEx: () => null,
    viewerType: 'Reader', viewerVersion: 21, viewerVariation: 'Reader', platform: 'WIN', language: 'ENU', formsVersion: 21,
    activeDocs: [], calculate: true, runtimeHighlight: false,
};
const acrobatDate = (picture, d) =>
    d instanceof Date && !Number.isNaN(+d)
        ? String(picture).replace(/yyyy|yy|mmmm|mmm|mm|m|dddd|ddd|dd|d|HH|H|hh|h|MM|M|ss|s|tt|t|\\./g, (p) => {
              const at = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()));
              if (p[0] === '\\') return p[1];
              if (/^[ymd]/.test(p)) return dated(p.replace(/^d{3,4}$/, (e) => 'E'.repeat(e.length)).toUpperCase(), at, locale, false);
              return dated({ tt: 'A', t: 'A' }[p] ?? p.toUpperCase().replace(/^H+$/, () => p), at, locale, true);
          })
        : '';
const util = {
    printd: (picture, d) => acrobatDate(typeof picture === 'number' ? ['D:yyyymmddHHMMss', 'yyyy.mm.dd HH:MM:ss', 'm/d/yy h:MM:ss tt'][picture] : picture, d),
    printf: (text, ...a) =>
        String(text).replace(/%(?:,\d)?([+ 0#]*)(\d*)(?:\.(\d+))?([dfsx%])/g, (_, f, wide, digits, kind) => {
            if (kind === '%') return '%';
            const v = a.shift();
            let t = kind === 's' ? String(v) : kind === 'x' ? Math.trunc(v).toString(16) : kind === 'd' ? String(Math.trunc(v)) : Number(v).toFixed(digits ?? 6);
            if (f.includes('+') && v >= 0) t = `+${t}`;
            return t.padStart(+wide || 0, f.includes('0') ? '0' : ' ');
        }),
    printx: (picture, text) => lettered(picture, text) ?? String(text),
};
const ROOTS = {
    xfa, app, util,
    console: { println: nothing, show: nothing, hide: nothing, clear: nothing, log: nothing },
    get event() {
        return event;
    },
    $host: host, $layout: layout,
    get $event() {
        return event;
    },
    get $form() {
        return view(form);
    },
    get $data() {
        return view(data);
    },
    get $record() {
        return view(record());
    },
    get $template() {
        return view(tpl);
    },
};
// 语言自己的东西照给，线程的不给。
const PLAIN = new Set(
    ('Object Function Array String Number Boolean Date Math JSON RegExp Error EvalError RangeError ReferenceError SyntaxError TypeError ' +
        'URIError parseInt parseFloat isNaN isFinite NaN Infinity undefined escape unescape encodeURI encodeURIComponent decodeURI ' +
        'decodeURIComponent eval Map Set WeakMap Symbol Promise arguments').split(' '),
);
const loose = Object.create(null);

const known = (name, x) => {
    if (Object.hasOwn(ROOTS, name)) return () => ROOTS[name];
    for (let y = x; y; y = y.up) {
        const code = y.scripts?.get(name);
        if (code) return () => code;
    }
    if (name in loose) return () => loose[name];
    if (name === 'this') return null;
    const self = around(name, x);
    if (self) return () => view(self);
    const hit = scoped(name, x)[0];
    if (hit) return () => view(hit);
    if (name[0] === '_') {
        for (let y = x; y; y = y.up) {
            const m = manager(y, name.slice(1));
            if (m) return () => m;
        }
    }
    return null;
};
const LOCAL = new Set(['calc', 'self']);
const scope = (x) =>
    new Proxy(Object.create(null), {
        has: (_, k) => typeof k === 'string' && !LOCAL.has(k) && (!PLAIN.has(k) || !!known(k, x)),
        get: (_, k) => {
            if (typeof k !== 'string') return undefined;
            const f = known(k, x);
            if (f) return f();
            // 对象自己的属性、方法，不写 `this.` 也能用。
            return Object.hasOwn(CALLS, k) || k === 'rawValue' ? trap.get(x, k) : undefined;
        },
        set: (_, k, v) => {
            const hit = around(k, x) ?? scoped(k, x)[0];
            if (hit && VALUED.has(hit.kind)) write(hit, v);
            else loose[k] = v;
            return true;
        },
    });

// 运行

const compiled = new Map();
const isJs = (s) => /javascript/i.test(s.attrs.contentType ?? '');
const program = (s) => {
    const key = `${isJs(s)}\n${s.text}`;
    if (!compiled.has(key)) {
        const code = isJs(s)
            ? new Function('scope', 'self', `with(scope){return (function(){${s.text}\n}).call(self)}`)
            : new Function('calc', 'self', fcToJs(s.text));
        compiled.set(key, code);
    }
    return compiled.get(key);
};
const run = (x, s) => {
    if (!s?.text?.trim() || s.attrs.runAt === 'server') return undefined;
    ran++;
    try {
        const code = program(s);
        return isJs(s) ? code(scope(x), view(x)) : code(calculator(x), view(x));
    } catch (e) {
        failed.push(`${READS.somExpression(x)}: ${e?.message ?? e}`);
        return undefined;
    }
};
const fire = (x, when, also = {}) => {
    for (const e of x.kids) {
        if (e.kind !== 'event' || !when(e)) continue;
        const before = event;
        event = {
            name: e.attrs.activity, target: view(x), change: '', newText: '', prevText: '', fullText: '', commitKey: 0,
            shift: false, modifier: false, reenter: false, selStart: 0, selEnd: 0, cancelAction: false, ...also,
        };
        run(x, part(e, 'script'));
        event = before;
    }
};
const initial = (e) => e.attrs.activity === 'initialize';
const tree = (x, f) => {
    for (const k of [...x.kids]) if (holds(k)) tree(k, f);
    f(x);
};
const paged = (s) => /\blayout\b/.test(s?.text ?? '');
const reckon = (x) => {
    const s = parts(x, 'calculate', 'script');
    if (!s || (!paging && paged(s))) return;
    const v = run(x, s);
    if (!isJs(s) && v !== undefined && VALUED.has(x.kind)) write(x, v);
};
const libraries = (x) => {
    for (const list of x.kids.filter((k) => k.kind === 'variables')) {
        x.scripts ??= new Map();
        for (const v of list.kids) {
            if (!v.name) continue;
            if (v.kind !== 'script') {
                x.scripts.set(v.name, view(v));
                continue;
            }
            if (!isJs(v)) continue;
            // 里面定义的函数和变量，从外面用“名字.函数”。
            const own = new Set([...v.text.matchAll(/\b(?:function|var|let|const)\s+([\w$]+)/g)].map((m) => m[1]));
            const names = [...own].filter((n) => !/^(eval|arguments)$/.test(n));
            const out = names.map((n) => `get ${n}(){return typeof ${n}==='undefined'?undefined:${n}},set ${n}(v){${n}=v}`);
            ran++;
            try {
                const code = new Function('scope', 'self', `with(scope){return (function(){${v.text}\n;return {${out}}}).call(self)}`);
                x.scripts.set(v.name, code(scope(x), view(x)));
            } catch (e) {
                failed.push(`${v.name}: ${e?.message ?? e}`);
            }
        }
    }
    for (const k of x.kids) if (holds(k)) libraries(k);
};
let started = false;
const wake = (x) => {
    libraries(x);
    tree(x, (y) => fire(y, initial));
    tree(x, reckon);
};
const everything = () => JSON.stringify(items.filter((x) => VALUED.has(x.kind)).map((x) => content(x)?.text ?? ''));

// 改过的值；数据里存着的照存的显示。
const values = () => {
    const out = [];
    tree(form, (x) => {
        if (x.was === undefined || x.kept || (x.up?.kind === 'exclGroup' && x.up.kept)) return;
        const now = content(x)?.text ?? '';
        if (now !== x.was) out.push([x.id, now]);
        x.was = undefined;
    });
    return out;
};
const shown = () => {
    const out = [];
    tree(form, (x) => {
        if (x.kind !== 'field' || boxed(x) || part(part(x, 'ui') ?? x, 'choiceList')) return;
        const t = formatted(x);
        if (t !== null && t !== String(content(x)?.text ?? '')) out.push([x.id, t]);
    });
    return out;
};
const told = () => {
    const out = { ops, values: values(), shown: shown(), failed: [...new Set(failed)], ran };
    ops = [];
    return out;
};
// 存表单时记下的样子（`form` 那一份）：显示不显示、能不能填，还有改过的标题和说明。
const restore = (saved, x) => {
    const count = new Map();
    for (const [kind, attrs, text, kids] of saved[3]) {
        const key = `${kind}\n${attrs.name ?? ''}`;
        const n = count.get(key) ?? 0;
        count.set(key, n + 1);
        if (HOLDS.has(kind)) {
            const to = x.kids.filter((k) => k.kind === kind && k.name === (attrs.name ?? ''))[n];
            if (!to) continue;
            for (const k of ['presence', 'access']) if (attrs[k]) setAttr(to, k, attrs[k]);
            restore([kind, attrs, text, kids], to);
        } else if (kind === 'caption' || (kind === 'value' && x.kind === 'draw') || x.kind === 'caption' || x.kind === 'value') {
            const to = part(x, kind);
            if (!to) continue;
            if (text !== null && to.text !== null && !kids.length) to.up.kind === 'value' && to.up.up.kind === 'draw' ? write(to.up.up, text) : setText(to, text);
            restore([kind, attrs, text, kids], to);
        }
    }
};
// 排好以后才算得出来的：页码之类。
const later = (x) => x.kids.filter((e) => e.kind === 'event' && e.attrs.activity === 'ready' && e.attrs.ref === '$layout');

const open = (job) => {
    locale = job.locale || locale;
    form = grown(job.form, null);
    tpl = grown(job.template, null);
    const sets = new Item('node', { name: 'datasets' }, null, null);
    data = grown(job.data, sets);
    sets.kids.push(data);
    twin(form, tpl);
    const scripted = items.some((x) => x.kind === 'script' && x.text?.trim());
    if (scripted) {
        libraries(form);
        tree(form, (x) => fire(x, initial));
        started = true;
        tree(form, (x) => fire(x, (e) => e.attrs.activity === 'indexChange'));
        const settle = () => {
            for (let i = 0, was = everything(); i < ROUNDS; i++) {
                tree(form, reckon);
                const now = everything();
                if (now === was) break;
                was = now;
            }
        };
        settle();
        tree(form, (x) => fire(x, (e) => e.attrs.activity === 'ready' && e.attrs.ref === '$form'));
        tree(form, (x) => fire(x, (e) => e.attrs.activity === 'docReady'));
        settle();
    }
    if (job.saved) restore(job.saved, form);
    // 这几个的值要等排好才有。
    const waits = [];
    tree(form, (x) => {
        const s = parts(x, 'calculate', 'script');
        if (later(x).some((e) => part(e, 'script')?.text?.trim()) || (s && paged(s))) waits.push(x.id);
    });
    return { ...told(), waits };
};

// `at`：每个编号在第几页（可能好几页）。返回 [页, 编号, 文字, 显示不显示]。
const placed = ({ at, count }) => {
    const out = [];
    ops = [];
    touched.clear();
    paging = { at, count, now: 0 };
    host.numPages = count;
    for (const [id, pages] of Object.entries(at)) {
        const x = items[id];
        for (const p of pages) {
            paging.now = p;
            paging.at = { ...at, [id]: [p] };
            const s = parts(x, 'calculate', 'script');
            if (s && paged(s)) reckon(x);
            for (const e of later(x)) {
                const v = run(x, part(e, 'script'));
                const own = part(e, 'script');
                if (own && !isJs(own) && v !== undefined && v !== null && /\blayout\b/.test(own.text) && !/=/.test(own.text)) write(x, v);
            }
            for (const y of touched) if (!y.kept && y.kind !== 'exclGroup') out.push([p, y.id, formatted(y) ?? content(y)?.text ?? '', null]);
            for (const [what, own, name, value] of ops) if (what === 'attr' && name === 'presence') out.push([p, own, null, value]);
            touched.clear();
            ops = [];
        }
    }
    return { placed: out, failed: [...new Set(failed)] };
};
