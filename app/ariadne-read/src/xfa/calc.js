// FormCalc 运行时要的：运算、内置函数，和按名字找对象。

const EPOCH = Date.UTC(1899, 11, 31);
const valueOf = (v) => {
    if (Array.isArray(v)) return valueOf(v[0]);
    if (v === undefined || v === null) return null;
    if (typeof v === 'boolean') return v ? 1 : 0;
    return typeof v === 'object' ? (v[RAW] ? plain(v[RAW]) : null) : v;
};
const flat = (list) => list.flatMap((v) => (Array.isArray(v) ? flat(v) : [v]));
const num = (v) => {
    const x = valueOf(v);
    return typeof x === 'number' ? x : parseFloat(x) || 0;
};
const str = (v) => {
    const x = valueOf(v);
    return x === null ? '' : String(x);
};
const numbers = (list) => flat(list).map(valueOf).filter((v) => v !== null && v !== '').map(num);
const maths = (f) => (a, b) => (valueOf(a) === null && valueOf(b) === null ? null : f(num(a), num(b)));
const compared = (f) => (a, b) => {
    const [x, y] = [valueOf(a), valueOf(b)];
    if (x === null || y === null) return f(x === y ? 0 : NaN) ? 1 : 0;
    if (typeof x === 'string' && typeof y === 'string') return f(x < y ? -1 : x > y ? 1 : 0) ? 1 : 0;
    return f(num(x) - num(y)) ? 1 : 0;
};
const divided = (a, b) => {
    if (b === 0) throw new Error('division by zero');
    return a / b;
};
const sameDay = (n) => new Date(EPOCH + Math.floor(n) * DAY);
const today = () => {
    const d = new Date();
    return Math.round((Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) - EPOCH) / DAY);
};
const clock = () => {
    const d = new Date();
    return Date.UTC(1900, 0, 1, d.getHours(), d.getMinutes(), d.getSeconds()) - Date.UTC(1900, 0, 1) + 1;
};
const style = (n, table) => table[['medium', 'short', 'medium', 'long', 'full'][num(n)]] ?? table.medium;
const within = (v, lo, hi) => {
    const x = valueOf(v);
    if (typeof x === 'string' && typeof valueOf(lo) === 'string') return x >= str(lo) && x <= str(hi);
    return num(v) >= num(lo) && num(v) <= num(hi);
};
const WORDS = 'Zero One Two Three Four Five Six Seven Eight Nine Ten Eleven Twelve Thirteen Fourteen Fifteen Sixteen Seventeen Eighteen Nineteen'.split(' ');
const TENS = ['', '', 'Twenty', 'Thirty', 'Forty', 'Fifty', 'Sixty', 'Seventy', 'Eighty', 'Ninety'];
const spelt = (n) => {
    if (n < 20) return WORDS[n];
    if (n < 100) return TENS[Math.floor(n / 10)] + (n % 10 ? `-${WORDS[n % 10]}` : '');
    for (const [k, w] of [[1e12, 'Trillion'], [1e9, 'Billion'], [1e6, 'Million'], [1e3, 'Thousand'], [100, 'Hundred']]) {
        if (n >= k) return `${spelt(Math.floor(n / k))} ${w}${n % k ? ` ${spelt(n % k)}` : ''}`;
    }
    return '';
};
const UNITS = { in: 1, cm: 2.54, mm: 25.4, pt: 72, mp: 72000 };
const unit = (v) => /^\s*(-?[\d.]+)\s*(in|cm|mm|pt|mp)?/i.exec(str(v)) ?? [null, '0', 'in'];
const payment = (p, rate, n) => (rate === 0 ? p / n : (p * rate) / (1 - (1 + rate) ** -n));
const interest = (p, rate, pay, first, many) => {
    let [left, paid] = [p, 0];
    for (let i = 1; i < first + many; i++) {
        const own = left * rate;
        if (i >= first) paid += own;
        left -= pay - own;
    }
    return paid;
};

const FUNCTIONS = {
    abs: (a) => Math.abs(num(a)),
    avg: (...a) => (numbers(a).length ? numbers(a).reduce((x, y) => x + y, 0) / numbers(a).length : null),
    ceil: (a) => Math.ceil(num(a)),
    count: (...a) => numbers(a).length,
    floor: (a) => Math.floor(num(a)),
    max: (...a) => (numbers(a).length ? numbers(a).reduce((x, y) => Math.max(x, y)) : null),
    min: (...a) => (numbers(a).length ? numbers(a).reduce((x, y) => Math.min(x, y)) : null),
    mod: (a, b) => num(a) - num(b) * Math.trunc(divided(num(a), num(b))),
    round: (a, n) => {
        const k = 10 ** Math.min(Math.max(num(n), 0), 12);
        const v = num(a);
        return (Math.sign(v) * Math.round(Number((Math.abs(v) * k).toPrecision(15)))) / k;
    },
    sum: (...a) => (numbers(a).length ? numbers(a).reduce((x, y) => x + y, 0) : null),

    date: today,
    date2num: (d, f, l) => {
        const at = undated(str(f) || DATES.medium, str(d), str(l) || locale);
        return at ? Math.round((at - EPOCH) / DAY) : 0;
    },
    num2date: (n, f, l) => (num(n) < 1 ? '' : dated(str(f) || DATES.medium, sameDay(num(n)), str(l) || locale, false)),
    datefmt: (n) => style(n, DATES),
    localdatefmt: (n) => style(n, DATES),
    isodate2num: (d) => (stored(str(d)) ? Math.floor((stored(str(d)) - EPOCH) / DAY) : 0),
    time: clock,
    time2num: (t) => {
        const m = /^(\d{1,2}):(\d\d)(?::(\d\d))?\s*([AP]M)?$/i.exec(str(t).trim());
        if (!m) return 0;
        const h = m[4] ? (+m[1] % 12) + (/p/i.test(m[4]) ? 12 : 0) : +m[1];
        return (h * 3600 + +m[2] * 60 + +(m[3] ?? 0)) * 1000 + 1;
    },
    isotime2num: (t) => (stored(str(t)) ? (stored(str(t)) % DAY) + 1 : 0),
    num2time: (n, f, l) => dated(str(f) || TIMES.medium, new Date(num(n) - 1), str(l) || locale, true),
    num2gmtime: (n, f, l) => dated(str(f) || TIMES.medium, new Date(num(n) - 1), str(l) || locale, true),
    timefmt: (n) => style(n, TIMES),
    localtimefmt: (n) => style(n, TIMES),

    pmt: (p, r, n) => payment(num(p), num(r), num(n)),
    fv: (pay, r, n) => (num(r) === 0 ? num(pay) * num(n) : (num(pay) * ((1 + num(r)) ** num(n) - 1)) / num(r)),
    pv: (pay, r, n) => (num(r) === 0 ? num(pay) * num(n) : (num(pay) * (1 - (1 + num(r)) ** -num(n))) / num(r)),
    npv: (r, ...a) => numbers(a).reduce((t, v, i) => t + v / (1 + num(r)) ** (i + 1), 0),
    cterm: (r, f, p) => Math.log(divided(num(f), num(p))) / Math.log(1 + num(r)),
    term: (pay, r, f) => Math.log(1 + (num(f) / num(pay)) * num(r)) / Math.log(1 + num(r)),
    rate: (f, p, n) => divided(num(f), num(p)) ** (1 / num(n)) - 1,
    ipmt: (p, r, pay, first, many) => interest(num(p), num(r) / 12, num(pay), num(first), num(many)),
    ppmt: (p, r, pay, first, many) => num(pay) * num(many) - interest(num(p), num(r) / 12, num(pay), num(first), num(many)),
    apr: (p, pay, n) => {
        let [lo, hi] = [0, 1];
        for (let i = 0; i < 80; i++) {
            const r = (lo + hi) / 2;
            if (payment(num(p), r, num(n)) > num(pay)) hi = r;
            else lo = r;
        }
        return lo * 12;
    },

    choose: (n, ...a) => valueOf(flat(a)[num(n) - 1]),
    exists: (a) => (flat([a]).some((v) => v !== null && v !== undefined) ? 1 : 0),
    hasvalue: (a) => (str(a).trim() !== '' ? 1 : 0),
    oneof: (a, ...b) => (flat(b).some((v) => str(v) === str(a)) ? 1 : 0),
    within: (a, lo, hi) => (within(a, lo, hi) ? 1 : 0),

    at: (a, b) => str(a).indexOf(str(b)) + 1,
    concat: (...a) => (flat(a).every((v) => valueOf(v) === null) ? null : flat(a).map(str).join('')),
    decode: (a) => decodeURIComponent(str(a)),
    encode: (a) => encodeURIComponent(str(a)),
    format: (...a) => {
        const v = valueOf(a.at(-1));
        return written(a.slice(0, -1).map(str).join('|'), v, locale) ?? '';
    },
    left: (a, n) => str(a).slice(0, Math.max(0, num(n))),
    len: (a) => str(a).length,
    lower: (a) => str(a).toLowerCase(),
    ltrim: (a) => str(a).trimStart(),
    parse: (f, a) => {
        const own = /\{(.*)\}/.exec(str(f))?.[1] ?? str(f);
        const at = /[YDM]/.test(own) ? undated(own, str(a), locale) : null;
        return at ? at.toISOString().slice(0, 10) : str(a).replace(/[^\d.-]/g, '');
    },
    replace: (a, b, c) => str(a).split(str(b)).join(str(c)),
    right: (a, n) => (num(n) > 0 ? str(a).slice(-num(n)) : ''),
    rtrim: (a) => str(a).trimEnd(),
    space: (n) => ' '.repeat(Math.min(Math.max(0, num(n)), 10000)),
    str: (a, wide, digits) => {
        const w = wide === undefined ? 10 : num(wide);
        const t = num(a).toFixed(Math.min(Math.max(0, num(digits)), 20));
        return t.length > w ? '*'.repeat(w) : t.padStart(w);
    },
    stuff: (a, at, n, b) => str(a).slice(0, num(at) - 1) + str(b) + str(a).slice(num(at) - 1 + num(n)),
    substr: (a, at, n) => str(a).substr(Math.max(0, num(at) - 1), Math.max(0, num(n))),
    upper: (a) => str(a).toUpperCase(),
    uuid: () => '00000000000000000000000000000000',
    wordnum: (a, kind) => {
        const [n, cents] = [Math.floor(Math.abs(num(a))), Math.round((Math.abs(num(a)) % 1) * 100)];
        if (num(kind) === 0) return spelt(n);
        const whole = `${spelt(n)} Dollar${n === 1 ? '' : 's'}`;
        return num(kind) === 1 ? whole : `${whole} And ${spelt(cents)} Cent${cents === 1 ? '' : 's'}`;
    },

    unittype: (a) => unit(a)[2] ?? 'in',
    unitvalue: (a, to) => (+unit(a)[1] / UNITS[(unit(a)[2] ?? 'in').toLowerCase()]) * UNITS[(str(to) || unit(a)[2] || 'in').toLowerCase()],
    ref: (a) => a,
};

const giveTo = (v, value) => {
    const to = Array.isArray(v) ? v[0] : v;
    if (to?.[RAW]) write(to[RAW], valueOf(value));
    return valueOf(value);
};
const CALC = {
    val: valueOf,
    num,
    flat,
    yes: (v) => num(v) !== 0,
    add: maths((a, b) => a + b),
    sub: maths((a, b) => a - b),
    mul: maths((a, b) => a * b),
    div: maths(divided),
    minus: (a) => (valueOf(a) === null ? null : -num(a)),
    plus: (a) => (valueOf(a) === null ? null : num(a)),
    not: (a) => (valueOf(a) === null ? null : num(a) ? 0 : 1),
    and: (a, b) => (valueOf(a) === null && valueOf(b) === null ? null : num(a) && num(b) ? 1 : 0),
    or: (a, b) => (valueOf(a) === null && valueOf(b) === null ? null : num(a) || num(b) ? 1 : 0),
    eq: compared((d) => d === 0),
    ne: compared((d) => d !== 0),
    lt: compared((d) => d < 0),
    le: compared((d) => d <= 0),
    gt: compared((d) => d > 0),
    ge: compared((d) => d >= 0),
    put: giveTo,

    head(self, name, at) {
        if (at !== undefined) {
            const hits = seek(`${name}[${at}]`, this.x);
            return at === '*' ? hits.map(view) : view(hits[0]);
        }
        const f = known(name, this.x);
        return f ? f() : null;
    },
    give(self, name, at, value) {
        const to = this.head(self, name, at);
        if (to) return giveTo(to, value);
        if (at === undefined && (Object.hasOwn(WRITES, name) || name === 'presence')) self[name] = valueOf(value);
        return valueOf(value);
    },
    step(v, name, how, at) {
        if (v === null || v === undefined) return null;
        if (Array.isArray(v)) {
            const all = v.map((o) => this.step(o, name, how, at));
            return name === '' ? all : all.flat().filter((o) => o !== null);
        }
        if (!v[RAW]) return v[name] ?? null;
        if (how === '.' && at === undefined && name !== '*') return v[name] ?? null;
        const path = `${how === '..' ? '..' : ''}${how === '.#' ? '#' : ''}${name}[${at ?? (name === '*' ? '*' : 0)}]`;
        const from = v[RAW];
        const s = steps(path)[0];
        const hits = chosen(under(from, s), s.at, this.x, s.name).map(view);
        return at === '*' || name === '*' ? hits : (hits[0] ?? null);
    },
    write(v, name, how, at, value) {
        if (v === null || v === undefined) return valueOf(value);
        if (Array.isArray(v)) {
            for (const o of v) this.write(o, name, how, at, value);
            return valueOf(value);
        }
        const kid = v[RAW] && (how !== '.' || at !== undefined || find(v[RAW], name).length) ? this.step(v, name, how, at) : null;
        if (kid) giveTo(kid, value);
        else v[name] = valueOf(value);
        return valueOf(value);
    },
    call(v, name, args) {
        const on = Array.isArray(v) ? v[0] : v;
        if (on === null || on === undefined) return null;
        if (typeof on[name] !== 'function') throw new TypeError(`${name} is not a function`);
        return on[name](...(on === host ? args.map(valueOf) : args)) ?? null;
    },
    fn(name, args) {
        const low = name.toLowerCase();
        if (low === 'eval') return new Function('calc', 'self', fcToJs(str(args[0])))(this, view(this.x));
        if (low === 'isnull') return valueOf(args[0]) === null ? 1 : 0;
        if (Object.hasOwn(FUNCTIONS, low)) return FUNCTIONS[low](...args);
        // 子表单自己的方法，或者脚本里定义的。
        const own = view(this.x)[name];
        if (typeof own === 'function') return own(...args) ?? null;
        throw new ReferenceError(`${name} is not defined`);
    },
};
const calculator = (x) => Object.assign(Object.create(CALC), { x });
