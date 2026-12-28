//! What a shape looks like without its text, as SVG in points from its left upper corner.

use std::fmt::Write;

use crate::geometry::{self, Path};
use crate::html::Writer;
use crate::shape::{Rgb, Shape, color};
use crate::text::escape;

/// Dashes and gaps in line widths, by their number in the drawing records.
const DASHES: [&[f64]; 11] = [
    &[],
    &[3.0, 1.0],
    &[1.0, 1.0],
    &[3.0, 1.0, 1.0, 1.0],
    &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
    &[1.0, 3.0],
    &[4.0, 3.0],
    &[8.0, 3.0],
    &[4.0, 3.0, 1.0, 3.0],
    &[8.0, 3.0, 1.0, 3.0],
    &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
];

/// A line as the drawing records describe it.
#[derive(PartialEq)]
struct Line {
    width: f64,
    color: String,
    /// 0 single, 1 double, 2 thick and thin, 3 thin and thick, 4 three lines.
    compound: u32,
    style: String,
}

type Stop = (f64, Rgb, f64);

pub(crate) fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Writer {
    /// The drawing, and the place for text inside.
    pub(crate) fn drawing(&mut self, s: &Shape) -> (String, [f64; 4]) {
        let p = &*s.properties;
        let (w, h) = (s.rect[2], s.rect[3]);
        let flip = (s.flip_h, s.flip_v);
        // Points, segments and gradients may be shared by many shapes, and draw nothing.
        let large = [325, 326, 342, 407].map(|id| p.data(id).map_or(0, <[u8]>::len));
        if !self.spend(large.iter().sum()) {
            return (String::new(), [0.0, 0.0, w, h]);
        }
        if matches!(s.kind, 136..=175) {
            return (self.word_art(s), [0.0, 0.0, w, h]);
        }
        let kind = s.crop.filter(|_| s.picture.is_some()).unwrap_or(s.kind);
        let outline = geometry::outline(kind, p, (w, h), flip).unwrap_or_else(|| {
            self.doc.missing.shapes += 1;
            let rect = geometry::outline(1, p, (w, h), flip);
            // Rectangles are always known.
            rect.unwrap_or(geometry::Outline {
                paths: Vec::new(),
                text: [0.0, 0.0, w, h],
                rect: true,
            })
        });
        let mut paths = outline.paths;
        // Lines and connectors.
        let open = matches!(kind, 20 | 32..=40);
        let line = (p.flag(511, 3) != Some(false) && !s.sides)
            .then(|| self.line(s, 448))
            .filter(|l| l.width > 0.0);
        let filled = !open && p.flag(447, 4) != Some(false) && p.get(384) != Some(9);

        let mut o = String::new();
        if filled {
            o.push_str(&self.fill(s, &paths));
        }
        if let Some(n) = s.picture {
            o.push_str(&self.picture(s, n, &paths, outline.rect));
        }
        if let Some(line) = &line {
            if outline.rect && p.flag(511, 6) == Some(true) {
                let half = line.width / 2.0;
                paths = vec![Path {
                    d: frame(half, w - half, h - half),
                    fill: true,
                    line: true,
                }];
            }
            let (defs, ends) = self.ends(s, line, open, &mut paths);
            o.push_str(&defs);
            for path in paths.iter().filter(|p| p.line) {
                o.push_str(&self.stroke(&path.d, line, &ends));
            }
        }
        if s.sides && p.flag(511, 3) != Some(false) {
            o.push_str(&self.sides(s));
        }
        if p.flag(575, 1) == Some(true) && !o.is_empty() {
            o = self.shadow(s, &paths, filled || s.picture.is_some(), line.as_ref()) + &o;
        }
        if p.flag(703, 3) == Some(true) {
            self.doc.missing.effects += 1;
        }
        (o, outline.text)
    }

    fn rgb(&self, s: &Shape, id: u16, default: u32) -> Rgb {
        let fill = s.properties.get(385).unwrap_or(0xFF_FFFF);
        let v = s.properties.get(id).unwrap_or(default);
        color(v, fill, &self.doc.palette)
    }

    fn fill(&mut self, s: &Shape, paths: &[Path]) -> String {
        let p = &*s.properties;
        let front = self.rgb(s, 385, 0xFF_FFFF);
        let (w, h) = (s.rect[2], s.rect[3]);
        let opacity = |id| p.fixed(id).unwrap_or(1.0).clamp(0.0, 1.0);
        let alpha = |name: &str, a: f64| match a {
            0.999.. => String::new(),
            _ => format!(" {name}=\"{a:.3}\""),
        };
        let plain = format!(
            "fill=\"{}\"{}",
            hex(front),
            alpha("fill-opacity", opacity(386))
        );
        let mut defs = String::new();
        let paint = match (p.get(384).unwrap_or(0), s.fill_picture) {
            (kind @ 1..=3, Some(n)) => {
                let back = self.rgb(s, 387, 0xFF_FFFF);
                let made = (kind == 1).then(|| self.pattern(n, front, back));
                let n = made.flatten().unwrap_or(n);
                let pixels = self.doc.pictures.get(n).and_then(|p| p.pixels());
                let (tw, th) = match pixels {
                    Some((x, y)) if kind != 3 => (x * 0.75, y * 0.75),
                    _ => (w, h),
                };
                let id = self.id();
                let _ = write!(
                    defs,
                    "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" width=\"{tw:.3}\" height=\"{th:.3}\"><image href=\"pic:{n}\" width=\"{tw:.3}\" height=\"{th:.3}\" preserveAspectRatio=\"none\"{}/></pattern>",
                    if kind == 1 { " class=\"px\"" } else { "" }
                );
                format!("fill=\"url(#{id})\"{}", alpha("fill-opacity", opacity(386)))
            }
            (4..=8, _) => {
                let (stops, round) = self.stops(s, (opacity(386), opacity(388)));
                let list = |stops: &[Stop]| {
                    stops.iter().fold(String::new(), |mut o, (at, c, a)| {
                        let _ = write!(
                            o,
                            "<stop offset=\"{at:.4}\" stop-color=\"{}\"{}/>",
                            hex(*c),
                            alpha("stop-opacity", *a)
                        );
                        o
                    })
                };
                if round {
                    let e = |i: u16| p.fixed(i).unwrap_or(0.0);
                    let to = [e(397), e(398), e(399), e(400)];
                    if to.iter().all(|v| (0.0..=1.0).contains(v)) {
                        return self.boxed(s, paths, to, &list(&stops));
                    }
                }
                let id = self.id();
                if round {
                    let r = w.hypot(h) / 2.0;
                    let _ = write!(
                        defs,
                        "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"{:.2}\" cy=\"{:.2}\" r=\"{r:.2}\">{}</radialGradient>",
                        w / 2.0,
                        h / 2.0,
                        list(&stops)
                    );
                } else {
                    // The angle counts against the clock from straight down.
                    let angle = (90.0 - p.fixed(395).unwrap_or(0.0)).to_radians();
                    let (dx, dy) = (angle.cos(), angle.sin());
                    let r = ((w * dx).abs() + (h * dy).abs()) / 2.0;
                    let (x, y) = (w / 2.0, h / 2.0);
                    let _ = write!(
                        defs,
                        "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\">{}</linearGradient>",
                        x - dx * r,
                        y - dy * r,
                        x + dx * r,
                        y + dy * r,
                        list(&stops)
                    );
                }
                format!("fill=\"url(#{id})\"")
            }
            _ => plain,
        };
        let mut o = defs;
        for path in paths.iter().filter(|p| p.fill) {
            let _ = write!(o, "<path d=\"{}\" {paint}/>", path.d);
        }
        o
    }

    /// The colours of a gradient, and whether it goes out from a place instead of along a line.
    fn stops(&self, s: &Shape, opacity: (f64, f64)) -> (Vec<Stop>, bool) {
        let p = &*s.properties;
        let fill = p.get(385).unwrap_or(0xFF_FFFF);
        let mut list: Vec<Stop> = Vec::new();
        for c in p
            .data(407)
            .unwrap_or(&[])
            .get(6..)
            .unwrap_or(&[])
            .chunks_exact(8)
        {
            let word = |i| crate::bytes::u32(c, i).unwrap_or(0);
            let at = f64::from(word(4) as i32) / 65536.0;
            list.push((
                at.clamp(0.0, 1.0),
                color(word(0), fill, &self.doc.palette),
                opacity.0,
            ));
        }
        if list.len() < 2 {
            list = vec![
                (0.0, self.rgb(s, 385, 0xFF_FFFF), opacity.0),
                (1.0, self.rgb(s, 387, 0xFF_FFFF), opacity.1),
            ];
        }
        let turned = |list: &[Stop], to: f64| -> Vec<Stop> {
            let back = list.iter().rev();
            back.map(|(at, c, a)| (1.0 - at * to, *c, *a)).collect()
        };
        let round = matches!(p.get(384), Some(5 | 6));
        // The focus is where the gradient ends. At 0 the second colour comes first, and an angle
        // below zero turns it round once more; in the middle, it goes there and back.
        let focus = f64::from(p.int(396).unwrap_or(0).clamp(-100, 100)) / 100.0;
        let angle = p.fixed(395).unwrap_or(0.0);
        if (focus <= 0.0) != (angle < 0.0 && !round) {
            list = turned(&list, 1.0);
        }
        let f = focus.abs();
        if f > 0.01 && f < 0.99 {
            let back = turned(&list, 1.0 - f);
            list.iter_mut().for_each(|s| s.0 *= f);
            list.extend(back);
        }
        (list, round)
    }

    /// A gradient from a box inside out to the edges: a middle and four sides.
    fn boxed(&mut self, s: &Shape, paths: &[Path], to: [f64; 4], stops: &str) -> String {
        let (w, h) = (s.rect[2], s.rect[3]);
        let (l, t, r, b) = (to[0] * w, to[1] * h, to[2] * w, to[3] * h);
        let clip = self.id();
        let mut o = format!("<clipPath id=\"{clip}\">");
        for path in paths.iter().filter(|p| p.fill) {
            let _ = write!(o, "<path d=\"{}\" clip-rule=\"evenodd\"/>", path.d);
        }
        let _ = write!(o, "</clipPath><g clip-path=\"url(#{clip})\" class=\"px\">");
        // From where to where the colours go, and the four corners of the side.
        let sides = [
            ([l, 0.0, 0.0, 0.0], [0.0, 0.0, l, t, l, b, 0.0, h]),
            ([0.0, t, 0.0, 0.0], [0.0, 0.0, l, t, r, t, w, 0.0]),
            ([r, 0.0, w, 0.0], [w, 0.0, r, t, r, b, w, h]),
            ([0.0, b, 0.0, h], [0.0, h, l, b, r, b, w, h]),
        ];
        let mut first = String::new();
        for ([x1, y1, x2, y2], c) in sides {
            if (x1 - x2).abs() + (y1 - y2).abs() < 0.01 {
                continue;
            }
            let id = self.id();
            let _ = write!(
                o,
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\">{stops}</linearGradient><path d=\"M{:.2} {:.2}L{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}Z\" fill=\"url(#{id})\"/>",
                c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]
            );
            first = id;
        }
        if r - l > 0.01 && b - t > 0.01 && !first.is_empty() {
            // The middle has the first colour all over: a gradient that ends before it.
            let id = self.id();
            let _ = write!(
                o,
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{:.2}\" x2=\"{:.2}\">{stops}</linearGradient><path d=\"M{l:.2} {t:.2}H{r:.2}V{b:.2}H{l:.2}Z\" fill=\"url(#{id})\"/>",
                w + 1.0,
                w + 2.0
            );
        }
        o + "</g>"
    }

    fn picture(&mut self, s: &Shape, n: usize, paths: &[Path], rect: bool) -> String {
        let p = &*s.properties;
        let (w, h) = (s.rect[2], s.rect[3]);
        let cut = |id| p.fixed(id).unwrap_or(0.0).clamp(-10.0, 0.99);
        let (t, b, l, r) = (cut(256), cut(257), cut(258), cut(259));
        let (iw, ih) = (w / (1.0 - l - r).max(0.01), h / (1.0 - t - b).max(0.01));
        let mut o = String::new();
        let mut attrs = String::new();
        if s.flip_h || s.flip_v {
            let (sx, x) = if s.flip_h { (-1, w) } else { (1, 0.0) };
            let (sy, y) = if s.flip_v { (-1, h) } else { (1, 0.0) };
            let _ = write!(attrs, " transform=\"matrix({sx} 0 0 {sy} {x:.2} {y:.2})\"");
        }
        // Contrast and brightness.
        let k = p.fixed(264).unwrap_or(1.0).clamp(0.0, 100.0);
        let add = f64::from(p.int(265).unwrap_or(0)) / 65536.0;
        if (k - 1.0).abs() > 0.001 || add.abs() > 0.001 {
            let id = self.id();
            let f = format!(
                "type=\"linear\" slope=\"{k:.3}\" intercept=\"{:.3}\"",
                0.5 - 0.5 * k + add
            );
            let _ = write!(
                o,
                "<filter id=\"{id}\" x=\"0\" y=\"0\" width=\"1\" height=\"1\" color-interpolation-filters=\"sRGB\"><feComponentTransfer><feFuncR {f}/><feFuncG {f}/><feFuncB {f}/></feComponentTransfer></filter>"
            );
            let _ = write!(attrs, " filter=\"url(#{id})\"");
        }
        let image = format!(
            "<image href=\"pic:{n}\" x=\"{:.2}\" y=\"{:.2}\" width=\"{iw:.2}\" height=\"{ih:.2}\" preserveAspectRatio=\"none\"{attrs}/>",
            0.0 - l * iw,
            0.0 - t * ih
        );
        if rect && [t, b, l, r].iter().all(|v| v.abs() < 0.0001) {
            return o + &image;
        }
        let id = self.id();
        let _ = write!(o, "<clipPath id=\"{id}\">");
        for path in paths.iter().filter(|p| p.fill) {
            let _ = write!(o, "<path d=\"{}\" clip-rule=\"evenodd\"/>", path.d);
        }
        let _ = write!(o, "</clipPath><g clip-path=\"url(#{id})\">{image}</g>");
        o
    }

    /// The line whose properties start at `base`.
    fn line(&self, s: &Shape, base: u16) -> Line {
        let p = &*s.properties;
        let width = p.points(base + 11).unwrap_or(0.75).clamp(0.0, 1584.0);
        let color = hex(self.rgb(s, base, 0));
        let mut style = format!("stroke=\"{color}\" stroke-width=\"{width:.2}\" fill=\"none\"");
        if let Some(a) = p.fixed(base + 1).filter(|a| *a < 0.999) {
            let _ = write!(style, " stroke-opacity=\"{:.3}\"", a.max(0.0));
        }
        let dash = p.get(base + 14).unwrap_or(0) as usize;
        if let Some(dash) = DASHES.get(dash).filter(|d| !d.is_empty()) {
            let dash: Vec<String> = dash.iter().map(|d| format!("{:.2}", d * width)).collect();
            let _ = write!(style, " stroke-dasharray=\"{}\"", dash.join(" "));
        }
        match p.get(base + 22) {
            Some(0) => style.push_str(" stroke-linejoin=\"bevel\""),
            Some(2) => style.push_str(" stroke-linejoin=\"round\""),
            _ => {}
        }
        match p.get(base + 23) {
            Some(0) => style.push_str(" stroke-linecap=\"round\""),
            Some(1) => style.push_str(" stroke-linecap=\"square\""),
            _ => {}
        }
        Line {
            width,
            color,
            compound: p.get(base + 13).unwrap_or(0),
            style,
        }
    }

    fn stroke(&mut self, d: &str, line: &Line, extra: &str) -> String {
        if line.compound == 0 || line.width < 1.5 {
            return format!("<path d=\"{d}\" {}{extra}/>", line.style);
        }
        // The gaps between the lines are cut out of a thick one.
        self.doc.missing.effects += u32::from(matches!(line.compound, 2 | 3));
        let w = line.width;
        let (id, big) = (
            self.id(),
            "x=\"-9999\" y=\"-9999\" width=\"30000\" height=\"30000\"",
        );
        let mut o = format!(
            "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" {big}><rect {big} fill=\"#fff\"/>"
        );
        let gaps: &[(f64, &str)] = if line.compound == 4 {
            &[(2.0 / 3.0, "#000"), (1.0 / 3.0, "#fff")]
        } else {
            &[(1.0 / 3.0, "#000")]
        };
        for (k, color) in gaps {
            let k = k * w;
            let _ = write!(
                o,
                "<path d=\"{d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{k:.2}\"/>"
            );
        }
        let _ = write!(
            o,
            "</mask><path d=\"{d}\" {} mask=\"url(#{id})\"{extra}/>",
            line.style
        );
        o
    }

    /// Arrow heads: their definitions, and the attributes that put them on the line. A straight line is made shorter, so
    /// that it does not show beside the tip.
    fn ends(
        &mut self,
        s: &Shape,
        line: &Line,
        open: bool,
        paths: &mut Vec<Path>,
    ) -> (String, String) {
        let p = &*s.properties;
        let (mut defs, mut attrs) = (String::new(), String::new());
        let (w, h) = (s.rect[2], s.rect[3]);
        let length = w.hypot(h).max(0.01);
        let straight = matches!(s.kind, 20 | 32);
        let mut cut = [0.0, 0.0];
        if !open && s.kind != 0 {
            return (defs, attrs);
        }
        for (i, name) in ["start", "end"].into_iter().enumerate() {
            let kind = p.get(464 + i as u16).unwrap_or(0);
            if !(1..=5).contains(&kind) {
                continue;
            }
            let size = |id: u16| {
                let n = p.get(id + 2 * i as u16).unwrap_or(1).min(2) as usize;
                [2.0, 3.0, 5.0][n] * line.width.max(2.0)
            };
            let (across, along) = (size(466), size(467));
            let half = across / 2.0;
            let shape = match kind {
                1 => format!("<path d=\"M0 0L{along:.2} {half:.2} 0 {across:.2}Z\"/>"),
                2 => format!(
                    "<path d=\"M0 0L{along:.2} {half:.2} 0 {across:.2} {:.2} {half:.2}Z\"/>",
                    along * 0.35
                ),
                3 => format!(
                    "<path d=\"M0 {half:.2}L{:.2} 0 {along:.2} {half:.2} {:.2} {across:.2}Z\"/>",
                    along / 2.0,
                    along / 2.0
                ),
                4 => format!(
                    "<ellipse cx=\"{:.2}\" cy=\"{half:.2}\" rx=\"{:.2}\" ry=\"{half:.2}\"/>",
                    along / 2.0,
                    along / 2.0
                ),
                _ => format!(
                    "<path d=\"M0 0L{along:.2} {half:.2} 0 {across:.2}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{:.2}\"/>",
                    line.color, line.width
                ),
            };
            // The middle of a diamond or circle is on the end of the line.
            let mut at = if matches!(kind, 3 | 4) {
                along / 2.0
            } else {
                along
            };
            if straight && matches!(kind, 1 | 2) {
                cut[i] = (along * 0.6).min(length / 2.0);
                at -= cut[i];
            }
            let id = self.id();
            let _ = write!(attrs, " marker-{name}=\"url(#{id})\"");
            let _ = write!(
                defs,
                "<marker id=\"{id}\" markerUnits=\"userSpaceOnUse\" orient=\"auto-start-reverse\" overflow=\"visible\" markerWidth=\"{along:.2}\" markerHeight=\"{across:.2}\" refX=\"{at:.2}\" refY=\"{half:.2}\" fill=\"{}\">{shape}</marker>",
                line.color
            );
        }
        if cut != [0.0, 0.0] {
            let (x, y) = (w / length, h / length);
            let place = |(a, b): (f64, f64)| {
                format!(
                    "{:.2} {:.2}",
                    if s.flip_h { w - a } else { a },
                    if s.flip_v { h - b } else { b }
                )
            };
            let from = place((x * cut[0], y * cut[0]));
            let to = place((w - x * cut[1], h - y * cut[1]));
            *paths = vec![Path {
                d: format!("M{from}L{to}"),
                fill: false,
                line: true,
            }];
        }
        (defs, attrs)
    }

    /// A line of its own on each side, joined at the corners.
    fn sides(&mut self, s: &Shape) -> String {
        let p = &*s.properties;
        let (w, h) = (s.rect[2], s.rect[3]);
        let lines: Vec<Option<Line>> = (0..4)
            .map(|i| {
                let base = 0x540 + 0x40 * i;
                let line = self.line(s, base);
                (p.flag(base + 0x3F, 3) == Some(true) && line.width > 0.0).then_some(line)
            })
            .collect();
        let width = |i: usize| lines[i].as_ref().map_or(0.0, |l| l.width);
        // How much of each line lies inside the frame.
        let inside = if p.flag(511, 6) == Some(true) {
            1.0
        } else {
            0.5
        };
        if let Some(line) = &lines[0]
            && lines.iter().flatten().filter(|l| *l == line).count() == 4
        {
            let at = line.width * (inside - 0.5);
            return self.stroke(&frame(at, w - at, h - at), line, "");
        }
        let middle = |i: usize| width(i) * (inside - 0.5);
        let outer = |i: usize| width(i) * (1.0 - inside);
        let (x0, y0, x1, y1) = (middle(0), middle(1), w - middle(2), h - middle(3));
        let (l, t, r, b) = (-outer(0), -outer(1), w + outer(2), h + outer(3));
        let paths = [
            format!("M{x0:.2} {t:.2}V{b:.2}"),
            format!("M{l:.2} {y0:.2}H{r:.2}"),
            format!("M{x1:.2} {t:.2}V{b:.2}"),
            format!("M{l:.2} {y1:.2}H{r:.2}"),
        ];
        let mut o = String::new();
        for (line, d) in lines.iter().zip(paths) {
            if let Some(line) = line {
                o.push_str(&self.stroke(&d, line, ""));
            }
        }
        o
    }

    fn shadow(&mut self, s: &Shape, paths: &[Path], solid: bool, line: Option<&Line>) -> String {
        let p = &*s.properties;
        let (x, y) = (p.points(517).unwrap_or(2.0), p.points(518).unwrap_or(2.0));
        // Other kinds than a moved copy are drawn like one.
        self.doc.missing.effects += u32::from(p.get(512).unwrap_or(0) != 0);
        let color = hex(self.rgb(s, 513, 0x80_8080));
        let mut o = format!(
            "<g transform=\"translate({x:.2} {y:.2})\" fill=\"{}\" stroke=\"{color}\" stroke-width=\"{:.2}\" opacity=\"{:.3}\">",
            if solid { &color } else { "none" },
            line.map_or(0.0, |l| l.width),
            p.fixed(516).unwrap_or(1.0).clamp(0.0, 1.0)
        );
        for path in paths {
            let _ = write!(o, "<path d=\"{}\"/>", path.d);
        }
        o + "</g>"
    }

    /// Text as a drawing, stretched to its box.
    fn word_art(&mut self, s: &Shape) -> String {
        let p = &*s.properties;
        let Some(text) = p.text(192) else {
            return String::new();
        };
        // Bent, slanted or upright letters are drawn straight.
        self.doc.missing.word_art += u32::from(s.kind != 136);
        let (w, h) = (s.rect[2], s.rect[3]);
        let lines: Vec<&str> = text.split(['\r', '\n', '\u{b}']).take(100).collect();
        let step = h / lines.len() as f64;
        let bold = p.flag(255, 5) == Some(true);
        let italic = p.flag(255, 4) == Some(true);
        let mut o = String::new();
        let fill = if p.flag(447, 4) == Some(false) {
            "none".into()
        } else {
            let whole = [Path {
                d: frame(0.0, w, h),
                fill: true,
                line: false,
            }];
            // Only the paint is wanted, not the box.
            let made = self.fill(s, &whole);
            let at = made.rfind("<path").unwrap_or(0);
            o.push_str(&made[..at]);
            let paint = made[at..].split("fill=\"").nth(1);
            paint
                .and_then(|v| v.split('"').next())
                .unwrap_or("#000")
                .to_owned()
        };
        let line = if p.flag(511, 3) == Some(false) {
            String::new()
        } else {
            let line = self.line(s, 448);
            format!(
                " stroke=\"{}\" stroke-width=\"{:.2}\"",
                line.color, line.width
            )
        };
        let _ = write!(
            o,
            "<g fill=\"{fill}\"{line} font-family=\"{}\" font-size=\"{:.2}\"{}{}>",
            escape(&self.font_family(&p.text(197).unwrap_or_default())),
            step * 0.95,
            if bold { " font-weight=\"bold\"" } else { "" },
            if italic { " font-style=\"italic\"" } else { "" },
        );
        for (i, line) in lines.iter().enumerate() {
            let _ = write!(
                o,
                "<text y=\"{:.2}\" textLength=\"{w:.2}\" lengthAdjust=\"spacingAndGlyphs\">{}</text>",
                step * (i as f64 + 0.8),
                escape(line)
            );
        }
        o + "</g>"
    }
}

/// A rectangle from (`at`, `at`) to (`r`, `b`).
fn frame(at: f64, r: f64, b: f64) -> String {
    format!("M{at:.2} {at:.2}H{r:.2}V{b:.2}H{at:.2}Z")
}
