// 表单里写的显示格式（picture）：`num{$z,zz9.99}`、`date{MMMM D, YYYY}`、`text{(999) 999-9999}` 之类。

const CURRENCY = {
    US: 'USD', CA: 'CAD', GB: 'GBP', AU: 'AUD', NZ: 'NZD', CN: 'CNY', TW: 'TWD', HK: 'HKD', JP: 'JPY', KR: 'KRW',
    CH: 'CHF', SE: 'SEK', NO: 'NOK', DK: 'DKK', PL: 'PLN', CZ: 'CZK', HU: 'HUF', RU: 'RUB', TR: 'TRY', IN: 'INR',
    BR: 'BRL', MX: 'MXN', ZA: 'ZAR', IL: 'ILS', TH: 'THB', SG: 'SGD',
    DE: 'EUR', FR: 'EUR', IT: 'EUR', ES: 'EUR', NL: 'EUR', BE: 'EUR', AT: 'EUR', PT: 'EUR', FI: 'EUR', IE: 'EUR', GR: 'EUR',
};
const DAY = 86400000;

const tongue = (locale) => {
    const tag = (locale || 'en_US').replace(/_/g, '-');
    try {
        new Intl.Locale(tag);
        return Intl.NumberFormat.supportedLocalesOf(tag).length ? tag : 'en-US';
    } catch {
        return 'en-US';
    }
};
const coin = (locale) => CURRENCY[new Intl.Locale(tongue(locale)).maximize().region] || 'USD';
const marks = (locale) => {
    const of = (o, kind, v) => new Intl.NumberFormat(tongue(locale), o).formatToParts(v).find((p) => p.type === kind)?.value;
    return {
        point: of({ minimumFractionDigits: 1 }, 'decimal', 1.5) || '.',
        group: of({ useGrouping: true }, 'group', 1234567) || ',',
        sign: of({}, 'minusSign', -1) || '-',
        money: of({ style: 'currency', currency: coin(locale), currencyDisplay: 'narrowSymbol' }, 'currency', 1) || '$',
    };
};

// 日期

const two = (n, w = 2) => String(n).padStart(w, '0');
const spoken = (o, locale, d) => new Intl.DateTimeFormat(tongue(locale), { ...o, timeZone: 'UTC' }).format(d);
const DATES = { short: 'M/D/YY', medium: 'MMM D, YYYY', long: 'MMMM D, YYYY', full: 'EEEE, MMMM D, YYYY' };
const TIMES = { short: 'h:MM A', medium: 'h:MM:SS A', long: 'h:MM:SS A Z', full: 'h:MM:SS A Z' };

// 数据里存的写法：`2024-05-01`、`20240501`、`2024-05-01T10:30:00`、`10:30:00`。
const stored = (text) => {
    const s = String(text ?? '').trim();
    const d = /^(\d{4})(?:-?(\d\d)(?:-?(\d\d))?)?(?:T(.*))?$/.exec(s);
    const t = /^T?(\d\d)(?::?(\d\d)(?::?(\d\d)(?:\.(\d+))?)?)?(?:Z|[+-]\d\d(?::?\d\d)?)?$/.exec(d ? d[4] ?? '00' : s);
    if (!t || (!d && !/[:T]/.test(s) && s.length !== 6)) return null;
    const [y, m, day] = d ? [+d[1], +(d[2] ?? 1), +(d[3] ?? 1)] : [1900, 1, 1];
    if (m < 1 || m > 12 || day < 1 || day > 31) return null;
    return new Date(Date.UTC(y, m - 1, day, +t[1], +(t[2] ?? 0), +(t[3] ?? 0), +(t[4] ?? '0').slice(0, 3)));
};

// 拆成一段段：引号里的照抄，同样的字母连着算一个。
const pieces = (picture) => picture.match(/'(?:[^']|'')*'|([A-Za-z])\1*|[^]/g) ?? [];
const quoted = (p) => (p.length > 1 && p[0] === "'" ? p.slice(1, -1).replace(/''/g, "'") : null);

const dated = (picture, d, locale, clock) => {
    const n = [d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()];
    const noon = n[3] % 12;
    const year = Math.floor((Date.UTC(n[0], n[1] - 1, n[2]) - Date.UTC(n[0], 0, 1)) / DAY) + 1;
    const DAYS = {
        D: () => n[2], DD: () => two(n[2]), J: () => year, JJJ: () => two(year, 3),
        M: () => n[1], MM: () => two(n[1]),
        MMM: () => spoken({ month: 'short' }, locale, d), MMMM: () => spoken({ month: 'long' }, locale, d),
        E: () => d.getUTCDay() + 1, e: () => d.getUTCDay() || 7,
        EEE: () => spoken({ weekday: 'short' }, locale, d), EEEE: () => spoken({ weekday: 'long' }, locale, d),
        YY: () => two(n[0] % 100), YYYY: () => two(n[0], 4), G: () => 'AD',
    };
    const HOURS = {
        h: () => noon || 12, hh: () => two(noon || 12), H: () => n[3], HH: () => two(n[3]),
        k: () => noon, kk: () => two(noon), K: () => n[3] || 24, KK: () => two(n[3] || 24),
        M: () => n[4], MM: () => two(n[4]), S: () => n[5], SS: () => two(n[5]),
        FFF: () => two(d.getUTCMilliseconds(), 3), A: () => (n[3] < 12 ? 'AM' : 'PM'), Z: () => 'UTC', z: () => 'Z',
    };
    const words = clock ? HOURS : DAYS;
    return pieces(picture).map((p) => quoted(p) ?? (Object.hasOwn(words, p) ? words[p]() : p)).join('');
};

// 照格式把写好的日期读回来，读不出来是 null。
const undated = (picture, text, locale) => {
    let left = String(text);
    let [y, m, d] = [1900, 1, 1];
    const months = (month) => [...Array(12).keys()].map((i) => spoken({ month }, locale, new Date(Date.UTC(2000, i, 1))));
    for (const p of pieces(picture)) {
        const digits = (most) => {
            const g = new RegExp(`^\\d{1,${most}}`).exec(left);
            if (g) left = left.slice(g[0].length);
            return g ? +g[0] : NaN;
        };
        if (/^D+$/.test(p)) d = digits(2);
        else if (/^M{1,2}$/.test(p)) m = digits(2);
        else if (/^M{3,}$/.test(p)) {
            const list = months(p.length > 3 ? 'long' : 'short');
            const i = list.findIndex((w) => left.toLowerCase().startsWith(w.toLowerCase()));
            if (i < 0) return null;
            left = left.slice(list[i].length);
            m = i + 1;
        } else if (p === 'YYYY') y = digits(4);
        else if (p === 'YY') {
            y = digits(2);
            y += y < 30 ? 2000 : 1900;
        } else if (/^E+$/.test(p)) left = left.replace(/^[^\s,]+/, '');
        else {
            const own = quoted(p) ?? p;
            if (!left.startsWith(own)) return null;
            left = left.slice(own.length);
        }
    }
    const at = Date.UTC(y, m - 1, d);
    return Number.isNaN(at) || left.trim() || new Date(at).getUTCDate() !== d ? null : new Date(at);
};

// 数

const counted = (picture, value, locale) => {
    const v = Number(value);
    if (String(value).trim() === '' || !Number.isFinite(v)) return null;
    const m = marks(locale);
    // 引号里的先换成占位的字，免得当成格式。
    const kept = [];
    const plain = picture.replace(/'((?:[^']|'')*)'/g, (_, t) => {
        kept.push(t.replace(/''/g, "'"));
        return String.fromCharCode(0xe000 + kept.length - 1);
    });
    const percent = plain.includes('%');
    const cut = plain.search(/[.v]/);
    const [whole, rest] = cut < 0 ? [plain, ''] : [plain.slice(0, cut), plain.slice(cut + 1)];
    const places = (rest.match(/[9zZ8]/g) ?? []).length;
    const minus = v < 0;
    const fixed = (Math.abs(v) * (percent ? 100 : 1)).toFixed(Math.min(places, 20));
    const [head, tail = ''] = fixed.split('.');
    let digits = head === '0' ? '' : head;
    const room = (whole.match(/[9zZ]/g) ?? []).length;
    if (digits.length > room && room > 0) return null;
    let signed = false;
    const other = (c) => {
        switch (c) {
            case '$':
                return m.money;
            case '(':
            case ')':
                signed = true;
                return minus ? c : '';
            case 's':
                signed = true;
                return minus ? m.sign : '';
            case 'S':
                signed = true;
                return minus ? m.sign : ' ';
            default:
                return c >= '\ue000' && c < '\uf000' ? kept[c.charCodeAt(0) - 0xe000] : c;
        }
    };
    const words = (t) =>
        t.replace(/CR|DB|cr|db/g, (w) => {
            signed = true;
            return minus ? w.toUpperCase().replace(/./g, (c) => String.fromCharCode(0xf000 + c.charCodeAt(0))) : w[0] < 'a' ? '  ' : '';
        });
    let left = '';
    const front = [...words(whole)];
    const nines = front.map((c) => c === '9');
    for (let i = front.length - 1; i >= 0; i--) {
        const c = front[i];
        if (c === '9' || c === 'z' || c === 'Z') {
            left = (digits.slice(-1) || (c === '9' ? '0' : c === 'Z' ? ' ' : '')) + left;
            digits = digits.slice(0, -1);
        } else if (c === ',') {
            const more = digits || nines.slice(0, i).includes(true);
            left = (more ? m.group : front.includes('Z') ? ' ' : '') + left;
        } else left = other(c) + left;
    }
    let right = '';
    let at = 0;
    for (const c of words(rest)) {
        if ('9zZ8'.includes(c)) {
            const none = !/[1-9]/.test(tail.slice(at));
            const d = tail[at++] ?? '0';
            right += c === '9' || !none ? d : c === 'Z' ? ' ' : '';
        } else right += other(c);
    }
    const point = cut < 0 || plain[cut] === 'v' || !/^\d/.test(right) ? '' : m.point;
    const out = left + point + right;
    return (minus && !signed ? m.sign : '') + out.replace(/[\uf000-\uf0ff]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0xf000));
};

const lettered = (picture, value) => {
    const left = [...String(value)];
    let out = '';
    for (const p of picture.match(/'(?:[^']|'')*'|[^]/g) ?? []) {
        const fits = { A: /\p{L}/u, X: /[^]/, O: /[\p{L}\d]/u, 0: /[\p{L}\d]/u, 9: /\d/ }[p];
        if (!fits) out += quoted(p) ?? p;
        else if (!left.length || !fits.test(left[0])) return null;
        else out += left.shift();
    }
    return left.length ? null : out;
};

const NUMBERS = {
    integer: 'z,zzz,zzz,zzz,zzz,zz9', decimal: 'z,zzz,zzz,zzz,zzz,zz9.zzz',
    currency: '$z,zzz,zzz,zzz,zzz,zz9.99', percent: 'z,zzz,zzz,zzz,zz9%',
};

const alternatives = (picture) => {
    const out = [''];
    let [inside, quote] = [0, false];
    for (const c of picture) {
        if (c === "'") quote = !quote;
        else if (!quote && c === '{') inside++;
        else if (!quote && c === '}') inside--;
        if (c === '|' && !quote && !inside) out.push('');
        else out[out.length - 1] += c;
    }
    return out;
};

// 一种格式里可以接着写几类：`date{…} time{…}`。
const one = (picture, value, locale) => {
    const PART = /(date|time|datetime|num|text|null|zero)(?:\.(\w+))?(?:\((\w+)\))?\{((?:'(?:[^']|'')*'|[^}'])*)\}/g;
    const empty = value === null || value === undefined || value === '';
    let [out, at, any] = ['', 0, false];
    for (const p of picture.matchAll(PART)) {
        any = true;
        out += picture.slice(at, p.index);
        at = p.index + p[0].length;
        const [, kind, style, own, body] = p;
        const where = own || locale;
        let t = null;
        if (kind === 'null') t = empty ? lettered(body, '') ?? body : null;
        else if (empty) return null;
        else if (kind === 'zero') t = Number(value) === 0 ? counted(body, 0, where) ?? body : null;
        else if (kind === 'num') t = counted(body || NUMBERS[style] || NUMBERS.decimal, value, where);
        else if (kind === 'text') t = lettered(body, value);
        else {
            const d = stored(value);
            if (!d) return null;
            if (kind !== 'time') t = dated(body || DATES[style] || DATES.medium, d, where, false);
            if (kind === 'time') t = dated(body || TIMES[style] || TIMES.medium, d, where, true);
        }
        if (t === null) return null;
        out += t;
    }
    if (any) return out + picture.slice(at);
    // 没有写是哪一类的：看值像什么。
    if (empty) return null;
    if (/[YDJ]/.test(picture) && stored(value)) return dated(picture, stored(value), locale, false);
    if (/[HhKkS]/.test(picture) && stored(value)) return dated(picture, stored(value), locale, true);
    if (/[9zZ8]/.test(picture) && !/[AXO0]/.test(picture)) return counted(picture, value, locale) ?? lettered(picture, value);
    return lettered(picture, value);
};

// 照格式写出来；格式套不上时是 null，照原样显示。
const written = (picture, value, locale) => {
    for (const p of alternatives(String(picture))) {
        const t = one(p.trim(), value, locale);
        if (t !== null) return t;
    }
    return null;
};
