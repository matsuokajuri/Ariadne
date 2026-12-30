//! Results of circuit simulations, the `.raw` files LTspice, ngspice and other SPICE
//! programs write: a header of lines (`Plotname:`, `Flags:`, `Variables:` …), then the values
//! as text or in binary.
//!
//! A page shows every voltage, one every current, then each has a page of its own. Results
//! over frequency are complex: their size is drawn in decibels, their phase on a page of its
//! own. The values are read from the file when a page is asked for.

use std::sync::Arc;

use specular_spectra::{Axis, Error, Facts, Plot, SpectraFile, Trace, warn};

/// The file's bytes, shared.
pub type Data = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Points drawn of one trace at most; more are reduced to the lowest and highest of each
/// stretch.
const MOST: usize = 200_000;
/// Traces on a page at most.
const TRACES: usize = 24;
/// Variables read at most.
const VARIABLES: usize = 100_000;
const HEADER: usize = 8 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Store {
    /// The first of each point in 8 bytes, the others in 4.
    Mixed,
    Doubles,
    /// Two doubles each.
    Pairs,
    /// Read from the text: one or two numbers each.
    Text,
}

#[derive(Clone, Debug)]
struct Variable {
    name: String,
    kind: String,
}

/// One analysis.
#[derive(Clone, Debug)]
struct Section {
    title: String,
    variables: Vec<Variable>,
    points: usize,
    store: Store,
    complex: bool,
    /// All the values of a variable together, instead of all of a point.
    columns: bool,
    /// Where its values start.
    at: usize,
    text: Vec<f64>,
    /// Where each step of a stepped analysis starts, and the end.
    steps: Vec<usize>,
    log: bool,
}

/// A page: which analysis, which variables, and whether it is the phase.
#[derive(Clone, Debug)]
struct Page {
    section: usize,
    name: String,
    variables: Vec<usize>,
    phase: bool,
}

pub struct Raw {
    data: Data,
    facts: Facts,
    sections: Vec<Section>,
    pages: Vec<Page>,
}

/// Whether the text is UTF-16 (every second byte zero).
fn is_wide(b: &[u8]) -> bool {
    matches!(b, [_, 0, _, 0, ..])
}

fn narrow(b: &[u8]) -> Vec<u8> {
    let b = if is_wide(b) {
        let units: Vec<u16> = (b.as_chunks::<2>().0.iter())
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units).into_bytes();
    } else {
        b
    };
    b.to_vec()
}

pub fn sniff(head: &[u8]) -> bool {
    let own = narrow(&head[..head.len().min(4096)]);
    let lower = own.to_ascii_lowercase();
    let has = |s: &[u8]| lower.windows(s.len()).any(|w| w == s);
    lower.starts_with(b"title:") && has(b"plotname:") && has(b"flags:")
}

/// The next line and what follows it.
fn line(b: &[u8], wide: bool) -> Option<(String, usize)> {
    if b.is_empty() {
        return None;
    }
    let (end, next) = if wide {
        let units = b.as_chunks::<2>().0;
        let n = units.iter().position(|c| *c == [b'\n', 0]);
        n.map_or((b.len(), b.len()), |n| (n * 2, n * 2 + 2))
    } else {
        let n = b.iter().position(|c| *c == b'\n');
        n.map_or((b.len(), b.len()), |n| (n, n + 1))
    };
    let own = if wide {
        let units: Vec<u16> = (b[..end].as_chunks::<2>().0.iter())
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        match std::str::from_utf8(&b[..end]) {
            Ok(s) => s.to_owned(),
            Err(_) => b[..end].iter().map(|c| char::from(*c)).collect(),
        }
    };
    Some((own.trim_end_matches('\r').to_owned(), next))
}

pub fn open(data: Data) -> Result<Raw, Error> {
    let bytes = (*data).as_ref();
    if !sniff(bytes) {
        return Err(Error::NotThisFormat);
    }
    let wide = is_wide(bytes);
    let mut facts = Facts {
        format: "SPICE raw".into(),
        ..Facts::default()
    };
    let mut sections: Vec<Section> = Vec::new();
    let mut at = 0;
    while at < bytes.len() && sections.len() < 1000 {
        let Some((s, next)) = section(bytes, at, wide, &mut facts)? else {
            break;
        };
        at = next;
        sections.push(s);
    }
    if sections.is_empty() {
        return Err(Error::Malformed("no analysis in the file".into()));
    }
    facts.spectra = sections.iter().map(|s| s.variables.len() as u64 - 1).sum();
    facts.points = sections[0].points as u64;
    let mut raw = Raw {
        data,
        facts,
        sections,
        pages: Vec::new(),
    };
    raw.finish();
    Ok(raw)
}

/// The section at `start` and where the next begins.
fn section(
    bytes: &[u8],
    start: usize,
    wide: bool,
    facts: &mut Facts,
) -> Result<Option<(Section, usize)>, Error> {
    let mut at = start;
    let mut s = Section {
        title: String::new(),
        variables: Vec::new(),
        points: 0,
        store: Store::Doubles,
        complex: false,
        columns: false,
        at: 0,
        text: Vec::new(),
        steps: Vec::new(),
        log: false,
    };
    let (mut count, mut flags, mut lt) = (0usize, String::new(), wide);
    loop {
        let rest = &bytes[at..];
        if at - start > HEADER {
            return Err(Error::TooLarge);
        }
        let Some((l, next)) = line(rest, wide) else {
            // Nothing after the last analysis but empty lines.
            return Ok(None);
        };
        at += next;
        let Some((key, value)) = l.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "title" if facts.title.is_none() && !value.is_empty() => {
                facts.title = Some(value.to_owned());
            }
            "date" if facts.date.is_none() => facts.date = Some(value.to_owned()),
            "plotname" => value.clone_into(&mut s.title),
            "flags" => flags = value.to_ascii_lowercase(),
            "no. variables" => count = value.parse().unwrap_or(0),
            "no. points" => {
                let own = value.split_whitespace().next().unwrap_or_default();
                s.points = own.parse().unwrap_or(0);
            }
            "command" => {
                lt |= value.contains("LTspice") || value.contains("Linear Technology");
                facts.instrument = Some(value.to_owned());
            }
            "variables" => {
                if count == 0 || count > VARIABLES {
                    return Err(Error::Malformed(format!("{count} variables")));
                }
                while s.variables.len() < count {
                    let Some((l, next)) = line(&bytes[at..], wide) else {
                        return Err(Error::Truncated("the list of variables".into()));
                    };
                    at += next;
                    // Its number, name and kind; the first may stand on the same line.
                    let mut w = l.split_whitespace();
                    let (Some(_), Some(name)) = (w.next(), w.next()) else {
                        continue;
                    };
                    s.variables.push(Variable {
                        name: name.to_owned(),
                        kind: w.next().unwrap_or_default().to_ascii_lowercase(),
                    });
                }
            }
            "binary" | "values" if s.variables.is_empty() || s.points == 0 => {
                return Err(Error::Malformed("values without variables".into()));
            }
            "binary" => {
                s.at = at;
                break;
            }
            "values" => {
                s.store = Store::Text;
                break;
            }
            _ => {}
        }
    }
    let has = |w: &str| flags.split_whitespace().any(|f| f == w);
    s.complex = has("complex");
    s.columns = has("fastaccess");
    s.log = has("log");
    let n = s.variables.len();
    if s.store == Store::Text {
        at = text(bytes, at, wide, &mut s, facts);
    } else {
        let left = bytes.len() - at;
        let mixed = 8 + 4 * (n - 1);
        s.store = match () {
            () if s.complex => Store::Pairs,
            () if has("double") => Store::Doubles,
            () if lt => Store::Mixed,
            // Others keep everything in doubles, unless there is not room for that.
            () if left >= s.points.saturating_mul(8 * n) => Store::Doubles,
            () if left == s.points.saturating_mul(mixed) => Store::Mixed,
            () => Store::Doubles,
        };
        let size = match s.store {
            Store::Pairs => 16 * n,
            Store::Mixed => mixed,
            _ => 8 * n,
        };
        if left / size < s.points {
            warn(&mut facts.warnings, "the file is truncated");
            if s.columns {
                return Err(Error::Truncated("the values".into()));
            }
            s.points = left / size;
        }
        at += s.points * size;
        // A line end may follow.
        while bytes.get(at).is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            at += 1;
        }
    }
    if s.points == 0 {
        return Err(Error::Truncated("the values".into()));
    }
    s.steps = steps(bytes, &s, has("stepped"));
    s.log = logarithmic(bytes, &s);
    Ok(Some((s, at)))
}

/// Reads values written as text; the number of a point stands before its first value.
fn text(bytes: &[u8], from: usize, wide: bool, s: &mut Section, facts: &mut Facts) -> usize {
    let each = if s.complex { 2 } else { 1 };
    let n = s.variables.len();
    let want = s.points.saturating_mul(n * each);
    let mut at = from;
    let mut i = 0;
    while s.text.len() < want {
        let Some((l, next)) = line(&bytes[at..], wide) else {
            break;
        };
        let mut words = l.split_whitespace();
        // The next analysis.
        if l.trim_start().to_ascii_lowercase().starts_with("title:") {
            break;
        }
        at += next;
        if l.trim().is_empty() {
            continue;
        }
        if i % n == 0 {
            words.next();
        }
        for w in words {
            let mut parts = w.split(',').map(|v| v.parse::<f64>().unwrap_or(f64::NAN));
            s.text.push(parts.next().unwrap_or(f64::NAN));
            if s.complex {
                s.text.push(parts.next().unwrap_or(0.0));
            }
            i += 1;
        }
    }
    if s.text.len() < want {
        warn(&mut facts.warnings, "the file is truncated");
        s.points = s.text.len() / (n * each);
    }
    at
}

impl Section {
    /// Value of variable `v` at point `p`, and its imaginary part.
    fn value(&self, bytes: &[u8], v: usize, p: usize) -> (f64, f64) {
        let n = self.variables.len();
        let double = |at: usize| {
            let b = bytes.get(at..at + 8).and_then(|b| b.try_into().ok());
            b.map_or(f64::NAN, f64::from_le_bytes)
        };
        match self.store {
            Store::Text if self.complex => {
                let i = (p * n + v) * 2;
                (self.text[i], self.text[i + 1])
            }
            Store::Text => (self.text[p * n + v], 0.0),
            Store::Pairs => {
                let i = if self.columns {
                    v * self.points + p
                } else {
                    p * n + v
                };
                let at = self.at + i * 16;
                (double(at), double(at + 8))
            }
            Store::Doubles => {
                let i = if self.columns {
                    v * self.points + p
                } else {
                    p * n + v
                };
                (double(self.at + i * 8), 0.0)
            }
            Store::Mixed => {
                let at = match (self.columns, v) {
                    (true, 0) => return (double(self.at + p * 8), 0.0),
                    (true, v) => self.at + self.points * (8 + 4 * (v - 1)) + p * 4,
                    (false, 0) => {
                        return (double(self.at + p * (8 + 4 * (n - 1))), 0.0);
                    }
                    (false, v) => self.at + p * (8 + 4 * (n - 1)) + 8 + 4 * (v - 1),
                };
                let b = bytes.get(at..at + 4).and_then(|b| b.try_into().ok());
                (
                    b.map_or(f64::NAN, |b| f64::from(f32::from_le_bytes(b))),
                    0.0,
                )
            }
        }
    }

    /// Where point `p` is along x.
    fn along(&self, bytes: &[u8], p: usize) -> f64 {
        let x = self.value(bytes, 0, p).0;
        // LTspice marks points left out by its compression with a minus.
        if self.variables[0].kind == "time" {
            x.abs()
        } else {
            x
        }
    }
}

/// Each step of a stepped analysis runs over the same x again.
fn steps(bytes: &[u8], s: &Section, stepped: bool) -> Vec<usize> {
    let mut out = vec![0];
    if stepped && s.points > 2 {
        let first = s.along(bytes, 0);
        let up = s.along(bytes, 1) >= first;
        let mut last = first;
        for p in 1..s.points {
            let x = s.along(bytes, p);
            if (up && x < last) || (!up && x > last) {
                out.push(p);
            }
            last = x;
        }
    }
    out.push(s.points);
    out
}

/// Whether x is a frequency swept by decades: said by the file, or seen from its points.
fn logarithmic(bytes: &[u8], s: &Section) -> bool {
    let end = s.steps[1] - 1;
    let of = |p| s.along(bytes, p);
    s.variables[0].kind == "frequency"
        && (s.log || crate::by_decades(of(0), of(end / 2), of(end)))
        && of(0) > 0.0
}

/// The unit of a kind of variable, and its axis' name.
fn kind(v: &Variable) -> (&'static str, &'static str) {
    match v.kind.as_str() {
        "voltage" => ("Voltage", "V"),
        k if k.contains("current") => ("Current", "A"),
        "power" => ("Power", "W"),
        "time" => ("Time", "s"),
        "frequency" => ("Frequency", "Hz"),
        "temperature" | "temp" | "temp-sweep" => ("Temperature", "°C"),
        "phase" => ("Phase", "°"),
        "decibel" => ("Magnitude", "dB"),
        _ => ("", ""),
    }
}

impl Raw {
    /// The only point of each analysis that has one, as names, units and values: such a file
    /// is a list of numbers, not a plot.
    pub fn points(&self) -> Option<Vec<(String, &'static str, f64)>> {
        let own = self.sections.iter().all(|s| s.points == 1 && !s.complex);
        let bytes = (*self.data).as_ref();
        own.then(|| {
            let all = self.sections.iter();
            all.flat_map(|s| {
                (s.variables.iter().enumerate())
                    .map(|(i, v)| (v.name.clone(), kind(v).1, s.value(bytes, i, 0).0))
            })
            .collect()
        })
    }

    fn finish(&mut self) {
        let several = self.sections.len() > 1;
        for (i, s) in self.sections.iter().enumerate() {
            let named = |n: &str| match several {
                true => format!("{} · {n}", s.title),
                false => n.to_owned(),
            };
            let mut groups: Vec<(&'static str, Vec<usize>)> = Vec::new();
            for (n, v) in s.variables.iter().enumerate().skip(1) {
                let name = kind(v).0;
                match groups.iter_mut().find(|g| g.0 == name) {
                    Some(g) => g.1.push(n),
                    None => groups.push((name, vec![n])),
                }
            }
            let phases: &[bool] = if s.complex { &[false, true] } else { &[false] };
            let shown = TRACES / (s.steps.len() - 1).clamp(1, TRACES);
            for (name, all) in &groups {
                if all.len() < 2 || shown < 2 {
                    continue;
                }
                for &phase in phases {
                    let own = if name.is_empty() { "All" } else { name };
                    self.pages.push(Page {
                        section: i,
                        name: named(&with_phase(own, phase)),
                        variables: all.iter().copied().take(shown).collect(),
                        phase,
                    });
                }
            }
            for (n, v) in s.variables.iter().enumerate().skip(1) {
                for &phase in phases {
                    self.pages.push(Page {
                        section: i,
                        name: named(&with_phase(&v.name, phase)),
                        variables: vec![n],
                        phase,
                    });
                }
            }
        }
    }
}

fn with_phase(name: &str, phase: bool) -> String {
    match phase {
        true => format!("{name} (phase)"),
        false => name.to_owned(),
    }
}

impl SpectraFile for Raw {
    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_name(&self, page: usize) -> String {
        self.pages
            .get(page)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    fn page(&self, page: usize) -> Result<Plot, Error> {
        let p = self
            .pages
            .get(page)
            .ok_or_else(|| Error::Malformed(format!("no page {page}")))?;
        let s = &self.sections[p.section];
        let bytes = (*self.data).as_ref();
        let first = &s.variables[0];
        let x = match kind(first) {
            ("", _) => Axis::new(first.name.clone(), "", false),
            ("Voltage" | "Current", unit) => Axis::new(first.name.clone(), unit, false),
            (name, unit) => Axis::new(name, unit, false),
        };
        let own = kind(&s.variables[p.variables[0]]);
        let y = match (p.phase, s.complex) {
            (true, _) => Axis::new("Phase", "°", false),
            (false, true) => Axis::new("Magnitude", "dB", false),
            _ => Axis::new(own.0, own.1, false),
        };
        let mut plot = Plot {
            title: p.name.clone(),
            x: if s.log { x.logarithmic() } else { x },
            y,
            ..Plot::default()
        };
        let several = s.steps.len() > 2;
        let mut left = false;
        for &v in &p.variables {
            for (i, w) in s.steps.windows(2).enumerate() {
                if plot.traces.len() >= TRACES {
                    left = true;
                    break;
                }
                let own = &s.variables[v].name;
                let name = match (p.variables.len() > 1, several) {
                    (true, false) => own.clone(),
                    (true, true) => format!("{own} #{}", i + 1),
                    (false, true) => format!("#{}", i + 1),
                    (false, false) => String::new(),
                };
                let xs = (w[0]..w[1]).map(|p| s.along(bytes, p));
                let ys = (w[0]..w[1]).map(|q| s.value(bytes, v, q));
                let mut ys: Vec<f64> = match (s.complex, p.phase) {
                    (false, _) => ys.map(|v| v.0).collect(),
                    (true, true) => ys.map(|(a, b)| b.atan2(a).to_degrees()).collect(),
                    (true, false) => ys.map(|(a, b)| 20.0 * a.hypot(b).log10()).collect(),
                };
                if p.phase {
                    crate::unwrap(&mut ys);
                }
                let (x, y) = crate::fewer(xs.collect(), ys, MOST);
                plot.traces.push(Trace {
                    name,
                    x,
                    y,
                    sticks: false,
                });
            }
        }
        if left {
            plot.notes.push("Only the first steps are drawn.".into());
        }
        Ok(plot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn head(flags: &str, points: usize, plot: &str) -> String {
        format!(
            "Title: * a.asc\nDate: Fri Jan  2 2026\nPlotname: {plot}\nFlags: {flags}\nNo. Variables: 3\n\
             No. Points: {points}\nOffset: 0\nCommand: LTspice\nVariables:\n\t0\ttime\ttime\n\
             \t1\tV(out)\tvoltage\n\t2\tI(R1)\tdevice_current\n"
        )
    }

    fn all(b: Vec<u8>) -> Raw {
        open(Arc::new(b)).unwrap()
    }

    #[test]
    fn a_transient() {
        let mut b = wide(&(head("real forward stepped", 4, "Transient Analysis") + "Binary:\n"));
        for (t, v) in [(0.0f64, 1.0f32), (-1.0, 2.0), (0.0, 3.0), (1.0, 4.0)] {
            b.extend(t.to_le_bytes());
            b.extend(v.to_le_bytes());
            b.extend((v / 10.0).to_le_bytes());
        }
        assert!(sniff(&b));
        let r = all(b.clone());
        assert_eq!(r.page_count(), 2);
        let p = r.page(0).unwrap();
        assert_eq!((&*p.title, &*p.y.unit, p.traces.len()), ("V(out)", "V", 2));
        assert_eq!(p.traces[0].x, [0.0, 1.0]);
        assert_eq!(p.traces[1].y, [3.0, 4.0]);
        assert_eq!(p.traces[1].name, "#2");
        assert!((r.page(1).unwrap().traces[0].y[1] - 0.2).abs() < 1e-6);
        // Cut short: what is there.
        b.truncate(b.len() - 5);
        let r = all(b.clone());
        assert_eq!(r.facts.points, 3);
        assert_eq!(r.facts.warnings.len(), 1);
        for n in 0..b.len() {
            let _ = open(Arc::new(b[..n].to_vec()));
        }
    }

    #[test]
    fn over_frequency() {
        let head = head("complex forward log", 3, "AC Analysis").replace("time", "frequency");
        let mut b = (head + "Binary:\n").into_bytes();
        for (f, v) in [
            (1.0f64, (1.0f64, 0.0f64)),
            (100.0, (0.0, 0.1)),
            (1e4, (-0.01, 0.0)),
        ] {
            for d in [f, 0.0, v.0, v.1, v.0, v.1] {
                b.extend(d.to_le_bytes());
            }
        }
        let r = all(b);
        let names: Vec<String> = (0..r.page_count()).map(|i| r.page_name(i)).collect();
        assert_eq!(
            names,
            ["V(out)", "V(out) (phase)", "I(R1)", "I(R1) (phase)"]
        );
        let p = r.page(0).unwrap();
        assert!(p.x.log && p.y.unit == "dB");
        assert_eq!(p.traces[0].x, [1.0, 100.0, 1e4]);
        assert!((p.traces[0].y[2] + 40.0).abs() < 1e-9);
        assert_eq!(r.page(1).unwrap().traces[0].y, [0.0, 90.0, 180.0]);
    }

    #[test]
    fn values_as_text_and_several() {
        let one = head("real", 2, "Transient Analysis")
            + "Values:\n0\t0.0\n\t1.5\n\t2.5\n\n1\t1.0\n\t3.5\n\t4.5\n";
        let two = head("real", 1, "Operating Point") + "Values:\n0\t0.0\n\t7\n\t8\n";
        let r = all((one + &two).into_bytes());
        assert_eq!(r.sections.len(), 2);
        assert_eq!(r.page_name(0), "Transient Analysis · V(out)");
        assert_eq!(r.page(1).unwrap().traces[0].y, [2.5, 4.5]);
        assert!(r.points().is_none());
        let r = all(two.into_bytes());
        let p = r.points().unwrap();
        assert_eq!(p[1], ("V(out)".to_owned(), "V", 7.0));
    }

    #[test]
    fn values_in_columns() {
        let mut b =
            (head("real forward fastaccess", 2, "Transient Analysis") + "Binary:\n").into_bytes();
        b.extend([0.0f64, 1.0].iter().flat_map(|v| v.to_le_bytes()));
        b.extend([5.0f32, 6.0, 7.0, 8.0].iter().flat_map(|v| v.to_le_bytes()));
        let r = all(b);
        assert_eq!(r.page(0).unwrap().traces[0].y, [5.0, 6.0]);
        assert_eq!(r.page(1).unwrap().traces[0].y, [7.0, 8.0]);
        assert_eq!(r.page(1).unwrap().traces[0].x, [0.0, 1.0]);
    }
}
