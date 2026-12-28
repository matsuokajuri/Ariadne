//! WebVTT (`.vtt`, Matroska `S_TEXT/WEBVTT`, MP4 `wvtt`): a `WEBVTT` header, then blocks of
//! an optional identifier, a time line with cue settings, and the cue text. `STYLE` gives
//! colours, bold, italic and underline; `REGION` where its cues go. Of the settings, `line`
//! (top or bottom), `align` and `position` place the cue; `vertical` sets it in columns.

use crate::markup::{Look, Placement, Sheet, Style, Tags};
use crate::{Body, Cue, Error, Flow, Result, TextCue, Track, markup};

/// What the blocks before the cues say.
#[derive(Default)]
struct Head {
    sheet: Sheet,
    regions: Vec<Region>,
}

/// Where a region's bottom (or top) line is, as fractions of the picture.
struct Region {
    id: String,
    /// The numpad place of the anchor within the region.
    align: u8,
    at: (f32, f32),
}

/// `40%,90%` as fractions.
fn percents(v: &str) -> Option<(f32, f32)> {
    let mut v = v.split(',').map(|p| {
        let p: f32 = p.trim().strip_suffix('%')?.parse().ok()?;
        Some((p / 100.0).clamp(0.0, 1.0))
    });
    Some((v.next()??, v.next()??))
}

impl Region {
    /// `id:fred width:40% lines:3 regionanchor:0%,100% viewportanchor:10%,90%`, on one line or
    /// several.
    fn parse(block: &[&str]) -> Region {
        let (mut own, mut there) = ((0.0, 1.0), (0.0, 1.0));
        let mut id = String::new();
        for (k, v) in block
            .iter()
            .flat_map(|l| l.split_whitespace())
            .filter_map(|s| s.split_once([':', '=']))
        {
            match k {
                "id" => id = v.to_owned(),
                "regionanchor" => own = percents(v).unwrap_or(own),
                "viewportanchor" => there = percents(v).unwrap_or(there),
                _ => {}
            }
        }
        let third = |v: f32| {
            if v < 0.34 {
                0u8
            } else {
                1 + u8::from(v > 0.66)
            }
        };
        Region {
            id,
            align: 1 + third(own.0) + 3 * (2 - third(own.1)),
            at: there,
        }
    }
}

/// The `::cue` rules of a `STYLE` block.
fn rules(css: &str, sheet: &mut Sheet) {
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let selectors = &rest[..open];
        let body = &rest[open + 1..];
        let end = body.find('}').unwrap_or(body.len());
        let mut look = Look::default();
        for (k, v) in body[..end].split(';').filter_map(|d| d.split_once(':')) {
            let v = v.trim().trim_end_matches("!important").trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "color" => look.colour = crate::ttml::colour(v).or_else(|| markup::colour(v)),
                "font-weight" => {
                    let heavy = v.parse::<u32>().map_or(v.starts_with("bold"), |n| n >= 600);
                    look.bold = Some(heavy);
                }
                "font-style" => look.italic = Some(v == "italic" || v.starts_with("oblique")),
                "text-decoration" => {
                    look.underline = Some(v.contains("underline"));
                    look.strike = Some(v.contains("line-through"));
                }
                _ => {}
            }
        }
        for s in selectors.split(',') {
            let s = s.trim();
            let Some(of) = s.find("::cue").map(|i| &s[i + 5..]) else {
                continue;
            };
            let of = of.trim_start_matches('(').trim_end_matches(')').trim();
            // `c.yellow` and `.yellow` alike.
            let of = of
                .strip_prefix("c.")
                .map_or(of.to_owned(), |c| format!(".{c}"));
            sheet.0.push((of, look.clone()));
        }
        rest = body.get(end + 1..).unwrap_or("");
    }
}

/// A WebVTT timestamp: `mm:ss.ttt` or `hh:mm:ss.ttt`.
pub(crate) fn time(s: &str) -> Option<i64> {
    crate::srt::time(s)
}

/// Applies cue settings (`line:10% align:start position:20%`) to `cue`.
pub fn apply_settings(cue: &mut TextCue, settings: &str) {
    let flow = settings
        .split_whitespace()
        .find_map(|s| match s.strip_prefix("vertical:")? {
            "rl" => Some(Flow::Leftwards),
            "lr" => Some(Flow::Rightwards),
            _ => None,
        });
    if let Some(flow) = flow {
        cue.flow = flow;
        return columns(cue, settings);
    }
    let mut h = 2u8; // 1 start, 2 centre, 3 end (the numpad column)
    let mut top = false;
    let mut x = None;
    for s in settings.split_whitespace() {
        let Some((k, v)) = s.split_once(':') else {
            continue;
        };
        let v = v.split(',').next().unwrap_or(v);
        match k {
            "line" => {
                if let Some(p) = v.strip_suffix('%') {
                    if let Ok(p) = p.parse::<f32>() {
                        top = p < 50.0;
                        if top && p > 0.0 {
                            cue.margin_v = Some(p / 100.0);
                        } else if !top {
                            cue.margin_v = Some(((100.0 - p) / 100.0).max(0.0));
                        }
                    }
                } else if let Ok(n) = v.parse::<i32>() {
                    // Line numbers: 0 and up count from the top, -1 and down from the bottom.
                    top = n >= 0;
                }
            }
            "align" => {
                h = match v {
                    "start" | "left" => 1,
                    "end" | "right" => 3,
                    _ => 2,
                }
            }
            "position" => {
                if let Some(p) = v.strip_suffix('%')
                    && let Ok(p) = p.parse::<f32>()
                {
                    x = Some((p / 100.0).clamp(0.0, 1.0));
                }
            }
            _ => {}
        }
    }
    cue.align = if top { 6 + h } else { h };
    if let Some(x) = x
        && x != 0.5
    {
        let y = if top { 0.05 } else { 0.95 };
        cue.pos = Some((x, cue.margin_v.map_or(y, |m| if top { m } else { 1.0 - m })));
    }
}

/// How wide a column is, of the picture's width, and how far the outermost ones are from its
/// edges.
const COLUMN: f32 = 0.04;
const EDGE: f32 = 0.05;

/// Cue settings of a cue in columns: `line` counts them (or measures) across the picture,
/// `position` and `align` say where on the way down they are.
fn columns(cue: &mut TextCue, settings: &str) {
    let first_right = cue.flow == Flow::Leftwards;
    // Without a line the cue is at the far side: where later columns go.
    let (mut x, mut right) = (if first_right { EDGE } else { 1.0 - EDGE }, !first_right);
    let (mut row, mut y) = (1u8, None); // rows of the numpad, from below
    for (k, v) in settings
        .split_whitespace()
        .filter_map(|s| s.split_once(':'))
    {
        let v = v.split(',').next().unwrap_or(v);
        let share =
            |v: &str| Some((v.strip_suffix('%')?.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0));
        match k {
            "line" => {
                if let Some(p) = share(v) {
                    (x, right) = (p, p > 0.5);
                } else if let Ok(n) = v.parse::<i32>() {
                    let off = |n: i32| (EDGE + n.clamp(0, 20) as f32 * COLUMN).min(1.0);
                    let near = n >= 0;
                    right = near == first_right;
                    let at = off(if near { n } else { -1 - n });
                    x = if right { 1.0 - at } else { at };
                }
            }
            "align" => {
                row = match v {
                    "start" | "left" => 2,
                    "end" | "right" => 0,
                    _ => 1,
                }
            }
            "position" => y = share(v),
            _ => {}
        }
    }
    let y = y.unwrap_or([1.0 - EDGE, 0.5, EDGE][usize::from(row)]);
    cue.align = 3 * row + if right { 3 } else { 1 };
    cue.pos = Some((x, y));
}

/// Cue text and settings to a cue.
pub fn cue_text(payload: &str, settings: &str) -> TextCue {
    cue(payload, settings, &Head::default())
}

fn cue(payload: &str, settings: &str, head: &Head) -> TextCue {
    let mut base = Style::default();
    head.sheet.apply("", &mut base);
    let mut place = Placement::default();
    let mut c = TextCue {
        lines: markup::parse_into(payload, base, &mut place, Tags::Vtt(&head.sheet)),
        align: place.align.unwrap_or(2),
        pos: place.pos,
        margin_v: None,
        flow: Default::default(),
    };
    apply_settings(&mut c, settings);
    let region = settings
        .split_whitespace()
        .find_map(|s| s.strip_prefix("region:"));
    if let Some(r) = region.and_then(|id| head.regions.iter().find(|r| r.id == id)) {
        (c.align, c.pos) = (r.align, Some(r.at));
    }
    c
}

pub fn parse(text: &str) -> Result<Track> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().peekable();
    match lines.next() {
        Some(l) if l.starts_with("WEBVTT") => {}
        _ => return Err(Error::Malformed("no WEBVTT header".into())),
    }
    let mut head = Head::default();
    let mut cues = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let mut flush = |block: &mut Vec<&str>| {
        let b = std::mem::take(block);
        if b.is_empty() {
            return;
        }
        let first = b[0].trim_start();
        if first.starts_with("NOTE") {
            return;
        }
        if first.starts_with("STYLE") {
            return rules(&b[1..].join("\n"), &mut head.sheet);
        }
        if first.starts_with("REGION") {
            return head.regions.push(Region::parse(&b[1..]));
        }
        let Some(ti) = b.iter().position(|l| l.contains("-->")) else {
            return;
        };
        let Some((a, rest)) = b[ti].split_once("-->") else {
            return;
        };
        let rest = rest.trim_start();
        let (b_time, settings) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let (Some(start), Some(end)) = (time(a), time(b_time)) else {
            return;
        };
        let c = cue(&b[ti + 1..].join("\n"), settings, &head);
        if !c.is_empty() {
            cues.push(Cue {
                start_us: start,
                end_us: end,
                body: Body::Text(c),
            });
        }
    };
    for l in lines {
        if l.trim().is_empty() {
            flush(&mut block);
        } else {
            block.push(l);
        }
    }
    flush(&mut block);
    Ok(Track::new(cues))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_and_settings() {
        let t = parse(
            "WEBVTT - title\n\nNOTE a comment\nmore\n\nSTYLE\n::cue { color: red }\n\n\
             intro\n00:01.000 --> 00:02.000\n<v Ann>Hi</v> <c.yellow>there</c>\n\n\
             01:00:00.000 --> 01:00:01.500 line:0 align:start\nTop &lrm;left\n",
        )
        .unwrap();
        assert_eq!(t.cues.len(), 2);
        let a = t.cues[0].text().unwrap();
        assert_eq!(a.plain_text(), "Hi there");
        assert_eq!(a.lines[0][1].colour, Some([255, 255, 0, 255]));
        assert_eq!(a.align, 2);
        assert_eq!(t.cues[1].start_us, 3_600_000_000);
        let b = t.cues[1].text().unwrap();
        assert_eq!(b.align, 7);
        assert_eq!(b.plain_text(), "Top \u{200e}left");
    }

    #[test]
    fn columns_have_their_places() {
        let place = |s: &str| {
            let c = cue_text("竖排", s);
            (c.flow, c.align, c.pos.unwrap())
        };
        let near = |a: (f32, f32), b: (f32, f32)| {
            assert!(
                (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4,
                "{a:?} {b:?}"
            );
        };
        let (flow, align, at) = place("vertical:rl line:0");
        assert_eq!((flow, align), (Flow::Leftwards, 6));
        near(at, (0.95, 0.5));
        let (_, align, at) = place("vertical:rl align:start");
        assert_eq!(align, 7);
        near(at, (0.05, 0.05));
        let (flow, align, at) = place("vertical:lr line:1 align:end position:80%");
        assert_eq!((flow, align), (Flow::Rightwards, 1));
        near(at, (0.09, 0.8));
        assert_eq!(cue_text("a", "line:0").flow, Flow::Across);
    }

    #[test]
    fn needs_the_header() {
        assert!(parse("00:01.000 --> 00:02.000\nx").is_err());
    }
}
