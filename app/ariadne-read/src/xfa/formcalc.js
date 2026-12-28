// FormCalc：表单设计软件自己的计算语言。这里把它改写成 JavaScript 再跑，运行时要的东西都在 `calc` 里。

const FC_WORDS = new Set(
    ('if then elseif else endif while do endwhile for upto downto step endfor foreach in func endfunc var break ' +
        'continue return exit or and not eq ne le ge lt gt null this throw end').split(' '),
);

const fcTokens = (text) => {
    const out = [];
    const TOKEN =
        /(\s+|;[^\n\r]*|\/\/[^\n\r]*)|"((?:[^"]|"")*)"|((?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)|([\p{L}_$!][\p{L}\p{N}_$]*)|(\.\.|\.#|\.\*|<=|>=|==|<>|[^])/uy;
    let line = false;
    let space = false;
    for (let m; TOKEN.lastIndex < text.length && (m = TOKEN.exec(text)); ) {
        if (m[1]) {
            line ||= /[\n\r]/.test(m[1]);
            space = true;
            continue;
        }
        const t = { line, space };
        line = false;
        space = false;
        if (m[2] !== undefined) {
            const own = m[2].replace(/""/g, '"').replace(/\\u([\da-fA-F]{4})/g, (_, h) => String.fromCharCode(parseInt(h, 16)));
            Object.assign(t, { is: 'text', v: own });
        } else if (m[3]) Object.assign(t, { is: 'number', v: m[3] });
        else if (m[4]) {
            const low = m[4].toLowerCase();
            Object.assign(t, FC_WORDS.has(low) ? { is: low, v: m[4], word: true } : { is: 'name', v: m[4] });
        } else Object.assign(t, { is: m[5] });
        out.push(t);
    }
    out.push({ is: 'end of script', line: true });
    return out;
};

// 改写成一段函数体：最后一个式子的值就是整段的值。
const fcToJs = (text) => {
    const T = fcTokens(text);
    let at = 0;
    const known = [new Map()];
    let made = 0;
    const is = (...k) => k.includes(T[at].is);
    const wrong = () => {
        throw new SyntaxError(`FormCalc: ${T[at].v ?? T[at].is}`);
    };
    const take = (k) => {
        if (!is(k)) wrong();
        return T[at++];
    };
    const skip = (...k) => is(...k) && !!++at;
    const S = JSON.stringify;
    const own = (name) => known.at(-1).get(name);
    const declare = (name) => {
        if (!own(name)) known.at(-1).set(name, `v${made++}`);
        return own(name);
    };

    const list = (...ends) => {
        let js = '';
        while (!is(...ends, 'end of script')) js += statement();
        return js;
    };
    const scoped = (kind, ...ends) => {
        const js = list(...ends);
        if (kind) take(kind);
        return js;
    };
    const statement = () => {
        if (skip('var')) {
            let js = '';
            do {
                const name = declare(take('name').v);
                js += `${name}=${skip('=') ? expr() : 'null'};r=${name};`;
            } while (skip(','));
            return js;
        }
        if (skip('if')) {
            take('(');
            let js = `if(calc.yes(${expr()})){`;
            take(')');
            take('then');
            js += `${scoped(null, 'elseif', 'else', 'endif')}}`;
            while (skip('elseif')) {
                take('(');
                js += `else if(calc.yes(${expr()})){`;
                take(')');
                take('then');
                js += `${scoped(null, 'elseif', 'else', 'endif')}}`;
            }
            if (skip('else')) js += `else{${scoped(null, 'endif')}}`;
            take('endif');
            return js;
        }
        if (skip('while')) {
            take('(');
            const c = expr();
            take(')');
            take('do');
            return `while(calc.yes(${c})){${scoped('endwhile', 'endwhile')}}`;
        }
        if (skip('foreach')) {
            const name = declare(take('name').v);
            take('in');
            take('(');
            const from = parts(')');
            take('do');
            return `for(${name} of calc.flat([${from}])){${scoped('endfor', 'endfor')}}`;
        }
        if (skip('for')) {
            skip('var');
            const name = declare(take('name').v);
            take('=');
            const from = expr();
            const down = is('downto');
            if (!skip('upto', 'downto')) wrong();
            const to = expr();
            const by = skip('step') ? expr() : '1';
            take('do');
            const n = made++;
            const body = scoped('endfor', 'endfor');
            return (
                `{const e${n}=calc.num(${to}),s${n}=calc.num(${by})||1;` +
                `for(${name}=calc.num(${from});${name}${down ? '>=' : '<='}e${n};${name}${down ? '-=' : '+='}s${n}){${body}}}`
            );
        }
        if (skip('func')) {
            const name = declare(take('name').v);
            take('(');
            known.push(new Map(known[0]));
            const args = [];
            while (!is(')')) {
                args.push(declare(take('name').v));
                skip(',');
            }
            take(')');
            skip('do');
            const before = new Set(known.at(-1).values());
            const body = scoped('endfunc', 'endfunc');
            const inner = [...known.pop().values()].filter((v) => !before.has(v));
            return `${name}=function(${args}){let r=null${inner.map((v) => `,${v}=null`).join('')};${body}return r;};`;
        }
        if (skip('break')) return 'break;';
        if (skip('continue')) return 'continue;';
        if (skip('return', 'exit')) return `return ${T[at].line || is('end of script') ? 'r' : expr()};`;
        return `r=${expr(true)};`;
    };

    const parts = (end) => {
        const out = [];
        while (!is(end)) {
            out.push(raw());
            if (!skip(',')) break;
        }
        take(end);
        return out.join(',');
    };

    // 一层层来：越往下结合得越紧。
    const level = (next, table) => () => {
        let a = next();
        for (let op; (op = table[T[at].is]); ) {
            at++;
            a = `calc.${op}(${a},${next()})`;
        }
        return a;
    };
    const unary = () => {
        if (skip('-')) return `calc.minus(${unary()})`;
        if (skip('+')) return `calc.plus(${unary()})`;
        if (skip('not')) return `calc.not(${unary()})`;
        return primary();
    };
    const times = level(unary, { '*': 'mul', '/': 'div' });
    const sum = level(times, { '+': 'add', '-': 'sub' });
    const order = level(sum, { '<': 'lt', '<=': 'le', '>': 'gt', '>=': 'ge', lt: 'lt', le: 'le', gt: 'gt', ge: 'ge' });
    const equal = level(order, { '==': 'eq', '<>': 'ne', eq: 'eq', ne: 'ne' });
    const both = level(equal, { '&': 'and', and: 'and' });
    const any = level(both, { '|': 'or', or: 'or' });

    // `raw`：指着一个对象时给对象本身（函数要的是它），`expr`：要它的值。
    const raw = () => any();
    const expr = (first) => {
        const from = at;
        const code = raw();
        // 指着一处的，后面跟着等号就是给它写值。
        if (first && is('=') && place.end === at && place.from === from) {
            at++;
            const { set } = place;
            return set(expr());
        }
        return `calc.val(${code})`;
    };
    const place = { from: -1, end: -1, set: null };

    const index = () => {
        if (!is('[') || T[at].line) return '';
        at++;
        let js;
        if (skip('*')) js = "'*'";
        else if (is('+', '-')) {
            const sign = T[at++].is;
            js = `'${sign}'+calc.num(${expr()})`;
        } else js = `calc.num(${expr()})`;
        take(']');
        return js;
    };

    const primary = () => {
        const from = at;
        if (is('number')) return String(Number(T[at++].v));
        if (is('text')) return S(T[at++].v);
        if (skip('null')) return 'null';
        if (skip('(')) {
            const js = expr();
            take(')');
            return `(${js})`;
        }
        if (!is('name', 'this')) wrong();
        const head = T[at++];
        let js;
        let set;
        if (is('(') && !T[at].line) {
            at++;
            const args = parts(')');
            js = own(head.v) ? `${own(head.v)}(${args})` : `calc.fn(${S(head.v)},[${args}])`;
        } else if (own(head.v)) {
            const name = own(head.v);
            js = name;
            set = (v) => `(${name}=${v})`;
        } else if (head.is === 'this' || head.v === '$') {
            js = 'self';
            set = (v) => `calc.put(self,${v})`;
        } else {
            const i = index();
            js = `calc.head(self,${S(head.v)}${i && `,${i}`})`;
            set = (v) => `calc.give(self,${S(head.v)},${i || 'undefined'},${v})`;
        }
        while (is('.', '..', '.#', '.*', '[')) {
            if (is('[')) {
                if (T[at].line) break;
                const i = index();
                js = `calc.step(${js},'','.',${i})`;
                continue;
            }
            const how = T[at++].is;
            if (how === '.*') {
                js = `calc.step(${js},'*','.')`;
                set = null;
                continue;
            }
            // 名字可以和保留字一样。
            if (!T[at].word && !is('name')) wrong();
            const name = T[at++].v;
            if (is('(') && !T[at].line && how === '.') {
                at++;
                js = `calc.call(${js},${S(name)},[${parts(')')}])`;
                set = null;
                continue;
            }
            const i = index();
            const up = js;
            js = `calc.step(${up},${S(name)},'${how}'${i && `,${i}`})`;
            set = (v) => `calc.write(${up},${S(name)},'${how}',${i || 'undefined'},${v})`;
        }
        Object.assign(place, { from, end: set ? at : -1, set });
        return js;
    };

    const body = list();
    const names = [...known[0].values()];
    return `let r=null${names.map((n) => `,${n}=null`).join('')};${body}return r;`;
};
