//! Optical and NMR spectra files read with our own parsers into the `specular-spectra`
//! model:
//!
//! * [`jcamp`]: JCAMP-DX 4.24–6.0 (IR, Raman, UV-Vis, NMR, MS): `##XYDATA=` in AFFN and
//!   ASDF (SQZ, DIF, DUP), `##XYPOINTS=`, `##PEAK TABLE=`, NTUPLES pages, LINK blocks.
//! * [`spc`]: Galactic/Thermo SPC, old and new formats, single and multi-file, X arrays.
//!
//! And curves of electronics: [`spice`], results of circuit simulations, and [`touchstone`],
//! network parameters over frequency.

pub mod jcamp;
pub mod spc;
pub mod spice;
pub mod touchstone;

pub use specular_spectra::Error;

/// Whether points from `first` over `middle` to `last` lie by equal ratios, not by equal steps.
fn by_decades(first: f64, middle: f64, last: f64) -> bool {
    first > 0.0
        && last / first >= 20.0
        && (middle / (first * last).sqrt()).ln().abs() < (middle * 2.0 / (first + last)).ln().abs()
}

/// Angles that jump by a turn go on instead.
fn unwrap(all: &mut [f64]) {
    let mut turns = 0.0;
    let mut last = f64::NAN;
    for v in all {
        let own = *v;
        if last.is_finite() && own.is_finite() && (own - last).abs() > 180.0 {
            turns -= ((own - last) / 360.0).round() * 360.0;
        }
        if own.is_finite() {
            last = own;
        }
        *v += turns;
    }
}

/// At most about `most` points of a line that looks the same: the lowest and the highest of
/// each stretch.
fn fewer(x: Vec<f64>, y: Vec<f64>, most: usize) -> (Vec<f64>, Vec<f64>) {
    let n = x.len().min(y.len());
    if n <= most {
        return (x, y);
    }
    let each = n.div_ceil(most / 2);
    let (mut a, mut b) = (Vec::with_capacity(most + 2), Vec::with_capacity(most + 2));
    for from in (0..n).step_by(each) {
        let own = from..(from + each).min(n);
        let low = own.clone().min_by(|i, j| y[*i].total_cmp(&y[*j]));
        let high = own.max_by(|i, j| y[*i].total_cmp(&y[*j]));
        let (Some(i), Some(j)) = (low, high) else {
            continue;
        };
        for k in [i.min(j), i.max(j)] {
            a.push(x[k]);
            b.push(y[k]);
        }
    }
    (a, b)
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_lines_keep_their_peaks() {
        let x: Vec<f64> = (0..10_000).map(f64::from).collect();
        let mut y = vec![0.0; 10_000];
        (y[1234], y[7777]) = (5.0, -3.0);
        let (a, b) = super::fewer(x, y, 100);
        assert!(a.len() <= 102 && a.is_sorted());
        assert!(b.contains(&5.0) && b.contains(&-3.0));
    }

    #[test]
    fn sweeps_by_decades() {
        assert!(super::by_decades(1.0, 1000.0, 1e6));
        assert!(!super::by_decades(1.0, 500_000.0, 1e6));
        assert!(!super::by_decades(0.0, 1.0, 2.0));
    }
}
