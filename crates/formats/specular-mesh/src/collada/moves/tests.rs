use crate::{Bounds, Limits, Mesh, MeshFormat, NoResolver, read};

const WAVE: &[u8] = include_bytes!("../wave.dae");

/// The box around the vertices left or right of x = 50.
fn part(m: &Mesh, right: bool) -> Bounds {
    let mut b = Bounds::EMPTY;
    for p in m.positions.iter().filter(|p| (p[0] > 50.0) == right) {
        b.add(*p);
    }
    b
}

#[track_caller]
fn near(b: Bounds, min: [f32; 3], max: [f32; 3]) {
    let both = b.min.iter().zip(&min).chain(b.max.iter().zip(&max));
    let off = both.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < 0.02, "{b:?}, not {min:?} {max:?}");
}

#[test]
fn skins_shapes_and_steps() {
    let mut m = read(MeshFormat::Dae, WAVE, &NoResolver, &Limits::default()).unwrap();
    assert_eq!(m.notes, Vec::<String>::new());
    let motion = m.motion.as_ref().unwrap();
    let clips = motion.clips.iter().map(|c| (&*c.name, c.length()));
    assert_eq!(clips.collect::<Vec<_>>(), [("wave", 0.2), ("c2", 1.0)]);
    // The skin stands where its bones are, not where its node is.
    near(part(&m, false), [-10.0, -5.0, 0.0], [10.0, 5.0, 30.0]);
    near(part(&m, true), [100.0, 0.0, 0.0], [110.0, 10.0, 10.0]);
    m.move_to(Some(0), 0.1);
    near(part(&m, false), [-10.0, -5.0, 0.0], [15.0, 5.0, 25.0]);
    near(part(&m, true), [100.0, 0.0, 0.0], [110.0, 10.0, 10.0]);
    // Half way up a curve that starts and ends flat; a quarter of the way is less.
    m.move_to(Some(1), 0.5);
    near(part(&m, false), [-10.0, -5.0, 0.0], [10.0, 5.0, 30.0]);
    let all = |m: &Mesh| {
        // The box stays below six.
        m.positions
            .iter()
            .filter(|p| p[1] > 6.0)
            .fold(Bounds::EMPTY, |mut b, p| {
                b.add(*p);
                b
            })
    };
    let half = all(&m);
    assert!((half.max[2] - 20.0).abs() < 0.05, "{half:?}");
    // The far corner turned by 45 degrees about z, and lifted by ten.
    let far = m.positions.iter().map(|p| p[0]).fold(0.0, f32::max);
    assert!((far - 110.0 * 0.5f32.sqrt()).abs() < 0.05, "{far}");
    m.move_to(Some(1), 0.25);
    let lift = |m: &Mesh| m.positions.iter().map(|p| p[1]).fold(0.0, f32::max);
    let angle = 22.5f32.to_radians();
    // The corner at (100, 10) is the highest then.
    let turned = 100.0 * angle.sin() + 10.0 * angle.cos();
    let first = lift(&m) - turned;
    // 20 · (3s² − 2s³) at s = ¼, not 5.
    assert!((first - 20.0 * 0.15625).abs() < 0.1, "{first}");
    m.move_to(Some(1), 1.0);
    let end = m.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
    assert!((end - 30.0).abs() < 0.01, "{end}");
}

#[test]
fn damaged_files_are_harmless() {
    let mut seed = 11u32;
    for i in 0..300 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut b = WAVE.to_vec();
        let at = (seed >> 8) as usize % b.len();
        b[at] = b"9 -x"[i % 4];
        if let Ok(mut m) = read(MeshFormat::Dae, &b, &NoResolver, &Limits::default()) {
            let clips = m.motion.as_ref().map_or(0, |m| m.clips.len());
            for c in 0..clips {
                m.move_to(Some(c), 0.07);
            }
        }
    }
}
