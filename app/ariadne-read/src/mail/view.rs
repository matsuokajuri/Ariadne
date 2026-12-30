//! 把信、日历和名片写成网页。

use std::fmt::Write;

use super::{Body, Card, Event, Field, File, Folder, Letter, Page, Person};
use crate::office::{web_kind as known, xml::escape};

pub const STYLE: &str = include_str!("mail.css");

fn people(all: &[Person]) -> String {
    let one = |(name, mail): &Person| match (name.as_str(), mail.as_str()) {
        (n, "") => escape(n),
        ("", m) => escape(m),
        (n, m) if n == m => escape(m),
        (n, m) => format!("{} <i>&lt;{}&gt;</i>", escape(n), escape(m)),
    };
    let all: Vec<String> = all.iter().map(one).collect();
    all.join("; ")
}

/// `2023-04-05T10:20` 写成 `2023-04-05 10:20`。
pub fn date(t: &str) -> String {
    t.replacen('T', " ", 1)
}

/// 从什么时候到什么时候；同一天的只写一遍日期，时区也只写一遍。
fn span(e: &Event) -> String {
    let (Some(a), b) = (&e.start, &e.end) else {
        return String::new();
    };
    match b {
        Some(b) if b != a => {
            let same = a.len() > 10 && b.len() > 10 && a.get(..10) == b.get(..10);
            let b = if same { &b[11..] } else { b };
            let zone = a.find(" (").map_or("", |i| &a[i..]);
            let a = a
                .strip_suffix(zone)
                .filter(|_| b.ends_with(zone))
                .unwrap_or(a);
            format!("{} – {}", date(a), date(b))
        }
        _ => date(a),
    }
}

pub fn row(out: &mut String, label: &str, html: &str) {
    if !html.is_empty() {
        let _ = write!(
            out,
            "<div class=\"row\"><b>{}</b><span dir=\"auto\">{html}</span></div>",
            escape(label)
        );
    }
}

/// 一件事的几行，不带标题。
fn event(e: &Event, out: &mut String) {
    row(out, t!("日历", "时间"), &escape(&span(e)));
    let due = e.due.as_deref().map(date).unwrap_or_default();
    row(out, t!("日历", "截止"), &escape(&due));
    row(out, t!("日历", "重复"), &escape(&e.repeat));
    row(out, t!("日历", "地点"), &linked(&e.place));
    row(out, t!("日历", "组织者"), &escape(&e.host));
    row(out, t!("日历", "参与者"), &escape(&e.people.join("; ")));
    row(out, t!("网站"), &linked(&e.address));
}

/// 文字里的网址可以点。
pub fn linked(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    let start = |t: &str| {
        let all = ["https://", "http://", "mailto:"];
        all.iter().filter_map(|p| t.find(p)).min()
    };
    while let Some(i) = start(rest) {
        out.push_str(&escape(&rest[..i]));
        rest = &rest[i..];
        let end = rest
            .find(|c: char| {
                let end = matches!(
                    c,
                    '，' | '。' | '；' | '、' | '）' | '】' | '》' | '”' | '’'
                );
                c.is_whitespace() || end || matches!(c, '<' | '>' | '"' | '\'')
            })
            .unwrap_or(rest.len());
        // 句子末尾的标点不算。
        let mut own = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if own.ends_with(')') && !own.contains('(') {
            own = own.trim_end_matches(')');
        }
        let len = own.len();
        let e = escape(own);
        let _ = write!(out, "<a href=\"{e}\">{e}</a>");
        rest = &rest[len..];
        if len == 0 {
            break;
        }
    }
    out.push_str(&escape(rest));
    out
}

/// 纯文字的正文；`>` 开头的是引用的。
fn text(t: &str) -> String {
    let mut out = String::from("<div class=\"text\" dir=\"auto\">");
    let mut deep = 0usize;
    for line in t.split('\n') {
        let mut body = line;
        let mut depth = 0;
        while let Some(r) = body.strip_prefix('>') {
            depth += 1;
            body = r.strip_prefix(' ').unwrap_or(r);
        }
        let depth = depth.min(20);
        while deep < depth {
            out.push_str("<blockquote>");
            deep += 1;
        }
        while deep > depth {
            out.push_str("</blockquote>");
            deep -= 1;
        }
        out.push_str(&linked(body));
        out.push('\n');
    }
    out.extend(std::iter::repeat_n("</blockquote>", deep));
    out.push_str("</div>");
    out
}

/// 关在自己的一块里：信里的样式管不到它，它的也管不到信。
pub fn apart(html: &str, style: &str) -> String {
    format!(
        "<div style=\"all:initial;display:block\"><template shadowrootmode=\"open\">\
         <style>{style}</style>{html}</template></div>"
    )
}

/// 抬头：主题、谁发给谁、什么时候、有哪些附件。
fn head(l: &Letter, shown: &[bool]) -> String {
    let mut out = String::from("<header>");
    let subject = l.subject.trim();
    let subject = if subject.is_empty() {
        t!("（无主题）")
    } else {
        subject
    };
    let _ = write!(out, "<h1 dir=\"auto\">{}</h1>", escape(subject));
    row(&mut out, t!("发件人"), &people(&l.from));
    row(&mut out, t!("收件人"), &people(&l.to));
    row(&mut out, t!("抄送"), &people(&l.cc));
    row(&mut out, t!("密送"), &people(&l.bcc));
    let when = l.date.map(|d| date(&super::utc(d))).or(l.written.clone());
    row(&mut out, t!("日期"), &escape(&when.unwrap_or_default()));
    let files: String = (l.files.iter().zip(shown))
        .filter(|(f, used)| !**used && !f.name.is_empty())
        .map(|(f, _)| {
            let size = f.size.filter(|_| f.data.is_empty());
            let size = crate::facts::bytes(size.unwrap_or(f.data.len() as u64));
            format!("<u>{} <i>{size}</i></u>", escape(&f.name))
        })
        .collect();
    row(&mut out, t!("附件"), &files);
    out.push_str("</header>");
    for e in &l.events {
        out.push_str("<section>");
        if !e.title.is_empty() && e.title != l.subject {
            let _ = write!(out, "<h2 dir=\"auto\">{}</h2>", escape(&e.title));
        }
        if e.cancelled {
            let _ = write!(out, "<em>{}</em>", escape(t!("已取消")));
        }
        event(e, &mut out);
        // 邀请的说明通常就是信的正文。
        if l.bodies.is_empty() {
            out.push_str(&text(&e.note));
        }
        out.push_str("</section>");
    }
    if let Some(c) = &l.card {
        out.push_str(&card(c, None));
    }
    if l.locked {
        let _ = write!(
            out,
            "<p class=\"note\">{}</p>",
            escape(t!("邮件内容已加密，无法显示"))
        );
    }
    out
}

/// 不分大小写地找 `<body …>` 这样一个标签，给出它后面的位置。
fn past(html: &str, tag: &str) -> Option<usize> {
    let low = html.as_bytes();
    let mut at = 0;
    while let Some(i) = memchr::memchr(b'<', &low[at..]).map(|i| at + i) {
        at = i + 1;
        let end = at + tag.len();
        let same = low
            .get(at..end)
            .is_some_and(|t| t.eq_ignore_ascii_case(tag.as_bytes()));
        if !same || low.get(end).is_some_and(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let mut quote = 0;
        for (n, c) in low[end..].iter().enumerate() {
            match *c {
                b'"' | b'\'' if quote == 0 => quote = *c,
                c if c == quote => quote = 0,
                b'>' if quote == 0 => return Some(end + n + 1),
                _ => {}
            }
        }
        return None;
    }
    None
}

/// 把信里指着自己带的图片的地方（`cid:…`）换成拿得到的网址，记下用了哪些。
fn joined(html: &str, files: &[File], used: &mut [bool]) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = memchr::memmem::find(rest.as_bytes(), b"cid:") {
        out.push_str(&rest[..i]);
        rest = &rest[i + 4..];
        let end = rest
            .find(|c: char| c.is_whitespace() || "\"'<>)&".contains(c))
            .unwrap_or(rest.len());
        let id = crate::site::plain(&rest[..end]).unwrap_or_else(|| rest[..end].to_owned());
        let same = |f: &File| f.id.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(&id));
        match files.iter().position(same) {
            Some(n) => {
                used[n] = true;
                let _ = write!(out, "p{n}");
                rest = &rest[end..];
            }
            None => out.push_str("cid:"),
        }
    }
    out.push_str(rest);
    // 整个网页连图片打包的，图片用原来的网址指。
    for (n, f) in files.iter().enumerate() {
        let Some(place) = f.place.as_deref().filter(|p| !used[n] && p.len() > 3) else {
            continue;
        };
        for q in ['"', '\''] {
            let find = format!("{q}{place}{q}");
            if out.contains(&find) {
                out = out.replace(&find, &format!("{q}p{n}{q}"));
                used[n] = true;
            }
        }
    }
    out
}

/// 不许网页过一会儿自己跳到别处去。
fn still(html: String) -> String {
    let low = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut from = 0;
    for (i, _) in low.match_indices("http-equiv") {
        let after = low[i + 10..].trim_start_matches([' ', '=', '"', '\'', '\n', '\r', '\t']);
        if after.starts_with("refresh") {
            out.push_str(&html[from..i]);
            out.push_str("data-was");
            from = i + 10;
        }
    }
    if from == 0 {
        return html;
    }
    out + &html[from..]
}

/// 没能排出来的。
#[derive(Default)]
struct Left {
    names: Vec<String>,
    locked: bool,
    lost: usize,
}

impl Left {
    fn tell(self, told: &mut Vec<String>) {
        if self.locked {
            told.push(t!("邮件内容已加密，无法显示").to_owned());
        }
        if self.lost > 0 {
            told.push(t!("文档中的部分内容不受支持，未显示").to_owned());
        }
        if !self.names.is_empty() {
            told.push(tf!(
                "包含未显示的附件：{files}",
                files = ariadne_lang::some(&self.names)
            ));
        }
    }
}

/// 一封封信，夹在里面的跟在后面。
pub fn letters(all: Vec<Letter>, told: &mut Vec<String>) -> Vec<Page> {
    let mut left = Left::default();
    let mut out = Vec::new();
    laid(all, 0, &mut out, &mut left);
    left.tell(told);
    out
}

fn laid(all: Vec<Letter>, depth: u32, out: &mut Vec<Page>, left: &mut Left) {
    let mut stack: Vec<(Letter, u32)> = all.into_iter().rev().map(|l| (l, depth)).collect();
    while let Some((mut l, depth)) = stack.pop() {
        left.locked |= l.locked;
        left.lost += l.lost;
        let inside = std::mem::take(&mut l.inside);
        let page = one(l, depth, &mut left.names);
        out.push(page);
        if out.len() + stack.len() + inside.len() > super::MOST * 4 {
            left.lost += inside.len();
            continue;
        }
        stack.extend(inside.into_iter().rev().map(|l| (l, depth + 1)));
    }
}

/// 一份邮箱的目录，一页网页里放多少行。
const ROWS: usize = 1000;
/// 目录里一共列多少封。
const LISTED: usize = 50_000;

/// 整个邮箱：每个文件夹先是目录，再是信。
pub fn mailbox(folders: Vec<Folder>, told: &mut Vec<String>) -> Vec<Page> {
    let all: usize = folders.iter().map(|f| f.list.len()).sum();
    let mut room = LISTED;
    let shown: usize = folders.iter().map(|f| f.letters.len()).sum();
    if all > shown {
        told.push(tf!("仅显示最新的 {n} 项内容，共 {all} 项", n = shown, all));
    }
    let mut left = Left::default();
    let mut out = Vec::new();
    // 自己没有信、下面的文件夹里有的，和下面第一个有信的排在一起。
    let mut above: Vec<(String, u32)> = Vec::new();
    for mut f in folders {
        let name = f.name.trim();
        let name = if name.is_empty() {
            t!("（未命名）")
        } else {
            name
        };
        above.retain(|a| a.1 < f.depth);
        above.push((name.to_owned(), f.depth));
        if f.list.is_empty() {
            continue;
        }
        f.list.sort_by(|a, b| b.when.cmp(&a.when));
        let listed = &f.list[..f.list.len().min(room.max(1))];
        room -= listed.len().min(room);
        for (i, rows) in listed.chunks(ROWS).enumerate() {
            let mut html = String::new();
            if i == 0 {
                let n = f.list.len();
                let _ = write!(
                    html,
                    "<header><h1 dir=\"auto\">{}</h1><i>{}</i></header>",
                    escape(name),
                    escape(&tf!("共 {n} 项", n))
                );
            }
            let _ = write!(
                html,
                "<table><thead><tr><th>{}<th>{}<th>{}</thead>",
                escape(t!("日期")),
                escape(t!("发件人")),
                escape(t!("邮件", "主题"))
            );
            for b in rows {
                let when = b.when.as_deref().map(date).unwrap_or_default();
                let subject = match b.subject.trim() {
                    "" => t!("（无主题）"),
                    s => s,
                };
                let _ = write!(
                    html,
                    "<tr><td>{}<td dir=\"auto\">{}<td dir=\"auto\">{}",
                    escape(&when),
                    escape(&b.who),
                    escape(subject)
                );
            }
            html.push_str("</table>");
            out.push(Page {
                html: whole(&html),
                titles: std::mem::take(&mut above),
                ..Page::default()
            });
        }
        laid(f.letters, f.depth + 1, &mut out, &mut left);
    }
    left.tell(told);
    out
}

fn one(mut l: Letter, depth: u32, names: &mut Vec<String>) -> Page {
    let mut used = vec![false; l.files.len()];
    // 整篇照网页排的只能有一份，别的接在后面。
    let main = l.bodies.iter().position(|b| matches!(b, Body::Html(_)));
    let main = main.map(|i| l.bodies.remove(i)).map(|b| match b {
        Body::Html(h) => still(joined(&h, &l.files, &mut used)),
        Body::Text(t) => text(&t),
    });
    let mut more = String::new();
    for b in &l.bodies {
        match b {
            Body::Text(t) => more.push_str(&apart(&text(t), STYLE)),
            Body::Html(h) => {
                let h = still(joined(h, &l.files, &mut used));
                more.push_str(&apart(&h, ""));
            }
        }
    }
    // 没在正文里用到的图片，接在最后给人看。
    let mut pictures = String::new();
    for (n, f) in l.files.iter().enumerate() {
        let image = f.kind.starts_with("image/")
            || f.kind.is_empty()
            || f.kind == "application/octet-stream";
        if used[n] || !image {
            continue;
        }
        if known(&f.data).is_some() || f.kind.starts_with("image/") && crate::pixels::known(&f.data)
        {
            let _ = write!(
                pictures,
                "<figure><img src=\"p{n}\"><figcaption>{}</figcaption></figure>",
                escape(&f.name)
            );
        } else if !f.name.is_empty() {
            names.push(f.name.clone());
        }
    }
    let rest = |f: &File| {
        !(f.kind.starts_with("image/") || f.kind.is_empty() || f.kind == "application/octet-stream")
    };
    let others = l
        .files
        .iter()
        .enumerate()
        .filter(|(n, f)| !used[*n] && rest(f));
    names.extend(
        others
            .map(|(_, f)| f.name.clone())
            .filter(|n| !n.is_empty()),
    );
    // 只有文字的，都是自己写的网页。
    let plain = main.is_none() && pictures.is_empty();
    if !pictures.is_empty() {
        more.push_str(&apart(&pictures, STYLE));
    }
    let head = apart(&head(&l, &used), STYLE);
    // Word 写的信给纸定了页边和大小，会另起一页。
    let fix = "<style>*{page:auto!important}</style>";
    let html = match main {
        Some(h) => {
            let at = past(&h, "body")
                .or_else(|| past(&h, "/head"))
                .or_else(|| past(&h, "html"));
            let at = at.or_else(|| past(&h, "!doctype")).unwrap_or(0);
            format!("{}{fix}{head}{}{more}", &h[..at], &h[at..])
        }
        None if plain => format!("{head}{more}"),
        None => format!(
            "<!DOCTYPE html><html><head>{fix}</head><body style=\"margin:0\">{head}{more}</body></html>"
        ),
    };
    let subject = l.subject.trim();
    let subject = if subject.is_empty() {
        t!("（无主题）")
    } else {
        subject
    };
    Page {
        html,
        titles: vec![(subject.to_owned(), depth)],
        files: l.files.into_iter().map(|f| f.data).collect(),
        leaf: plain,
    }
}

fn whole(body: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><style>body{{margin:0}}{STYLE}</style></head><body>{body}</body></html>"
    )
}

/// 日历：每件事一块。
pub fn events(title: &str, all: &[Event], each: usize) -> Vec<Page> {
    let page = |(i, part): (usize, &[Event])| {
        let mut out = String::new();
        if i == 0 && !title.is_empty() {
            let _ = write!(
                out,
                "<header><h1 dir=\"auto\">{}</h1></header>",
                escape(title)
            );
        }
        for e in part {
            let name = if e.title.is_empty() {
                t!("（无主题）")
            } else {
                &e.title
            };
            let class = if e.cancelled { " class=\"off\"" } else { "" };
            let _ = write!(
                out,
                "<section{class}><h2 dir=\"auto\">{}</h2>",
                escape(name)
            );
            if e.cancelled {
                let _ = write!(out, "<em>{}</em>", escape(t!("已取消")));
            }
            event(e, &mut out);
            if !e.note.is_empty() {
                out.push_str(&text(&e.note));
            }
            out.push_str("</section>");
        }
        Page {
            html: whole(&out),
            ..Page::default()
        }
    };
    let all = if all.is_empty() {
        vec![&[][..]]
    } else {
        all.chunks(each).collect()
    };
    all.into_iter().enumerate().map(page).collect()
}

fn label(f: Field) -> &'static str {
    match f {
        Field::Nickname => t!("昵称"),
        Field::Company => t!("文档", "单位"),
        Field::Department => t!("部门"),
        Field::Title => t!("职务"),
        Field::Phone => t!("电话"),
        Field::Fax => t!("传真"),
        Field::Mail => t!("电子邮件"),
        Field::Chat => t!("即时通讯"),
        Field::Address => t!("名片", "地址"),
        Field::Web => t!("网站"),
        Field::Birthday => t!("生日"),
        Field::Note => t!("备注"),
    }
}

/// `photo`：照片是第几个文件。
fn card(c: &Card, photo: Option<usize>) -> String {
    let mut out = String::from("<section class=\"card\">");
    if let Some(n) = photo {
        let _ = write!(out, "<img src=\"p{n}\">");
    }
    let name = c.name.trim();
    let _ = write!(out, "<div><h2 dir=\"auto\">{}</h2>", escape(name));
    for (f, t) in &c.fields {
        let t = match f {
            Field::Web | Field::Note => linked(t),
            _ => escape(t),
        };
        row(&mut out, label(*f), &t.replace('\n', "<br>"));
    }
    out.push_str("</div></section>");
    out
}

/// 名片：每个人一块。
pub fn cards(all: &[Card], each: usize) -> Vec<Page> {
    let page = |part: &[Card]| {
        let mut files = Vec::new();
        let mut out = String::new();
        for c in part {
            let photo = c
                .photo
                .clone()
                .filter(|p| known(p).is_some() || crate::pixels::known(p));
            let n = photo.map(|p| {
                files.push(p);
                files.len() - 1
            });
            out.push_str(&card(c, n));
        }
        Page {
            html: whole(&out),
            files,
            ..Page::default()
        }
    };
    all.chunks(each).map(page).collect()
}
