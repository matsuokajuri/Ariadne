//! 三维实体的棱：图纸是从上往下看的，画出棱线就够认了。

use acadrust::entities::acis::{
    SatDocument, SatEdge, SatEllipseCurve, SatIntCurve, SatPoint, SatPointer, SatTransform,
    SatVertex, Sense,
};

use crate::solid::geom::{Curve, Frame, P, Place, Spline, dist};

const FINE: f64 = 0.002;
const TURN: f64 = 0.1;

fn p(v: (f64, f64, f64)) -> P {
    [v.0, v.1, v.2]
}

fn vertex(d: &SatDocument, at: SatPointer) -> Option<P> {
    let v = SatVertex::from_record(d.resolve(at)?)?.point();
    Some(p(SatPoint::from_record(d.resolve(v)?)?.position()))
}

pub fn edges(d: &SatDocument) -> Vec<Vec<P>> {
    let place = d
        .records
        .iter()
        .find_map(SatTransform::from_record)
        .map(|t| {
            let (a, b, c) = (p(t.row0()), p(t.row1()), p(t.row2()));
            Place {
                m: [a, b, c].map(|r| r.map(|v| v * t.scale())),
                t: p(t.translation()),
            }
        });
    let all = d
        .records
        .iter()
        .filter_map(SatEdge::from_record)
        .filter_map(|e| edge(d, &e));
    all.map(|l| {
        if let Some(m) = &place {
            l.into_iter().map(|p| m.at(p)).collect()
        } else {
            l
        }
    })
    .collect()
}

fn edge(d: &SatDocument, e: &SatEdge) -> Option<Vec<P>> {
    let (a, b) = (vertex(d, e.start_vertex()), vertex(d, e.end_vertex()));
    let straight = || Some(vec![a?, b?]).filter(|l| l[0] != l[1]);
    // 缩成一点的棱（球的两极）没有曲线。
    let r = d.resolve(e.curve())?;
    let forward = !matches!(e.sense(), Sense::Reversed);
    if let Some(c) = SatEllipseCurve::from_record(r) {
        let x = p(c.major_axis());
        let long = dist(x, [0.0; 3]);
        let f = Frame::new(p(c.center()), p(c.normal()), Some(x))?;
        let c = Curve::Round {
            f,
            a: long,
            b: long * c.ratio(),
        };
        return Some(c.edge(a?, b?, forward, long * FINE, TURN, 1));
    }
    if let Some(c) = SatIntCurve::from_record(r) {
        let (degree, knots, poles) = c.bspline_in(d)?;
        let w: Vec<f64> = poles.iter().map(|p| p[3]).collect();
        let at: Vec<P> = poles
            .iter()
            .map(|p| [p[0] / p[3], p[1] / p[3], p[2] / p[3]])
            .collect();
        let c = Curve::Spline(Spline::new(degree, knots, &at, Some(&w))?);
        // 方向反着写的曲线，形状还是那条，两头的点说了算。
        let (a, b) = (a?, b?);
        let size = c.size();
        let (s, t) = (c.find(a), c.find(b));
        return if dist(a, b) < size * 1e-9 {
            c.whole()
        } else {
            Some(c.edge(a, b, s < t, size * FINE, TURN, 1))
        };
    }
    straight()
}
