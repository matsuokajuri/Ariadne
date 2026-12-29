use super::*;
use crate::{Limits, MeshFormat, NoResolver, read};

fn model() -> crate::Mesh {
    let d = include_bytes!("moving.glb");
    read(MeshFormat::Glb, d, &NoResolver, &Limits::default()).unwrap()
}

/// The box of the vertices from `first` on that a piece holds.
fn box_of(m: &crate::Mesh, piece: usize, at: &[[f32; 3]]) -> Bounds {
    let p = &m.motion.as_ref().unwrap().pieces[piece];
    let mut b = Bounds::EMPTY;
    for v in &at[p.first..p.first + p.positions.len()] {
        b.add(*v);
    }
    b
}

fn near(a: [f32; 3], b: [f32; 3]) {
    let d = a.iter().zip(&b).map(|(a, b)| (a - b).abs());
    assert!(d.fold(0.0, f32::max) < 0.02, "{a:?} {b:?}");
}

#[test]
fn a_moving_model() {
    let m = model();
    let own = m.motion.as_ref().unwrap();
    let names: Vec<(&str, f32)> = own.clips.iter().map(|c| (&*c.name, c.length())).collect();
    assert_eq!(names, [("Bend", 2.0), ("Hop", 2.0)]);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    // At rest: the pole stands where its joints are, not where its node is.
    let rest = box_of(&m, 0, &m.positions);
    near(rest.min, [-0.4, 0.0, -0.4]);
    near(rest.max, [0.4, 4.0, 0.4]);
    let mut moved = m.clone();
    moved.move_to(Some(0), 1.0);
    // The upper half has gone over to the left by eighty degrees.
    let bent = box_of(&m, 0, &moved.positions);
    assert!(bent.min[0] < -1.9 && bent.max[1] < 3.0, "{bent:?}");
    // The box has turned by 120 degrees, the ball has grown a point, the last one hopped.
    let turned = box_of(&m, 1, &moved.positions);
    let r = 0.5 * (120f32.to_radians().cos().abs() + 120f32.to_radians().sin());
    near(turned.max, [2.0 + r, 1.0, r]);
    assert!((box_of(&m, 2, &moved.positions).max[1] - 2.4).abs() < 0.02);
    near(box_of(&m, 3, &moved.positions).min, [5.5, 2.0, -0.5]);
    // Steps do not slide.
    moved.move_to(Some(0), 0.9);
    near(box_of(&m, 3, &moved.positions).min, [5.5, 0.0, -0.5]);
    // Splines leave as steeply as they say: a quarter up already.
    moved.move_to(Some(1), 0.25);
    let y = box_of(&m, 3, &moved.positions).min[1];
    assert!((y - 0.875).abs() < 0.02, "{y}");
    // And back.
    moved.move_to(None, 0.0);
    assert_eq!(moved.positions, m.positions);
    assert_eq!(moved.bounds, m.bounds);
    for n in &moved.normals {
        let l = n.iter().map(|c| c * c).sum::<f32>();
        assert!((l - 1.0).abs() < 1e-3);
    }
}

#[test]
fn normals_turn_with_what_they_belong_to() {
    let mut m = model();
    m.move_to(Some(0), 1.0);
    let own = m.motion.clone().unwrap();
    let p = &own.pieces[0];
    // The topmost ring looked outwards; now everything there looks along or across the
    // bent half, never the way it went.
    let way = [-80f32.to_radians().sin(), 80f32.to_radians().cos(), 0.0];
    for i in p.first + p.positions.len() - 16..p.first + p.positions.len() {
        let n = m.normals[i];
        let along: f32 = n.iter().zip(&way).map(|(a, b)| a * b).sum();
        assert!(along.abs() < 0.01, "{n:?}");
    }
}

#[test]
fn how_far_a_clip_goes() {
    let m = model();
    let own = m.motion.as_ref().unwrap();
    let b = own.reach(0, 9, &m.positions);
    assert!(b.min[0] < -1.9 && b.max[1] > 3.9, "{b:?}");
    assert!(own.reach(7, 9, &m.positions).is_empty());
}

#[test]
fn turning_the_short_way() {
    let a = [0.0, 0.0, 0.0, 1.0];
    let q = |d: f32| {
        [
            0.0,
            0.0,
            (d / 2.0).to_radians().sin(),
            (d / 2.0).to_radians().cos(),
        ]
    };
    let half = slerp(a, q(270.0), 0.5);
    let want = q(-45.0);
    let same: f32 = half.iter().zip(&want).map(|(a, b)| a * b).sum();
    assert!((same.abs() - 1.0).abs() < 1e-5, "{half:?}");
}

#[test]
fn transforms_come_apart_and_together() {
    for (t, r, s) in [
        ([1.0, 2.0, 3.0], [0.1, 0.2, 0.3, 0.9], [1.0, 2.0, 0.5]),
        ([0.0; 3], [0.9, 0.1, 0.2, 0.1], [1.0; 3]),
        ([0.0; 3], [0.1, 0.9, 0.2, -0.1], [-1.0, 1.0, 1.0]),
        ([0.0; 3], [0.1, 0.1, 0.9, 0.0], [2.0, 2.0, 2.0]),
    ] {
        let a = Local::Parts { t, r, s }.affine();
        let b = parts_of(&a).affine();
        for (x, y) in a.0.iter().flatten().zip(b.0.iter().flatten()) {
            assert!((x - y).abs() < 1e-9, "{a:?} {b:?}");
        }
    }
}

#[test]
fn baked_transforms_and_frames() {
    let mut m = Motion::default();
    let j = m.joint(None, Local::Whole(Affine::IDENTITY));
    let at = |x: f32| [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let square = |z: f32| vec![[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]];
    m.pieces.push(Piece {
        first: 1,
        positions: Arc::new(square(0.0)),
        normals: Arc::default(),
        hold: Hold::Joint(j),
        shapes: Arc::default(),
        weights: Vec::new(),
        joint: j,
    });
    m.frames = [0.0, 2.0]
        .map(|z| Frame {
            positions: square(z),
            normals: Vec::new(),
        })
        .into();
    m.clips.push(Clip::new(
        "both",
        vec![
            Track::Baked {
                joint: j,
                rate: 2.0,
                at: vec![at(0.0), at(4.0), at(0.0)],
            },
            Track::Frames {
                joint: 0,
                times: vec![0.0, 1.0],
                frames: vec![0, 1],
                blend: true,
            },
        ],
    ));
    m.tidy(4);
    m.fill_normals(&[1, 2, 3], None, 4);
    let mut p = vec![[9.0; 3]; 4];
    let mut n = vec![[0.0; 3]; 4];
    m.pose(Some(0), 0.25, &mut p, &mut n);
    assert_eq!(
        p,
        [[9.0; 3], [2.0, 0.0, 0.5], [3.0, 0.0, 0.5], [2.0, 1.0, 0.5]]
    );
    assert_eq!(n[1..], [[0.0, 0.0, 1.0]; 3]);
}

#[test]
fn what_does_not_hold_together_is_dropped() {
    let mut m = Motion::default();
    m.joint(Some(5), Local::Whole(Affine::IDENTITY));
    assert_eq!(m.joints[0].parent, None);
    let piece = |first, hold| Piece {
        first,
        positions: Arc::new(vec![[0.0; 3]; 4]),
        normals: Arc::default(),
        hold,
        shapes: Arc::default(),
        weights: Vec::new(),
        joint: 0,
    };
    m.pieces = vec![
        piece(2, Hold::Joint(0)),
        piece(0, Hold::Joint(0)),
        piece(4, Hold::Joint(3)),
        piece(4, Hold::skin(0, (0..4).map(|_| vec![(0, 1.0)]))),
        piece(8, Hold::Joint(0)),
    ];
    m.tidy(10);
    let firsts: Vec<usize> = m.pieces.iter().map(|p| p.first).collect();
    assert_eq!(firsts, [0]);
    assert!(!m.moves());
}

#[test]
fn damaged_files_are_harmless() {
    let d = include_bytes!("moving.glb");
    let json = 20..20 + u32::from_le_bytes([d[12], d[13], d[14], d[15]]) as usize;
    for i in json.step_by(7) {
        let mut b = d.to_vec();
        if b[i].is_ascii_digit() {
            b[i] = b'7';
            if let Ok(mut m) = read(MeshFormat::Glb, &b, &NoResolver, &Limits::default()) {
                m.move_to(Some(0), 0.7);
            }
        }
    }
}
