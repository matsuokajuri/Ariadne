//! X 射线粉末衍射：横向是角度，纵向是计数。

use ariadne_lang::t;
use roxmltree::{Document, Node};
use specular_decode::specular_spectra::{Axis, Facts, Plot, Spectra, Technique, Trace};

use super::{PAGES, Read, double, even, facts, int, number, plot, single, singles, size, word};

fn angle() -> Axis {
    Axis::new("2θ", "°", false)
}

fn counts() -> Axis {
    Axis::new("Counts", "", false)
}

/// 几段扫描，各是一页。
fn whole(mut facts: Facts, pages: Vec<Plot>, more: &[(&str, Option<String>)]) -> Read {
    for (label, v) in more {
        facts
            .fields
            .extend(v.clone().map(|v| ((*label).to_owned(), v)));
    }
    Some(Spectra { facts, pages })
}

fn part(n: usize) -> String {
    ariadne_lang::tf!("扫描 {n}", n)
}

fn length(v: Option<f64>) -> Option<String> {
    v.filter(|v| (0.1..10.0).contains(v))
        .map(|v| format!("{} Å", number(v)))
}

fn seconds(v: Option<f64>) -> Option<String> {
    v.filter(|v| *v > 0.0).map(|v| format!("{} s", number(v)))
}

fn both(day: Option<String>, time: Option<String>) -> Option<String> {
    Some(
        format!("{} {}", day?, time.unwrap_or_default())
            .trim()
            .to_owned(),
    )
}

// ---- 布鲁克 / 西门子的 `.raw` ----

pub fn is_raw(b: &[u8]) -> bool {
    b.starts_with(b"RAW1.01") || b.starts_with(b"RAW4.00") || b.starts_with(b"RAW2") || {
        // 最早的没有版本号，看看步数、步长像不像。
        let step = single(b, 12).unwrap_or(0.0);
        let n = int(b, 4).unwrap_or(0);
        b.starts_with(b"RAW ") && (1..1_000_000).contains(&n) && step > 1e-5 && step < 10.0
    }
}

/// 一段：起点、步长、几步、数据在哪儿。
fn scan(b: &[u8], n: usize, at: (f64, f64), steps: usize, from: usize) -> Option<Plot> {
    if !at.0.is_finite() || !at.1.is_finite() || at.1 == 0.0 {
        return None;
    }
    let y = singles(b.get(from..from.checked_add(steps.checked_mul(4)?)?)?);
    let x = even(at.0, at.0 + at.1 * (steps.max(2) - 1) as f64, steps);
    Some(plot(part(n + 1), angle(), counts(), x, y))
}

pub fn raw(b: &[u8]) -> Read {
    match b.get(..4)? {
        b"RAW1" => third(b),
        b"RAW2" => second(b),
        b"RAW4" => fourth(b),
        _ => first(b),
    }
}

fn first(b: &[u8]) -> Read {
    let mut facts = facts("Bruker RAW", Technique::Diffraction);
    facts.version = "1".into();
    facts.title = word(b, 40, 32);
    let more = [
        (t!("波长"), length(single(b, 72))),
        (t!("每步时间"), seconds(single(b, 8))),
    ];
    let mut pages = Vec::new();
    let mut at = 4;
    while pages.len() < PAGES {
        let steps = size(b, at)?;
        let own = (single(b, at + 20)?, single(b, at + 8)?);
        let Some(p) = scan(b, pages.len(), own, steps, at + 152) else {
            break;
        };
        pages.push(p);
        if int(b, at + 148)? == 0 {
            break;
        }
        at += 152 + steps * 4;
        if b.get(at..at + 4) == Some(b"RAW ") {
            at += 4;
        }
    }
    whole(facts, pages, &more)
}

fn second(b: &[u8]) -> Read {
    let short = |at: usize| super::low(b, at).map(u16::from_le_bytes).map(usize::from);
    let mut facts = facts("Bruker RAW", Technique::Diffraction);
    facts.version = "2".into();
    facts.date = word(b, 168, 20);
    let more = [
        (t!("阳极"), word(b, 188, 2)),
        (t!("波长"), length(single(b, 190))),
    ];
    let mut pages = Vec::new();
    let mut at = 256;
    for n in 0..short(4)?.min(PAGES) {
        let (head, steps) = (short(at)?, short(at + 2)?);
        let own = (single(b, at + 16)?, single(b, at + 12)?);
        let Some(p) = scan(b, n, own, steps, at + head) else {
            break;
        };
        pages.push(p);
        at += head + steps * 4;
    }
    whole(facts, pages, &more)
}

fn third(b: &[u8]) -> Read {
    let mut facts = facts("Bruker RAW", Technique::Diffraction);
    facts.version = "1.01".into();
    facts.title = word(b, 326, 60);
    facts.date = both(word(b, 16, 10), word(b, 26, 10));
    let more = [
        (t!("备注"), word(b, 386, 160)),
        (t!("阳极"), word(b, 608, 4)),
        (t!("波长"), length(double(b, 624))),
        (t!("每步时间"), seconds(single(b, 712 + 192))),
    ];
    let mut pages = Vec::new();
    let mut at = 712;
    for n in 0..size(b, 12)?.min(PAGES) {
        let (Some(head), Some(steps)) = (size(b, at), size(b, at + 4)) else {
            break;
        };
        let own = (double(b, at + 16)?, double(b, at + 176)?);
        let from = at + head.max(304) + size(b, at + 256)?;
        let Some(p) = scan(b, n, own, steps, from) else {
            break;
        };
        pages.push(p);
        at = from + steps * 4;
    }
    whole(facts, pages, &more)
}

fn fourth(b: &[u8]) -> Read {
    let mut facts = facts("Bruker RAW", Technique::Diffraction);
    facts.version = "4".into();
    facts.date = both(word(b, 12, 12), word(b, 24, 10));
    let mut at = 61;
    let (mut anode, mut wave, mut time) = (None, None, None);
    // 先是说明，每段写着种类和连头一起多长；0 和 160 是扫描。
    loop {
        let kind = int(b, at)?;
        if kind == 0 || kind == 160 {
            break;
        }
        let len = size(b, at + 4)?;
        if len < 8 {
            return None;
        }
        match kind {
            10 => {
                let (tag, v) = (
                    word(b, at + 12, 24),
                    word(b, at + 36, len.saturating_sub(36)),
                );
                match tag.as_deref() {
                    Some("SAMPLEID" | "SampleID" | "SAMPLE_ID") => facts.title = v,
                    Some(tag) => facts.fields.extend(v.map(|v| (tag.to_owned(), v))),
                    None => {}
                }
            }
            30 => {
                wave = length(double(b, at + 80));
                anode = word(b, at + 116, 4);
            }
            _ => {}
        }
        at += len;
    }
    let mut pages = Vec::new();
    while matches!(int(b, at), Some(0 | 160)) && b.len() > at + 160 && pages.len() < PAGES {
        let steps = size(b, at + 88)?;
        let each = size(b, at + 136)?;
        let from = at + 160 + size(b, at + 140)?;
        time = time.or(single(b, at + 92));
        let end = from.checked_add(steps.checked_mul(each)?)?;
        let own = b.get(from..end)?;
        // 一步除了计数还可以有别的数，计数在前。
        if each >= 4 && each % 4 == 0 {
            let packed: Vec<u8> = own
                .chunks_exact(each)
                .flat_map(|c| &c[..4])
                .copied()
                .collect();
            let range = (double(b, at + 72)?, double(b, at + 80)?);
            let name = word(b, at + 32, 24).unwrap_or_default();
            if let Some(mut p) = scan(&packed, pages.len(), range, steps, 0) {
                // 只有联动扫描的横轴一定是 2θ。
                if !name.to_lowercase().contains("coupled") {
                    p.x = Axis::new(if name.is_empty() { "X" } else { &name }, "°", false);
                }
                pages.push(p);
            }
        }
        at = end;
    }
    let more = [
        (t!("阳极"), anode),
        (t!("波长"), wave),
        (t!("每步时间"), seconds(time)),
    ];
    whole(facts, pages, &more)
}

// ---- XML 写的两种 ----

fn kid<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|k| k.tag_name().name() == name)
}

/// 照 `a/b/c` 一层层往里找。
fn deep<'a, 'i>(n: Node<'a, 'i>, path: &str) -> Option<Node<'a, 'i>> {
    path.split('/').try_fold(n, kid)
}

fn said(n: Node<'_, '_>, path: &str) -> Option<String> {
    let own = deep(n, path)?.text()?.trim();
    (!own.is_empty()).then(|| own.to_owned())
}

fn value(n: Node<'_, '_>, path: &str) -> Option<f64> {
    said(n, path)?.parse().ok()
}

fn list(s: &str, by: impl Fn(char) -> bool) -> Vec<f64> {
    s.split(by).filter_map(|v| v.trim().parse().ok()).collect()
}

/// 帕纳科。
pub fn xrdml(b: &[u8]) -> Read {
    let text = crate::mail::plain_text(b);
    let doc = Document::parse(&text).ok()?;
    let root = doc.root_element();
    let mut facts = facts("XRDML", Technique::Diffraction);
    let sample = root.children().find(|n| n.tag_name().name() == "sample");
    facts.title = sample.and_then(|s| said(s, "name").or_else(|| said(s, "id")));
    let all = |name: &'static str| {
        root.descendants()
            .filter(move |n| n.tag_name().name() == name)
    };
    let wave = all("usedWavelength")
        .next()
        .and_then(|w| value(w, "kAlpha1"));
    let anode = all("anodeMaterial").next().and_then(|a| a.text());
    let mut time = None;
    let mut pages = Vec::new();
    for s in all("scan").take(PAGES) {
        let Some(data) = kid(s, "dataPoints") else {
            continue;
        };
        let y = ["counts", "intensities"].iter().find_map(|k| said(data, k));
        let y = list(&y.unwrap_or_default(), char::is_whitespace);
        if y.is_empty() {
            continue;
        }
        time = time.or(value(data, "commonCountingTime"));
        facts.date = facts.date.or_else(|| said(s, "header/startTimeStamp"));
        // 真的在动的那根轴；有 2θ 就用它。
        let axes = data
            .children()
            .filter(|p| p.tag_name().name() == "positions");
        let mut moved = axes.filter_map(|p| {
            let (a, b) = (value(p, "startPosition"), value(p, "endPosition"));
            let at = match (a, b, said(p, "listPositions")) {
                (_, _, Some(l)) => list(&l, char::is_whitespace),
                (Some(a), Some(b), _) if a != b => even(a, b, y.len()),
                _ => return None,
            };
            let name = p.attribute("axis").unwrap_or("X");
            (at.len() == y.len()).then(|| (name.to_owned(), at))
        });
        let (mut name, mut at) = moved.next()?;
        if name != "2Theta"
            && let Some(own) = moved.find(|m| m.0 == "2Theta")
        {
            (name, at) = own;
        }
        let axis = match &*name {
            "2Theta" => angle(),
            "X" | "Y" | "Z" => Axis::new(name, "mm", false),
            _ => Axis::new(name, "°", false),
        };
        pages.push(plot(part(pages.len() + 1), axis, counts(), at, y));
    }
    let more = [
        (t!("阳极"), anode.map(str::to_owned)),
        (t!("波长"), length(wave)),
        (t!("每步时间"), seconds(time)),
    ];
    whole(facts, pages, &more)
}

/// 布鲁克新的一种：ZIP 里一个个 `RawData….xml`。
pub fn brml(b: &[u8]) -> Read {
    let z = crate::office::xml::Package::open(b.to_vec())?;
    let mut names: Vec<String> = z
        .files()
        .filter(|f| {
            let own = f.rsplit('/').next().unwrap_or(f);
            own.starts_with("RawData") && own.ends_with(".xml")
        })
        .map(str::to_owned)
        .collect();
    // `RawData10` 排在 `RawData2` 后面。
    names.sort_by_key(|n| (n.len(), n.clone()));
    let mut facts = facts("BRML", Technique::Diffraction);
    let mut pages = Vec::new();
    let (mut time, mut wave, mut anode) = (None, None, None);
    for n in names.iter().take(PAGES) {
        let text = String::from_utf8(z.read(n)?).ok()?;
        let doc = Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
        let root = doc.root_element();
        let any = |name: &str| root.descendants().find(|n| n.tag_name().name() == name);
        facts.date = facts.date.or_else(|| said(root, "TimeStampStarted"));
        let given = |name: &str| any(name).and_then(|w| w.attribute("Value")?.parse().ok());
        wave = wave.or(given("WaveLengthAlpha1"));
        let own = any("TubeMaterial").and_then(|a| a.text());
        anode = anode.or(own.map(|a| a.trim().to_owned()));
        let routes = root
            .descendants()
            .filter(|n| n.tag_name().name() == "DataRoute");
        for r in routes {
            let info = kid(r, "ScanInformation");
            let own = info.and_then(|i| value(i, "TimePerStepEffective"));
            if let Some((x, y)) = route(r) {
                time = time.or(own);
                pages.push(plot(part(pages.len() + 1), angle(), counts(), x, y));
            }
        }
    }
    let more = [
        (t!("阳极"), anode.filter(|a| !a.is_empty())),
        (t!("波长"), length(wave)),
        (t!("每步时间"), seconds(time)),
    ];
    whole(facts, pages, &more)
}

/// 一路数据：一步一条的，或者整条一次记下来的。
fn route(r: Node<'_, '_>) -> Option<(Vec<f64>, Vec<f64>)> {
    let rows = r.children().filter(|n| n.tag_name().name() == "Datum");
    let rows: Vec<Vec<f64>> = rows
        .filter_map(|n| Some(list(n.text()?, |c| c == ',')))
        .collect();
    if rows.len() > 1 {
        let y = |i: usize| -> Vec<f64> { rows.iter().filter_map(|r| r.get(i).copied()).collect() };
        let x = y(2);
        // 时间、吸收、2θ、θ、计数；只动一根轴的，计数提前一格。
        let same = |v: &[f64]| v.iter().all(|k| *k == v[0]);
        let own = [y(4), y(3)]
            .into_iter()
            .find(|y| y.len() == x.len() && !same(y));
        return Some((x, own.unwrap_or_else(|| y(4)))).filter(|p| p.0.len() == p.1.len());
    }
    let own = r
        .descendants()
        .find(|n| n.tag_name().name() == "ScaleAxisInfo")?;
    let (a, b, step) = (
        value(own, "Start")?,
        value(own, "Stop")?,
        value(own, "Increment")?,
    );
    let n = ((b - a) / step + 0.5).floor();
    let row = rows.first()?;
    if !(1.0..1e8).contains(&n) || row.len() < 4 {
        return None;
    }
    let y: Vec<f64> = row[3..].iter().copied().take(n as usize + 1).collect();
    let x = (0..y.len()).map(|i| a + step * i as f64).collect();
    Some((x, y))
}

// ---- 两三列数 ----

/// 横坐标、纵坐标，第三列是误差。前面可以有几行说明。
pub fn columns(b: &[u8]) -> Read {
    let text = crate::mail::plain_text(b);
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let mut title = None;
    for l in text.lines() {
        let l = l.trim();
        let row = l.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'));
        let row: Vec<&str> = row.filter(|v| !v.is_empty()).collect();
        let v: Vec<f64> = row.iter().filter_map(|v| v.parse().ok()).collect();
        let good = matches!(v.len(), 2 | 3) && v.len() == row.len();
        if good && v.iter().all(|v| v.is_finite()) {
            x.push(v[0]);
            y.push(v[1]);
        } else if x.is_empty() {
            let own = l.trim_start_matches(['#', '/', '*', '\'', '"', '!', ';', ' ']);
            title = title.or_else(|| (!own.is_empty()).then(|| own.to_owned()));
        } else if !l.is_empty() && !l.starts_with(['#', '!']) {
            // 数据中间夹着别的，不是这种文件。
            return None;
        }
    }
    let up = x.windows(2).all(|w| w[0] < w[1]);
    let down = x.windows(2).all(|w| w[0] > w[1]);
    if x.len() < 10 || !up && !down {
        return None;
    }
    let (low, high) = (x[0].min(x[x.len() - 1]), x[0].max(x[x.len() - 1]));
    // 文件里没有写是什么：几百到几千的是波数，一百八十以内的多半是角度。
    let (axis, kind) = match () {
        () if low >= 0.0 && high <= 180.0 => (angle(), Technique::Diffraction),
        () if low >= 100.0 && high > 1000.0 && down => (super::waves(false), Technique::Infrared),
        () => (Axis::new("X", "", false), Technique::Other),
    };
    let mut facts = facts(t!("数据列"), kind);
    facts.title = title.clone();
    let page = Plot {
        title: title.unwrap_or_default(),
        x: axis,
        y: Axis::new("Intensity", "", false),
        traces: vec![Trace {
            x,
            y,
            ..Trace::default()
        }],
        ..Plot::default()
    };
    whole(facts, vec![page], &[])
}
