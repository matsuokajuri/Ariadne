//! Touchstone files (`.s1p`, `.s2p` …): how a network of some ports passes and reflects
//! signals over frequency, versions 1 and 2.
//!
//! The lines of a frequency are told apart by how many numbers they have: the one with the
//! frequency has an odd count, those that go on with it an even one.

use specular_spectra::{Axis, Error, Facts, Plot, Spectra, Trace, warn};

/// Traces on a page at most.
const TRACES: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pair {
    /// Size and angle.
    Ma,
    /// Decibels and angle.
    Db,
    /// Real and imaginary.
    Ri,
}

#[derive(Clone, Copy, Debug)]
struct Options {
    unit: f64,
    what: char,
    pair: Pair,
    r: f64,
}

fn options(line: &str) -> Option<Options> {
    let own = line.trim().strip_prefix('#')?;
    let own = own.split('!').next()?.to_ascii_uppercase();
    let mut o = Options {
        unit: 1e9,
        what: 'S',
        pair: Pair::Ma,
        r: 50.0,
    };
    let mut words = own.split_whitespace();
    while let Some(w) = words.next() {
        match w {
            "HZ" => o.unit = 1.0,
            "KHZ" => o.unit = 1e3,
            "MHZ" => o.unit = 1e6,
            "GHZ" => o.unit = 1e9,
            "S" | "Y" | "Z" | "G" | "H" => o.what = w.chars().next()?,
            "MA" => o.pair = Pair::Ma,
            "DB" => o.pair = Pair::Db,
            "RI" => o.pair = Pair::Ri,
            "R" => o.r = words.next()?.parse().ok()?,
            _ => return None,
        }
    }
    Some(o)
}

fn lines(data: &[u8]) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
    data.split(|b| matches!(b, b'\n' | b'\r'))
        .map(String::from_utf8_lossy)
}

/// An option line after nothing but comments, then a line of numbers.
pub fn sniff(head: &[u8]) -> bool {
    let mut seen = false;
    for l in lines(&head[..head.len().min(64 << 10)]) {
        let l = l.trim();
        match l.chars().next() {
            None | Some('!') => {}
            Some('[') => seen |= l.to_ascii_lowercase().starts_with("[version]"),
            Some('#') if !seen || options(l).is_some() => {
                if options(l).is_none() {
                    return false;
                }
                seen = true;
            }
            _ => {
                let own = l.split('!').next().unwrap_or_default();
                let n = own.split_whitespace().count();
                return seen && n >= 3 && own.split_whitespace().all(|w| w.parse::<f64>().is_ok());
            }
        }
    }
    false
}

pub fn parse(data: &[u8]) -> Result<Spectra, Error> {
    if !sniff(data) {
        return Err(Error::NotThisFormat);
    }
    let mut facts = Facts {
        format: "Touchstone".into(),
        version: "1".into(),
        ..Facts::default()
    };
    let mut o = None;
    // Each record: the frequency, then its pairs.
    let mut records: Vec<Vec<f64>> = Vec::new();
    let (mut half, mut swapped, mut noise) = (None, true, false);
    let mut comments = Vec::new();
    for l in lines(data) {
        let (l, said) = match l.split_once('!') {
            Some((l, c)) => (l.trim(), c.trim()),
            None => (l.trim(), ""),
        };
        if records.is_empty() && !said.is_empty() && comments.len() < 40 {
            comments.push(said.to_owned());
        }
        if let Some(own) = l.strip_prefix('[') {
            let (key, value) = own.split_once(']').unwrap_or((own, ""));
            match key.to_ascii_lowercase().as_str() {
                "version" => value.trim().clone_into(&mut facts.version),
                "two-port data order" => swapped = !value.trim().starts_with("12"),
                "matrix format" => {
                    half = match value.trim().to_ascii_lowercase().as_str() {
                        "lower" => Some(true),
                        "upper" => Some(false),
                        _ => None,
                    }
                }
                "noise data" => noise = true,
                "end" => break,
                _ => {}
            }
            continue;
        }
        if l.starts_with('#') {
            // Only the first counts.
            o = o.or_else(|| options(l));
            continue;
        }
        if noise {
            continue;
        }
        let own: Vec<f64> = l.split_whitespace().map_while(|w| w.parse().ok()).collect();
        if own.is_empty() {
            continue;
        }
        if own.len() % 2 == 1 {
            // Noise figures follow the network's: their frequencies start again.
            if records.last().is_some_and(|r| own[0] <= r[0]) {
                noise = true;
                continue;
            }
            records.push(own);
        } else if let Some(r) = records.last_mut() {
            r.extend(own);
        }
    }
    let o = o.ok_or(Error::NotThisFormat)?;
    let whole = records.first().map_or(0, Vec::len);
    let pairs = (whole.saturating_sub(1)) / 2;
    let ports = match half {
        // n(n+1)/2 of them.
        Some(_) => (1..=64).find(|n| n * (n + 1) / 2 == pairs),
        None => (1..=64).find(|n| n * n == pairs),
    };
    let ports = ports.ok_or_else(|| Error::Malformed(format!("{pairs} values a frequency")))?;
    let before = records.len();
    records.retain(|r| r.len() == whole);
    if records.len() < before {
        warn(&mut facts.warnings, "the file is truncated");
    }
    if noise {
        warn(&mut facts.warnings, "noise figures not drawn");
    }
    // Which place each pair has in the matrix.
    let mut places = Vec::with_capacity(pairs);
    for i in 1..=ports {
        let own = match half {
            Some(true) => 1..=i,
            Some(false) => i..=ports,
            None => 1..=ports,
        };
        places.extend(own.map(|j| (i, j)));
    }
    if ports == 2 && half.is_none() && swapped {
        places.swap(1, 2);
    }
    let x: Vec<f64> = records.iter().map(|r| r[0] * o.unit).collect();
    let n = x.len();
    let log = x[0] > 0.0 && crate::by_decades(x[0], x[n / 2], x[n - 1]);
    // Version 1 has impedances and admittances in parts of the reference.
    let old = facts.version.starts_with('1');
    let k = match o.what {
        'Z' if old => o.r,
        'Y' if old => 1.0 / o.r,
        _ => 1.0,
    };
    let axis = Axis::new("Frequency", "Hz", false);
    let axis = if log { axis.logarithmic() } else { axis };
    let size = |a: f64, b: f64| match (o.pair, o.what) {
        (Pair::Db, 'S') => a,
        (Pair::Ma, 'S') => 20.0 * a.log10(),
        (Pair::Ri, 'S') => 20.0 * a.hypot(b).log10(),
        (Pair::Db, _) => 10f64.powf(a / 20.0) * k,
        (Pair::Ma, _) => a * k,
        (Pair::Ri, _) => a.hypot(b) * k,
    };
    let angle = |a: f64, b: f64| match o.pair {
        Pair::Ri => b.atan2(a).to_degrees(),
        _ => b,
    };
    let y = match o.what {
        'S' => Axis::new("Magnitude", "dB", false),
        'Z' => Axis::new("Magnitude", "Ω", false),
        'Y' => Axis::new("Magnitude", "S", false),
        _ => Axis::new("Magnitude", "", false),
    };
    let name = |(i, j): (usize, usize)| match ports > 9 {
        true => format!("{}{i},{j}", o.what),
        false => format!("{}{i}{j}", o.what),
    };
    let trace = |at: usize, phase: bool| {
        let own = records.iter().map(|r| (r[1 + at * 2], r[2 + at * 2]));
        let mut y: Vec<f64> = match phase {
            true => own.map(|(a, b)| angle(a, b)).collect(),
            false => own.map(|(a, b)| size(a, b)).collect(),
        };
        if phase {
            crate::unwrap(&mut y);
        }
        Trace {
            name: name(places[at]),
            x: x.clone(),
            y,
            sticks: false,
        }
    };
    let page = |title: String, all: &[usize], phase: bool| Plot {
        title,
        x: axis.clone(),
        y: match phase {
            true => Axis::new("Phase", "°", false),
            false => y.clone(),
        },
        traces: all.iter().map(|i| trace(*i, phase)).collect(),
        ..Plot::default()
    };
    let mut order: Vec<usize> = (0..pairs).collect();
    order.sort_by_key(|i| places[*i]);
    let mut pages = Vec::new();
    if pairs > 1 {
        // A network of many ports: what goes in at the first ones.
        let some = &order[..pairs.min(TRACES)];
        pages.push(page(o.what.to_string(), some, false));
        pages.push(page(format!("{} (phase)", o.what), some, true));
        if some.len() < pairs {
            let page = pages.iter_mut();
            page.for_each(|p| p.notes.push("Only the first parameters are drawn.".into()));
        }
    }
    for i in order.into_iter().take(1024) {
        let own = name(places[i]);
        pages.push(page(own.clone(), &[i], false));
        pages.push(page(format!("{own} (phase)"), &[i], true));
    }
    facts.spectra = pairs as u64;
    facts.points = n as u64;
    let mut fields = vec![("Ports".to_owned(), ports.to_string())];
    fields.push(("Reference".to_owned(), format!("{} Ω", o.r)));
    if !comments.is_empty() {
        fields.push(("Comments".to_owned(), comments.join("\n")));
    }
    facts.fields = fields;
    Ok(Spectra { facts, pages })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_ports() {
        let t = "! made by hand\n# MHz S MA R 50 ! options\n!f S11 S21 S12 S22\n\
                 100 0.1 170 10 -10 0.01 0 0.5 90\n200 0.1 -170 1 -20 0.01 0 0.5 80\n\
                 ! noise\n50 1.2 0.3 10 0.2\n";
        assert!(sniff(t.as_bytes()));
        let s = parse(t.as_bytes()).unwrap();
        assert_eq!(s.facts.warnings, ["noise figures not drawn"]);
        let names: Vec<&str> = s.pages.iter().map(|p| &*p.title).collect();
        assert_eq!(names[..4], ["S", "S (phase)", "S11", "S11 (phase)"]);
        let all = &s.pages[0].traces;
        assert_eq!(
            all.iter().map(|t| &*t.name).collect::<Vec<_>>(),
            ["S11", "S12", "S21", "S22"]
        );
        assert_eq!(all[2].y, [20.0, 0.0]);
        assert_eq!(all[2].x, [1e8, 2e8]);
        // The angle goes on past half a turn.
        assert_eq!(s.pages[3].traces[0].y, [170.0, 190.0]);
    }

    #[test]
    fn three_ports_over_lines() {
        let t = "# Hz Z RI R 75\n1 1 0 2 0 3 0\n 4 0 5 0 6 0\n 7 0 8 0 9 0\n\
                 1000 1 0 2 0 3 0\n 4 0 5 0 6 0\n 7 0 8 0 0 9\n5000 1 0 2 0\n";
        let s = parse(t.as_bytes()).unwrap();
        assert_eq!(s.facts.points, 2);
        assert_eq!(s.facts.warnings.len(), 1);
        let p = s.pages.iter().find(|p| p.title == "Z33").unwrap();
        assert_eq!((p.traces[0].y[0], &*p.y.unit), (675.0, "Ω"));
        assert_eq!(s.pages.last().unwrap().traces[0].y, [0.0, 90.0]);
        assert!(!sniff(b"# a comment\n1 2 3\n") && !sniff(b"# MHz S MA R 50\nhello"));
        for n in 0..t.len() {
            let _ = parse(&t.as_bytes()[..n]);
        }
    }

    #[test]
    fn the_second_version() {
        let t = "[Version] 2.0\n# GHz Y RI R 50\n[Number of Ports] 2\n[Two-Port Data Order] 12_21\n\
                 [Matrix Format] Lower\n[Network Data]\n1 1 0 2 0 3 0\n[End]\n";
        let s = parse(t.as_bytes()).unwrap();
        let names: Vec<&str> = s.pages[0].traces.iter().map(|t| &*t.name).collect();
        assert_eq!(names, ["Y11", "Y21", "Y22"]);
        assert_eq!(s.pages[0].traces[1].y, [2.0]);
    }
}
