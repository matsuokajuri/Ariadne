//! 语法库里没有的语言：认出注释、字符串、数字、关键字就够看了，不细究语法。

use std::ops::Range;

/// 一段是什么。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Plain,
    Comment,
    Text,
    Number,
    Word,
    /// `$name`、`@attribute`、`#if`。
    Name,
    /// 函数、标签。
    Call,
}

/// 一种语言的写法。
pub struct Lang {
    ends: &'static [&'static str],
    /// 注释到行尾。
    line: &'static [&'static str],
    /// 成对的注释。
    block: &'static [(&'static str, &'static str)],
    /// 跨行的字符串。
    long: &'static [(&'static str, &'static str)],
    quotes: &'static str,
    /// 字符串里的转义；VB 之类靠写两遍，空格就是没有。
    escape: char,
    /// 名字前面的记号。
    marks: &'static str,
    words: &'static str,
    /// 关键字不分大小写。
    loose: bool,
}

const C: Lang = Lang {
    ends: &[],
    line: &["//"],
    block: &[("/*", "*/")],
    long: &[],
    quotes: "\"'",
    escape: '\\',
    marks: "#@",
    words: "",
    loose: false,
};

const ALL: &[Lang] = &[
    Lang {
        ends: &["ps1", "psm1", "psd1"],
        line: &["#"],
        block: &[("<#", "#>")],
        long: &[("@\"", "\"@"), ("@'", "'@")],
        escape: '`',
        marks: "$",
        words: "begin break catch class continue data define do dynamicparam else elseif end enum exit \
                filter finally for foreach from function hidden if in inlinescript parallel param process \
                return sequence static switch throw trap try until using var while workflow \
                -eq -ne -gt -ge -lt -le -like -notlike -match -notmatch -contains -notcontains -in -notin \
                -replace -split -join -and -or -xor -not -is -isnot -as -f -band -bor -bxor -bnot -ceq -cne \
                -cmatch -creplace -clike -ieq -imatch",
        loose: true,
        ..C
    },
    Lang {
        ends: &["vb", "vbs", "bas", "frm", "vba", "ctl", "dsr"],
        line: &["'"],
        block: &[],
        quotes: "\"",
        escape: ' ',
        marks: "#",
        words: "addhandler addressof alias and andalso as async await boolean byref byte byval call case catch \
                cbool cbyte cdate cdbl cint class clng const continue cstr ctype date decimal declare default \
                delegate dim directcast do double each else elseif empty end endif enum erase error event exit \
                explicit false finally for friend function get gettype global gosub goto handles if implements \
                imports in inherits integer interface is isnot let lib like long loop me mod module mustinherit \
                mustoverride mybase myclass namespace new next not nothing null object of on operator option \
                optional or orelse overloads overridable overrides paramarray partial preserve private property \
                protected public raiseevent readonly redim rem removehandler resume return select set shadows \
                shared short single static step stop string structure sub synclock then throw to true try \
                trycast type typeof until using variant wend when while with withevents writeonly xor yield",
        loose: true,
        ..C
    },
    Lang {
        ends: &[
            "hlsl", "hlsli", "fx", "fxh", "cginc", "usf", "ush", "shader", "compute",
        ],
        words: "asm bool bool2 bool3 bool4 break buffer byteaddressbuffer case cbuffer CBUFFER_END \
                CBUFFER_START class column_major const continue default discard do double else extern false \
                float float2 float3 float4 float2x2 float3x3 float4x4 for groupshared half half2 half3 half4 \
                if in inline inout int int2 int3 int4 interface matrix namespace nointerpolation out packoffset \
                pass Pass precise register return row_major RWBuffer RWStructuredBuffer RWTexture2D \
                RWTexture3D sampler sampler2D samplerCUBE SamplerComparisonState SamplerState Shader static \
                struct StructuredBuffer SubShader switch tbuffer technique Texture2D Texture2DArray Texture3D \
                TextureCube true typedef uint uint2 uint3 uint4 uniform vector void volatile while Properties \
                Tags fixed fixed2 fixed3 fixed4 numthreads unroll loop branch flatten",
        ..C
    },
    Lang {
        ends: &["wgsl"],
        words: "alias array atomic bool break case const const_assert continue continuing default diagnostic \
                discard else enable f16 f32 false fn for function i32 if let loop mat2x2 mat3x3 mat4x4 \
                mat2x2f mat3x3f mat4x4f override private ptr read read_write requires return sampler storage \
                struct switch texture_2d texture_storage_2d true u32 uniform var vec2 vec3 vec4 vec2f vec3f \
                vec4f vec2u vec3u vec2i vec3i while workgroup write",
        ..C
    },
    Lang {
        ends: &["metal"],
        words: "auto bool break case char class const constant constexpr continue default device do else enum \
                extern false float float2 float3 float4 float2x2 float3x3 float4x4 for fragment half half2 half3 \
                half4 if inline int int2 int3 int4 kernel namespace return sampler short sizeof static struct \
                switch template texture2d thread threadgroup true typedef typename uint uint2 uint3 uint4 union \
                unsigned using vertex void while",
        ..C
    },
    Lang {
        ends: &["ada", "adb", "ads", "gpr"],
        line: &["--"],
        block: &[],
        quotes: "\"",
        escape: ' ',
        marks: "",
        words: "abort abs abstract accept access aliased all and array at begin body boolean case constant \
                declare delay delta digits do else elsif end entry exception exit false float for function \
                generic goto if in integer interface is limited loop mod natural new not null of or others out \
                overriding package positive pragma private procedure protected raise range record rem renames \
                requeue return reverse select separate some string subtype synchronized tagged task terminate \
                then true type until use when while with xor",
        loose: true,
        ..C
    },
    Lang {
        ends: &["ahk", "ah2"],
        line: &[";"],
        escape: '`',
        marks: "#%",
        words: "and as break case catch class continue contains critical default do else exit exitapp extends \
                false finally for get global gosub goto hotkey if ifwinactive ifwinexist in inputbox is local \
                loop msgbox new not or parse persistent return run runwait send sendinput set settimer sleep \
                static super switch this throw tooltip traytip true try until while winactivate winclose \
                winwait",
        loose: true,
        ..C
    },
    Lang {
        ends: &["au3"],
        line: &[";"],
        block: &[("#cs", "#ce"), ("#comments-start", "#comments-end")],
        escape: ' ',
        marks: "$#@",
        words: "and byref case const continuecase continueloop default dim do else elseif endfunc endif \
                endselect endswitch endwith enum exit exitloop false for func global if in local next not null \
                or redim return select static step switch then to true until volatile wend while with",
        loose: true,
        ..C
    },
    Lang {
        ends: &["prisma"],
        block: &[],
        words: "autoincrement BigInt Boolean Bytes cuid datasource DateTime dbgenerated Decimal enum env false \
                Float generator Int Json model now String true type uuid view",
        ..C
    },
    Lang {
        ends: &["pug", "jade"],
        block: &[],
        marks: "#.",
        words: "append block case default doctype each else extends for if in include mixin prepend unless when \
                while var const let",
        ..C
    },
    Lang {
        ends: &["sed"],
        line: &["#"],
        block: &[],
        quotes: "",
        marks: "",
        ..C
    },
    Lang {
        ends: &["hx", "hxsl"],
        words: "abstract break case cast catch class continue default do dynamic else enum extends extern false \
                final for from function if implements import in inline interface is macro new null operator \
                overload override package private public return static super switch this throw to true try \
                typedef untyped using var while Void Int Float Bool String Array Map Dynamic Null",
        ..C
    },
    Lang {
        ends: &["wat", "wast"],
        line: &[";;"],
        block: &[("(;", ";)")],
        quotes: "\"",
        marks: "$",
        words: "anyref block br br_if br_table call call_indirect catch data declare drop elem else end export \
                extern externref f32 f64 func funcref global i32 i64 if import item local loop memory module \
                mut nop offset param ref result return select start table tag then throw try type unreachable \
                v128",
        ..C
    },
    Lang {
        ends: &[
            "gdshader", "sol", "move", "cairo", "vala", "vapi", "nut", "jsl", "apex", "ush", "uc",
            "chpl",
        ],
        words: "abstract address anonymous as assembly assert auto bool break bytes case catch class const \
                constant constructor contract continue default delegate delete do double else emit enum error \
                event external extends false fallback final float for foreach from fun function has if immutable \
                implements import in indexed inline int int256 interface internal is let library long mapping \
                memory modifier module move mut namespace new null override owned package payable pragma \
                private protected public pure receive ref require return returns revert static storage string \
                struct super switch this throw true try typeof uint uint256 uint8 uniform unowned unsafe use \
                using var varying vec2 vec3 vec4 view virtual void weak while",
        ..C
    },
];

/// 按扩展名找。
pub fn by_ext(ext: &str) -> Option<&'static Lang> {
    ALL.iter().find(|l| l.ends.contains(&ext))
}

/// 上一行留下来的：正在哪种跨行的注释（字符串）里，等着哪个收尾。
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct State(Option<(bool, &'static str)>);

/// 一行分成几段，连起来正好是整行。
pub fn split(s: &str, l: &Lang, state: &mut State) -> Vec<(Range<usize>, Part)> {
    let mut out: Vec<(Range<usize>, Part)> = Vec::new();
    let mut put = |r: Range<usize>, p: Part| match out.last_mut() {
        _ if r.is_empty() => {}
        Some(last) if last.1 == p && last.0.end == r.start => last.0.end = r.end,
        _ => out.push((r, p)),
    };
    let mut i = 0;
    // 找 `end`，找不到就到行尾；返回停在哪里、找到没有。
    let until = |from: usize, end: &str| match find(&s[from..], end) {
        Some(n) => (from + n + end.len(), true),
        None => (s.len(), false),
    };
    if let Some((comment, end)) = state.0 {
        let (to, done) = until(0, end);
        put(0..to, if comment { Part::Comment } else { Part::Text });
        if done {
            state.0 = None;
        }
        i = to;
    }
    while let Some(c) = s[i..].chars().next() {
        let rest = &s[i..];
        let paired = |all: &[(&'static str, &'static str)]| {
            all.iter().find(|(a, _)| starts(rest, a)).copied()
        };
        if let Some((a, b)) = paired(l.block) {
            let (to, done) = until(i + a.len(), b);
            put(i..to, Part::Comment);
            state.0 = (!done).then_some((true, b));
            i = to;
        } else if let Some((a, b)) =
            paired(l.long).filter(|(a, _)| rest.trim_end().len() == a.len())
        {
            put(i..s.len(), Part::Text);
            state.0 = Some((false, b));
            i = s.len();
            let _ = a;
        } else if l.line.iter().any(|m| starts(rest, m)) || l.loose && remark(s, i, l) {
            put(i..s.len(), Part::Comment);
            i = s.len();
        } else if l.quotes.contains(c) {
            let to = i + quoted(rest, c, l.escape);
            put(i..to, Part::Text);
            i = to;
        } else if c.is_ascii_digit() {
            let n = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'));
            let to = i + n.unwrap_or(rest.len());
            put(i..to, Part::Number);
            i = to;
        } else if l.marks.contains(c) {
            let n = rest[c.len_utf8()..]
                .find(|c: char| !(letter(c) || c == ':' || c == '-' && l.ends[0] == "pug"));
            let to = n.map_or(s.len(), |n| i + c.len_utf8() + n);
            let bare = to == i + c.len_utf8();
            put(i..to, if bare { Part::Plain } else { Part::Name });
            i = to;
        } else if letter(c) || c == '-' && l.words.contains(" -") {
            let from = c.len_utf8();
            let n = rest[from..].find(|c: char| !letter(c));
            let mut to = n.map_or(s.len(), |n| i + from + n);
            let word = &s[i..to];
            let part = if known(l, word) {
                Part::Word
            } else if l.words.contains(" -") && s[to..].starts_with('-') {
                // `Get-ChildItem`
                let n = s[to + 1..].find(|c: char| !letter(c));
                to = n.map_or(s.len(), |n| to + 1 + n);
                Part::Call
            } else if s[to..].trim_start().starts_with('(') {
                Part::Call
            } else {
                Part::Plain
            };
            put(i..to, part);
            i = to;
        } else {
            put(i..i + c.len_utf8(), Part::Plain);
            i += c.len_utf8();
        }
    }
    out
}

fn letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn starts(s: &str, head: &str) -> bool {
    s.get(..head.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(head))
}

fn find(s: &str, what: &str) -> Option<usize> {
    (0..=s.len().checked_sub(what.len())?).find(|&i| s.is_char_boundary(i) && starts(&s[i..], what))
}

fn known(l: &Lang, word: &str) -> bool {
    l.words.split_whitespace().any(|w| {
        if l.loose {
            w.eq_ignore_ascii_case(word)
        } else {
            w == word
        }
    })
}

/// VB 的 `Rem`。
fn remark(s: &str, i: usize, l: &Lang) -> bool {
    l.line == ["'"]
        && starts(&s[i..], "rem")
        && !s[i + 3..].starts_with(letter)
        && !s[..i].ends_with(letter)
}

/// 引号起头的一串有多长；没有收尾的到行尾为止。
fn quoted(s: &str, quote: char, escape: char) -> usize {
    let mut it = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = it.next() {
        if c == escape && escape != ' ' {
            it.next();
        } else if c == quote && (escape != ' ' || it.next_if(|n| n.1 == quote).is_none()) {
            return i + c.len_utf8();
        }
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(ext: &str, lines: &[&str]) -> Vec<Vec<(String, Part)>> {
        let l = by_ext(ext).unwrap();
        let mut state = State::default();
        let one = |s: &&str| {
            let all = split(s, l, &mut state);
            let whole: String = all.iter().map(|p| &s[p.0.clone()]).collect();
            assert_eq!(whole, **s);
            let kept = all.into_iter().filter(|p| p.1 != Part::Plain);
            kept.map(|(r, p)| (s[r].to_owned(), p)).collect()
        };
        lines.iter().map(one).collect()
    }

    fn is(got: &[(String, Part)], want: &[(&str, Part)]) {
        let got: Vec<_> = got.iter().map(|(s, p)| (&**s, *p)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn powershell() {
        let p = parts(
            "ps1",
            &[
                "<# 说明",
                "还是说明 #> Function Get-Thing { # 尾巴",
                "  if ($a.Count -gt 10) { Write-Host \"x`\"y $z\" }",
                "$t = @\"",
                "  文字 # 不是注释",
                "\"@ ; return",
            ],
        );
        is(&p[0], &[("<# 说明", Part::Comment)]);
        is(
            &p[1],
            &[
                ("还是说明 #>", Part::Comment),
                ("Function", Part::Word),
                ("Get-Thing", Part::Call),
                ("# 尾巴", Part::Comment),
            ],
        );
        is(
            &p[2],
            &[
                ("if", Part::Word),
                ("$a", Part::Name),
                ("-gt", Part::Word),
                ("10", Part::Number),
                ("Write-Host", Part::Call),
                ("\"x`\"y $z\"", Part::Text),
            ],
        );
        is(&p[4], &[("  文字 # 不是注释", Part::Text)]);
        is(&p[5], &[("\"@", Part::Text), ("return", Part::Word)]);
    }

    #[test]
    fn others() {
        let p = parts(
            "vb",
            &[
                "Dim s As String = \"a\"\"b\" ' 注",
                "REM 整行",
                "remember = 1",
            ],
        );
        is(
            &p[0],
            &[
                ("Dim", Part::Word),
                ("As", Part::Word),
                ("String", Part::Word),
                ("\"a\"\"b\"", Part::Text),
                ("' 注", Part::Comment),
            ],
        );
        is(&p[1], &[("REM 整行", Part::Comment)]);
        is(&p[2], &[("1", Part::Number)]);
        let p = parts("wat", &["(func $f (; x ;) (param i32)) ;; 注"]);
        is(
            &p[0],
            &[
                ("func", Part::Word),
                ("$f", Part::Name),
                ("(; x ;)", Part::Comment),
                ("param", Part::Word),
                ("i32", Part::Word),
                (";; 注", Part::Comment),
            ],
        );
        let p = parts("hlsl", &["float4 main() : SV_Target { return 1.0f; }"]);
        assert_eq!(p[0][0], ("float4".into(), Part::Word));
        assert_eq!(p[0][1], ("main".into(), Part::Call));
        assert_eq!(p[0][3], ("1.0f".into(), Part::Number));
        for l in ALL {
            // 什么都不会停不下来，也不会在字中间断开。
            for s in ["", "é“”中$", "\"未完", "/*", "@", "#", "-", "$é-中("] {
                split(s, l, &mut State::default());
            }
        }
    }
}
