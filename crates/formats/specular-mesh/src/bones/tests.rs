//! Every sample is a box, 20 × 10 × 30, whose upper half turns about the y axis at half its
//! height: by 90 degrees after 0.1 seconds, and back in as many.

use crate::{Bounds, Limits, Mesh, MeshFormat, Resolver, Up, read};

macro_rules! samples {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("samples/", $name)) as &[u8])),*]
    };
}

const FILES: [(&str, &[u8]); 21] = samples![
    "wave.md2",
    "lower.md3",
    "animation.cfg",
    "wave.mdl",
    "half.mdl",
    "half01.mdl",
    "wave.smd",
    "walk.smd",
    "wave.md5mesh",
    "wave.md5anim",
    "wave.iqm",
    "wave.psk",
    "wave.psa",
    "wave.b3d",
    "wave.mdx",
    "wave.ms3d",
    "source.mdl",
    "source.vvd",
    "source.dx90.vtx",
    "wave.bvh",
    "wave.x",
];

/// The other samples, beside the one of this name.
struct Beside(&'static str);

impl Resolver for Beside {
    fn read(&self, name: &str, _: usize) -> std::result::Result<Vec<u8>, String> {
        let found = FILES.iter().find(|f| f.0 == name);
        found.map(|f| f.1.to_vec()).ok_or("not found".into())
    }

    fn stem(&self) -> Option<String> {
        self.0.split('.').next().map(str::to_owned)
    }

    fn beside(&self, end: &str) -> Vec<String> {
        let own = FILES.iter().filter(|f| f.0.ends_with(&format!(".{end}")));
        own.map(|f| f.0.to_owned()).collect()
    }
}

fn open(name: &'static str, format: MeshFormat) -> Mesh {
    let d = Beside(name).read(name, 0).unwrap();
    read(format, &d, &Beside(name), &Limits::default()).unwrap()
}

/// The box around it, with z up.
fn around(m: &Mesh) -> Bounds {
    let mut b = Bounds::EMPTY;
    for p in &m.positions {
        b.add(match m.up {
            Up::Z => *p,
            Up::Y => [p[0], -p[2], p[1]],
        });
    }
    b
}

#[track_caller]
fn near(b: Bounds, min: [f32; 3], max: [f32; 3], far: f32) {
    let both = b.min.iter().zip(&min).chain(b.max.iter().zip(&max));
    let off = both.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < far, "{b:?}, not {min:?} {max:?}");
}

/// The clip `name` moves the box as it should.
#[track_caller]
fn waves(m: &mut Mesh, name: &str, peak: f32, end: f32, far: f32) {
    let all = &m.motion.as_ref().expect("a motion").clips;
    let names: Vec<_> = all.iter().map(|c| (c.name.clone(), c.length())).collect();
    let n = names.iter().position(|n| n.0 == name);
    let n = n.unwrap_or_else(|| panic!("no {name} in {names:?}"));
    assert!((names[n].1 - end).abs() < 1e-4, "{names:?}");
    near(around(m), [-10.0, -5.0, 0.0], [10.0, 5.0, 30.0], far);
    m.move_to(Some(n), peak);
    near(around(m), [-10.0, -5.0, 0.0], [15.0, 5.0, 25.0], far);
    // The top looks to the side now.
    let looks = |p: &[f32; 3]| p[0] > 14.0;
    let side = m.normals.iter().zip(&m.positions);
    let most = side.filter(|(_, p)| looks(p)).map(|(n, _)| {
        let l = n.iter().map(|v| v * v).sum::<f32>().sqrt();
        n[0] / l
    });
    assert!(most.fold(0.0, f32::max) > 0.9, "the normals stay behind");
    m.move_to(Some(n), end);
    near(around(m), [-10.0, -5.0, 0.0], [10.0, 5.0, 30.0], far);
}

fn names(m: &Mesh) -> Vec<&str> {
    let all = m.motion.iter().flat_map(|m| &m.clips);
    all.map(|c| &*c.name).collect()
}

#[test]
fn frames_of_vertices() {
    // Two lists of names, and round to the first frame again.
    let mut m = open("wave.md2", MeshFormat::Md2);
    assert_eq!(names(&m), ["stand", "wave"]);
    waves(&mut m, "wave", 0.1, 0.3, 0.1);
    // The legs' own list leaves out the frames of the upper half.
    let mut m = open("lower.md3", MeshFormat::Md3);
    assert_eq!(names(&m), ["BOTH_DEATH1", "LEGS_WAVE"]);
    waves(&mut m, "LEGS_WAVE", 0.1, 0.2, 0.05);
    // One by one, and a group that goes on by itself.
    let mut m = open("wave.mdl", MeshFormat::Mdl);
    assert_eq!(names(&m), ["wave", ""]);
    waves(&mut m, "wave", 0.1, 0.3, 0.2);
    m.move_to(Some(1), 0.5);
    near(around(&m), [-10.0, -5.0, 0.0], [15.0, 5.0, 25.0], 0.2);
}

#[test]
fn skeletons() {
    let mut m = open("half.mdl", MeshFormat::Valve);
    assert_eq!(names(&m), ["wave", "more"]);
    waves(&mut m, "wave", 0.1, 0.2, 0.1);
    waves(&mut m, "more", 0.1, 0.2, 0.1);
    let mut m = open("wave.smd", MeshFormat::Smd);
    assert_eq!(names(&m), ["", "walk"]);
    waves(&mut m, "", 1.0 / 30.0, 2.0 / 30.0, 0.01);
    waves(&mut m, "walk", 2.0 / 30.0, 0.1, 0.01);
    let mut m = open("wave.md5mesh", MeshFormat::Md5);
    waves(&mut m, "wave", 0.1, 0.2, 0.01);
    let mut m = open("wave.iqm", MeshFormat::Iqm);
    waves(&mut m, "wave", 0.1, 0.2, 0.01);
    let mut m = open("wave.psk", MeshFormat::Psk);
    waves(&mut m, "Wave", 0.1, 0.2, 0.01);
    let mut m = open("wave.b3d", MeshFormat::B3d);
    waves(&mut m, "", 0.1, 0.2, 0.01);
    let mut m = open("wave.ms3d", MeshFormat::Ms3d);
    waves(&mut m, "", 0.1, 0.2, 0.15);
    let mut m = open("source.mdl", MeshFormat::Valve);
    assert_eq!(names(&m), ["wave"]);
    waves(&mut m, "wave", 0.1, 0.2, 0.05);
}

#[test]
fn frames_with_skins() {
    let mut m = open("wave.x", MeshFormat::DirectX);
    assert_eq!(names(&m), ["wave", ""]);
    waves(&mut m, "wave", 0.1, 0.2, 0.01);
    waves(&mut m, "", 0.1, 0.2, 0.01);
}

#[test]
fn surfaces_that_come_and_go() {
    // The second box is only there while it stands.
    let mut m = open("wave.mdx", MeshFormat::Mdx);
    assert_eq!(names(&m), ["Stand", "Wave"]);
    m.move_to(Some(0), 0.5);
    near(around(&m), [-10.0, -5.0, 0.0], [110.0, 5.0, 30.0], 0.01);
    let gone = &m.positions[24..];
    assert!(gone.windows(2).any(|p| p[0] != p[1]));
    m.move_to(Some(1), 0.1);
    let gone = &m.positions[24..];
    assert!(gone.windows(2).all(|p| p[0] == p[1]));
    let mut first = m.clone();
    first.positions.truncate(24);
    near(around(&first), [-10.0, -5.0, 0.0], [15.0, 5.0, 25.0], 0.01);
    // Steps in a curved way: a quarter of the time is a quarter of the turn here.
    m.move_to(Some(1), 0.025);
    let top = m.positions[..24].iter().map(|p| p[0]).fold(0.0, f32::max);
    assert!((top - 14.98).abs() < 0.1, "{top}");
}

#[test]
fn skeletons_alone() {
    let mut m = open("wave.bvh", MeshFormat::Bvh);
    let b = around(&m);
    assert!(b.max[2] > 29.0 && b.max[0] < 2.0, "{b:?}");
    m.move_to(Some(0), 0.1);
    let b = around(&m);
    // Its -z axis is our y.
    assert!(b.max[2] < 17.0 && b.size()[0] > 14.0, "{b:?}");
    let mut m = open("wave.md5anim", MeshFormat::Md5);
    assert_eq!(names(&m), [""]);
    let b = around(&m);
    m.move_to(Some(0), 0.1);
    assert!((around(&m).size()[2] - b.size()[2]).abs() < 1.0);
    let m = open("walk.smd", MeshFormat::Smd);
    assert_eq!(names(&m), [""]);
    let mut m = open("wave.psa", MeshFormat::Psk);
    assert_eq!(names(&m), names(&open("wave.psk", MeshFormat::Psk)));
    // From one joint to the other, which goes a quarter round it.
    let b = around(&m);
    assert!(b.min[2] > 9.0 && b.max[2] < 16.0, "{b:?}");
    m.move_to(Some(0), 0.1);
    let c = around(&m);
    assert!((c.size()[0] - b.size()[2]).abs() < 1.0, "{b:?} {c:?}");
}

#[test]
fn damaged_files_are_harmless() {
    let kinds = [
        ("wave.md2", MeshFormat::Md2),
        ("lower.md3", MeshFormat::Md3),
        ("wave.mdl", MeshFormat::Mdl),
        ("half.mdl", MeshFormat::Valve),
        ("wave.smd", MeshFormat::Smd),
        ("wave.md5anim", MeshFormat::Md5),
        ("wave.iqm", MeshFormat::Iqm),
        ("wave.psk", MeshFormat::Psk),
        ("wave.psa", MeshFormat::Psk),
        ("wave.b3d", MeshFormat::B3d),
        ("wave.mdx", MeshFormat::Mdx),
        ("wave.ms3d", MeshFormat::Ms3d),
        ("source.mdl", MeshFormat::Valve),
        ("wave.bvh", MeshFormat::Bvh),
        ("wave.x", MeshFormat::DirectX),
    ];
    let mut seed = 7u32;
    for (name, format) in kinds {
        let d = Beside(name).read(name, 0).unwrap();
        for i in 0..400 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let mut b = d.clone();
            let at = (seed >> 8) as usize % b.len();
            b[at] = [0xFF, 0, 0x7F, b'9'][i % 4];
            if i % 16 == 0 {
                b.truncate(at);
            }
            if let Ok(mut m) = read(format, &b, &Beside(name), &Limits::default()) {
                let clips = m.motion.as_ref().map_or(0, |m| m.clips.len());
                for c in 0..clips.min(3) {
                    m.move_to(Some(c), 0.07);
                }
            }
        }
    }
}
