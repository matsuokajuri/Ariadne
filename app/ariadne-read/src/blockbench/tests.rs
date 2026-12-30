use specular_decode::specular_mesh::{Limits, MeshFormat, NoResolver, read};

use super::words::{Keys, molang};
use super::*;

fn picture(w: u32, h: u32) -> String {
    let data = (0..w * h).flat_map(|i| [i as u8 * 10, 0, 0, 255]).collect();
    let b = crate::office::draw::png(&Rgba { w, h, data }).unwrap();
    let own = base64::engine::general_purpose::STANDARD.encode(b);
    format!("data:image/png;base64,{own}")
}

fn model(version: &str) -> Value {
    json!({
        "meta": {"format_version": version, "model_format": "free", "box_uv": false},
        "name": "鸭子",
        "resolution": {"width": 16, "height": 16},
        "elements": [
            {"type": "cube", "uuid": "c", "name": "身子", "from": [0, 0, 0], "to": [16, 8, 4], "origin": [8, 0, 0],
             "rotation": [0, 90, 0], "faces": {
                "north": {"uv": [0, 0, 8, 8], "texture": 0, "rotation": 90},
                "up": {"uv": [0, 0, 16, 4], "texture": false},
                "down": {"uv": [0, 0, 16, 4], "texture": null}}},
            {"type": "mesh", "uuid": "m", "origin": [0, 16, 0], "vertices":
                {"a": [0, 0, 0], "b": [1, 1, 0], "c": [1, 0, 0], "d": [0, 1, 0]},
             "faces": {"f": {"vertices": ["a", "b", "c", "d"], "texture": 0,
                "uv": {"a": [0, 16], "b": [16, 0], "c": [16, 16], "d": [0, 0]}}}},
            {"type": "cube", "uuid": "h", "visibility": false, "from": [0, 0, 0], "to": [1, 1, 1]},
            {"type": "locator", "uuid": "l"},
        ],
        "outliner": [{"uuid": "g", "name": "头", "origin": [0, 8, 0], "rotation": [0, 0, 0], "children": ["m", "h", "l"]}, "c"],
        "textures": [{"id": "0", "uuid": "t", "name": "a.png", "uv_width": 16, "uv_height": 16, "source": picture(4, 4)}],
        "animations": [{"name": "走", "length": 1, "animators": {"g": {"name": "头", "keyframes": [
            {"channel": "position", "time": 0, "data_points": [{"x": "16", "y": "0", "z": "0"}]},
            {"channel": "position", "time": 1, "data_points": [{"x": "16", "y": "math.sin(query.anim_time * 90) * 16", "z": 0}]},
        ]}}}],
    })
}

#[test]
fn cubes_and_meshes() {
    for (version, way) in [("4.10", -1.0), ("5.0", 1.0)] {
        let v = model(version);
        let mut m = Maker::new(&v);
        let b = m.whole(&v);
        assert_eq!((m.shown, m.hidden, m.other), (2, 1, 0));
        let mesh = read(MeshFormat::Glb, &b, &NoResolver, &Limits::default()).unwrap();
        // 方块两面、网格一面，每面两个三角形。
        assert_eq!(mesh.triangle_count(), 6);
        let near = |p: V3, uv: [f32; 2]| {
            let uvs = mesh.uvs.as_ref().unwrap();
            let all = mesh.positions.iter().zip(uvs);
            all.into_iter().any(|(a, b)| {
                let p = a
                    .iter()
                    .zip(p)
                    .all(|(a, b)| (f64::from(*a) - b).abs() < 1e-5);
                p && b.iter().zip(uv).all(|(a, b)| (a - b).abs() < 1e-5)
            })
        };
        // 北面左上角在 x=16、y=8、z=0；绕 (8, 0, 0) 转九十度以后到了 z=-8。贴图转过九十度，
        // 这里是原来的左下角。
        assert!(
            near([0.5, 0.5, -0.5], [0.0, 0.5]),
            "{:?} {:?}",
            mesh.positions,
            mesh.uvs
        );
        assert!(near([0.0, 1.0, 0.0], [0.0, 1.0]));
        let motion = mesh.motion.as_ref().unwrap();
        assert_eq!(
            (&*motion.clips[0].name, motion.clips[0].length()),
            ("走", 1.0)
        );
        let reach = motion.reach(0, 30, &mesh.positions);
        let x = if way > 0.0 {
            reach.max[0]
        } else {
            reach.min[0]
        };
        assert!(
            (f64::from(x) - if way > 0.0 { 1.0625 } else { -1.0 }).abs() < 1e-4,
            "{x}"
        );
        let source = Source::from_vec("a.bbmodel", serde_json::to_vec(&v).unwrap());
        assert!(open(&Arc::new(source)).unwrap().is_ok());
    }
}

#[test]
fn boxes_unfold() {
    let e = json!({"uv_offset": [4, 2]});
    let all = unfolded(&e, [8.0, 8.0, 4.0]);
    assert_eq!(all[0], [8.0, 6.0, 16.0, 14.0]);
    assert_eq!(all[4], [16.0, 6.0, 8.0, 2.0]);
    let e = json!({"mirror_uv": true});
    let all = unfolded(&e, [8.0, 8.0, 4.0]);
    assert_eq!((all[0][0], all[0][2]), (12.0, 4.0));
    assert_eq!(all[1], [16.0, 4.0, 12.0, 12.0]);
    assert_eq!(rescaled([0.0, 45.0, 0.0])[1], 1.0);
}

#[test]
fn sums_in_words() {
    for (s, v) in [
        ("1 + 2 * -3", -5.0),
        ("math.cos(query.anim_time*180) * 2 - (4 / 2)", -4.0),
        ("math.clamp(q.anim_time, 0.2, 0.5) > 0.4 ? 7 : 8", 7.0),
        ("variable.foo + 1", 1.0),
        ("((((", 0.0),
        ("math.lerp(0, 10, 0.5", 5.0),
        ("1 / 0", 0.0),
    ] {
        assert!((molang(s, 1.0) - v).abs() < 1e-9, "{s}");
    }
    assert_eq!(molang(&"(".repeat(100_000), 0.0), 0.0);
}

#[test]
fn keys_in_between() {
    let key = |time: f64, how: &str, x: f64| {
        json!({"channel": "scale", "time": time, "interpolation": how, "data_points": [{"x": x}],
            "bezier_right_time": [0.5, 0.5, 0.5], "bezier_left_time": [-0.5, -0.5, -0.5]})
    };
    let at = |how: &str, t: f64| {
        let all = [key(0.0, how, 0.0), key(1.0, how, 1.0), key(2.0, how, 0.0)];
        Keys::new(&all, "scale", true).at(t)
    };
    assert_eq!(at("linear", 0.25), [0.25, 1.0, 1.0]);
    assert_eq!(at("step", 0.9)[0], 0.0);
    assert!((at("catmullrom", 0.5)[0] - 0.5625).abs() < 1e-9);
    assert!((at("bezier", 0.5)[0] - 0.5).abs() < 1e-6 && at("bezier", 0.1)[0] < 0.05);
    assert_eq!(at("linear", 9.0)[0], 0.0);
}
