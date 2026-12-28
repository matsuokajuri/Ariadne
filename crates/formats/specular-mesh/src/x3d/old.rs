//! VRML 1.0 and Open Inventor's text files: nodes stand one after the other and what one
//! sets (a place, a colour, points) holds for the shapes after it, until its separator
//! ends. Each shape is made into the newer kind of node, which [`super::geom`] draws.

use super::scene::{SNode, Val};
use super::{MAX_DEPTH, MAX_VISITS, Walk, rotation, scaling, transform_with, translate};
use crate::Result;
use crate::builder::Affine;
use crate::scenes::affine_rows;

/// Which of several values a part of a shape takes.
#[derive(Clone, Copy, PartialEq)]
enum Bind {
    Overall,
    Part,
    PartBy,
    Face,
    FaceBy,
    Vertex,
    VertexBy,
}

fn bind(name: &str, none: Bind) -> Bind {
    match name {
        "OVERALL" | "NONE" => Bind::Overall,
        "PER_PART" => Bind::Part,
        "PER_PART_INDEXED" => Bind::PartBy,
        "PER_FACE" => Bind::Face,
        "PER_FACE_INDEXED" => Bind::FaceBy,
        "PER_VERTEX" => Bind::Vertex,
        "PER_VERTEX_INDEXED" => Bind::VertexBy,
        _ => none,
    }
}

/// What holds for the next shape.
#[derive(Clone)]
pub(super) struct State {
    xf: Affine,
    coord: Option<u32>,
    normal: Option<u32>,
    uv: Option<u32>,
    texture: Option<u32>,
    /// Its transform.
    shift: Option<u32>,
    font: Option<u32>,
    diffuse: Vec<[f64; 3]>,
    clear: Vec<f64>,
    glow: [f64; 3],
    colours: Bind,
    normals: Option<Bind>,
    clockwise: bool,
    crease: f64,
    /// The appearance and colours made of these, once they are needed.
    look: Option<u32>,
    paint: Option<u32>,
}

impl State {
    pub fn new(xf: &Affine) -> State {
        State {
            xf: *xf,
            coord: None,
            normal: None,
            uv: None,
            texture: None,
            shift: None,
            font: None,
            diffuse: Vec::new(),
            clear: Vec::new(),
            glow: [0.0; 3],
            colours: Bind::Overall,
            normals: None,
            clockwise: false,
            crease: 0.5,
            look: None,
            paint: None,
        }
    }

    fn repaint(&mut self) {
        self.look = None;
        self.paint = None;
    }

    fn colour(&self, i: usize) -> [f64; 4] {
        let of = self.diffuse.get(i).or(self.diffuse.last());
        let [r, g, b] = of.copied().unwrap_or([0.8; 3]);
        let clear = self.clear.get(i).or(self.clear.last());
        [r, g, b, 1.0 - clear.copied().unwrap_or(0.0)]
    }
}

/// The corners of a shape's faces or lines, a −1 after each.
#[derive(Default)]
struct Corners {
    /// Point; place in the shape's index lists; count of corners before it.
    at: Vec<Option<(i64, usize, usize)>>,
    /// Face and part of each face.
    faces: Vec<(usize, usize)>,
}

impl Corners {
    fn face(&mut self, part: usize, corners: impl IntoIterator<Item = (i64, usize, usize)>) {
        self.at.extend(corners.into_iter().map(Some));
        self.at.push(None);
        self.faces.push((self.faces.len(), part));
    }

    /// Triangles of strips over the runs of a list; with `runs`, how long each is.
    fn strips(&mut self, runs: impl Iterator<Item = Vec<(i64, usize, usize)>>) {
        for (part, r) in runs.enumerate() {
            for (k, t) in r.windows(3).enumerate() {
                let t = match k % 2 {
                    0 => [t[0], t[1], t[2]],
                    _ => [t[1], t[0], t[2]],
                };
                self.face(part, t);
            }
        }
    }

    fn index(&self, of: impl Fn((i64, usize, usize), (usize, usize)) -> i64) -> Val {
        let mut face = 0;
        let list = self.at.iter().map(|c| match c {
            Some(c) => of(*c, self.faces[face]) as f64,
            None => {
                face += 1;
                -1.0
            }
        });
        Val::Nums(list.collect())
    }
}

impl Walk<'_> {
    fn made(&mut self, kind: &str, fields: Vec<(&str, Val)>) -> Result<u32> {
        self.scene.add(SNode {
            kind: kind.to_owned(),
            name: None,
            fields: (fields.into_iter())
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        })
    }

    fn old_all(&mut self, n: u32, st: &mut State, depth: usize) -> Result<()> {
        for k in self.scene.nodes(n, "children") {
            self.old(k, st, depth + 1)?;
        }
        Ok(())
    }

    pub(super) fn old(&mut self, n: u32, st: &mut State, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            self.skip("groups nested too deeply");
            return Ok(());
        }
        self.visits += 1;
        if self.visits > MAX_VISITS {
            self.skip("groups used too many times");
            return Ok(());
        }
        let sc = &self.scene;
        let word = |name: &str| sc.strings(n, name).concat();
        let kind = sc.kind(n).to_owned();
        match kind.as_str() {
            "Separator" | "WWWAnchor" | "Annotation" | "Selection" | "WWWButton" | "Array" => {
                self.old_all(n, &mut st.clone(), depth)?;
            }
            "TransformSeparator" => {
                let xf = st.xf;
                self.old_all(n, st, depth)?;
                st.xf = xf;
            }
            "Group" => self.old_all(n, st, depth)?,
            "Switch" => {
                let kids = sc.nodes(n, "children");
                match sc.num(n, "whichChild", -1.0) as i64 {
                    -3 => self.old_all(n, st, depth)?,
                    i => {
                        let k = usize::try_from(i).ok().and_then(|i| kids.get(i));
                        if let Some(&k) = k {
                            self.old(k, st, depth + 1)?;
                        }
                    }
                }
            }
            "LOD" | "LevelOfDetail" => {
                if let Some(&k) = sc.nodes(n, "children").first() {
                    self.old(k, &mut st.clone(), depth + 1)?;
                }
            }
            "Transform" => st.xf = st.xf.then_after(&transform_with(sc, n, "scaleFactor")),
            "Translation" => {
                let t = sc.vec(n, "translation", [0.0; 3]);
                st.xf = st.xf.then_after(&translate(t));
            }
            "Rotation" => {
                let r = sc.vec(n, "rotation", [0.0, 0.0, 1.0, 0.0]);
                st.xf = st.xf.then_after(&rotation(r));
            }
            "RotationXYZ" => {
                let a = sc.num(n, "angle", 0.0);
                let r = match word("axis").as_str() {
                    "Y" => [0.0, 1.0, 0.0, a],
                    "Z" => [0.0, 0.0, 1.0, a],
                    _ => [1.0, 0.0, 0.0, a],
                };
                st.xf = st.xf.then_after(&rotation(r));
            }
            "Scale" => {
                let s = sc.vec(n, "scaleFactor", [1.0; 3]);
                st.xf = st.xf.then_after(&scaling(s));
            }
            "MatrixTransform" => {
                if let Some(m) = sc.nums(n, "matrix").first_chunk::<16>() {
                    st.xf = st.xf.then_after(&affine_rows(&m.map(|v| v as f32)));
                }
            }
            "Material" => {
                let list = |name: &str| sc.nums(n, name).as_chunks::<3>().0.to_vec();
                st.diffuse = list("diffuseColor");
                st.glow = list("emissiveColor").first().copied().unwrap_or([0.0; 3]);
                st.clear = sc.nums(n, "transparency");
                // Shapes that only give off light say so with no colours of their own.
                if st.diffuse.is_empty() && sc.field(n, "diffuseColor").is_some() {
                    st.diffuse = list("emissiveColor");
                }
                st.repaint();
            }
            "BaseColor" => {
                st.diffuse = sc.nums(n, "rgb").as_chunks::<3>().0.to_vec();
                st.repaint();
            }
            "PackedColor" => {
                let own = sc.ints(n, "orderedRGBA");
                let own = if own.is_empty() {
                    sc.ints(n, "rgba")
                } else {
                    own
                };
                st.packed(&own);
            }
            "MaterialBinding" => st.colours = bind(&word("value"), Bind::Overall),
            "NormalBinding" => {
                st.normals = match word("value").as_str() {
                    "DEFAULT" | "" => None,
                    v => Some(bind(v, Bind::VertexBy)),
                };
            }
            "Coordinate3" | "Coordinate" => {
                "Coordinate".clone_into(&mut self.scene.nodes[n as usize].kind);
                st.coord = Some(n);
            }
            "Normal" => st.normal = Some(n),
            "TextureCoordinate2" | "TextureCoordinate" => {
                "TextureCoordinate".clone_into(&mut self.scene.nodes[n as usize].kind);
                st.uv = Some(n);
            }
            "Texture2" => {
                let (file, image) = (word("filename"), sc.nums(n, "image"));
                st.texture = if !file.is_empty() {
                    let url = Val::Strs(vec![file.replace('\\', "/")]);
                    Some(self.made("ImageTexture", vec![("url", url)])?)
                } else if image.len() > 3 {
                    Some(self.made("PixelTexture", vec![("image", Val::Nums(image))])?)
                } else {
                    None
                };
                st.look = None;
            }
            "Texture2Transform" => {
                let own = [
                    ("translation", "translation"),
                    ("rotation", "rotation"),
                    ("scale", "scaleFactor"),
                    ("center", "center"),
                ];
                let own = (own.iter())
                    .map(|(new, old)| (*new, Val::Nums(sc.nums(n, old))))
                    .collect();
                st.shift = Some(self.made("TextureTransform", own)?);
                st.look = None;
            }
            "ShapeHints" => {
                st.clockwise = word("vertexOrdering") == "CLOCKWISE";
                st.crease = sc.num(n, "creaseAngle", 0.5);
            }
            "FontStyle" | "Font" => st.font = Some(n),
            "WWWInline" | "File" => {
                let url = Val::Strs(sc.strings(n, "name"));
                let node = self.made("Inline", vec![("url", url)])?;
                self.inline(node, &st.xf, depth)?;
            }
            _ => return self.old_shape(n, &kind, st),
        }
        Ok(())
    }

    fn appearance(&mut self, st: &mut State) -> Result<u32> {
        if let Some(l) = st.look {
            return Ok(l);
        }
        let [r, g, b, a] = st.colour(0);
        let own = vec![
            ("diffuseColor", Val::Nums(vec![r, g, b])),
            ("emissiveColor", Val::Nums(st.glow.to_vec())),
            ("transparency", Val::Nums(vec![1.0 - a])),
        ];
        let m = self.made("Material", own)?;
        let mut own = vec![("material", Val::Nodes(vec![m]))];
        own.extend(st.texture.map(|t| ("texture", Val::Nodes(vec![t]))));
        own.extend(st.shift.map(|t| ("textureTransform", Val::Nodes(vec![t]))));
        let look = self.made("Appearance", own)?;
        st.look = Some(look);
        Ok(look)
    }

    /// Draws a node that is a shape; others are left out.
    fn old_shape(&mut self, n: u32, kind: &str, st: &mut State) -> Result<()> {
        let sc = &self.scene;
        let num = |name: &str, none: f64| Val::Nums(vec![sc.num(n, name, none)]);
        let parts = || {
            let p = sc.strings(n, "parts").concat();
            move |part: &str| Val::Bool(p.is_empty() || p.contains("ALL") || p.contains(part))
        };
        let simple = match kind {
            "Cube" => {
                let size = ["width", "height", "depth"].map(|k| sc.num(n, k, 2.0));
                Some(("Box", vec![("size", Val::Nums(size.to_vec()))]))
            }
            "Sphere" => Some(("Sphere", vec![("radius", num("radius", 1.0))])),
            "Cone" => {
                let has = parts();
                let own = vec![
                    ("bottomRadius", num("bottomRadius", 1.0)),
                    ("height", num("height", 2.0)),
                    ("side", has("SIDES")),
                    ("bottom", has("BOTTOM")),
                ];
                Some(("Cone", own))
            }
            "Cylinder" => {
                let has = parts();
                let own = vec![
                    ("radius", num("radius", 1.0)),
                    ("height", num("height", 2.0)),
                    ("side", has("SIDES")),
                    ("top", has("TOP")),
                    ("bottom", has("BOTTOM")),
                ];
                Some(("Cylinder", own))
            }
            "AsciiText" | "Text3" | "Text2" => return self.old_text(n, st),
            _ => None,
        };
        if let Some((kind, own)) = simple {
            let look = self.appearance(st)?;
            return self.old_draw(kind, own, look, &st.xf);
        }
        // Inventor 2.1 puts points and all else of a shape in one node.
        let mut own;
        let st = match self.scene.node(n, "vertexProperty") {
            Some(p) => {
                own = st.clone();
                self.properties(p, &mut own)?;
                &mut own
            }
            None => st,
        };
        let sc = &self.scene;
        let Some(coord) = st.coord else {
            return Ok(());
        };
        let index = sc.ints(n, "coordIndex");
        let total = sc.nums(coord, "point").len() / 3;
        let start = usize::try_from(sc.num(n, "startIndex", 0.0) as i64).unwrap_or(0);
        // Runs one after the other, as long as the node says; −1 is what is left.
        let runs = |field: &str| {
            let (mut at, mut seq) = (start, 0);
            let mut all = sc.ints(n, field);
            if all.is_empty() {
                all.push(-1);
            }
            all.into_iter().map_while(move |c| {
                let left = total.checked_sub(at).filter(|l| *l > 0)?;
                let c = usize::try_from(c).map_or(left, |c| c.min(left));
                let run = (0..c).map(|k| ((at + k) as i64, seq + k, seq + k));
                let run: Vec<_> = run.collect();
                (at, seq) = (at + c, seq + c);
                Some(run)
            })
        };
        // Those of an index list, which −1 ends.
        let listed = || {
            let mut seq = 0;
            let mut raw = 0;
            index.split(|i| *i < 0).map(move |r| {
                let run: Vec<_> = (r.iter().enumerate())
                    .map(|(k, i)| (*i, raw + k, seq + k))
                    .collect();
                raw += r.len() + 1;
                seq += r.len();
                run
            })
        };
        let mut c = Corners::default();
        let mut lines = false;
        match kind {
            "IndexedFaceSet" => {
                for (i, r) in listed().filter(|r| !r.is_empty()).enumerate() {
                    c.face(i, r);
                }
            }
            "IndexedLineSet" => {
                lines = true;
                for (i, r) in listed().filter(|r| !r.is_empty()).enumerate() {
                    c.face(i, r);
                }
            }
            "IndexedTriangleStripSet" => c.strips(listed().filter(|r| !r.is_empty())),
            "FaceSet" => {
                for (i, r) in runs("numVertices").enumerate() {
                    c.face(i, r);
                }
            }
            "LineSet" => {
                lines = true;
                for (i, r) in runs("numVertices").enumerate() {
                    c.face(i, r);
                }
            }
            "TriangleStripSet" => c.strips(runs("numVertices")),
            "QuadMesh" => {
                let of = |f: &str| usize::try_from(sc.num(n, f, 1.0) as i64).unwrap_or(0);
                let (rows, wide) = (of("verticesPerColumn"), of("verticesPerRow"));
                if rows.saturating_mul(wide) > total.saturating_sub(start) {
                    return Ok(());
                }
                for r in 1..rows {
                    for k in 1..wide {
                        let one = |r: usize, k: usize| {
                            let i = r * wide + k;
                            ((start + i) as i64, i, i)
                        };
                        let four = [one(r - 1, k - 1), one(r, k - 1), one(r, k), one(r - 1, k)];
                        c.face(r - 1, four);
                    }
                }
            }
            "PointSet" => {
                let run = runs("numPoints").next().unwrap_or_default();
                return self.old_points(coord, &run, st);
            }
            "IndexedNurbsSurface" | "NurbsSurface" | "IndexedNurbsCurve" | "NurbsCurve" => {
                self.skip("NURBS surfaces are not shown");
                return Ok(());
            }
            _ => return Ok(()),
        }
        if c.faces.is_empty() {
            return Ok(());
        }
        let by_index = kind.starts_with("Indexed");
        let choose = |bind: Bind, list: &[i64]| {
            let listed = |i: usize| list.get(i).copied();
            c.index(|(point, raw, seq), (face, part)| match bind {
                Bind::Overall => 0,
                Bind::Part => part as i64,
                Bind::PartBy => listed(part).unwrap_or(part as i64),
                Bind::Face => face as i64,
                Bind::FaceBy => listed(face).unwrap_or(face as i64),
                Bind::Vertex => seq as i64,
                Bind::VertexBy if !by_index => seq as i64,
                // With no list of its own it goes by the points.
                Bind::VertexBy if list.len() < 2 => point,
                Bind::VertexBy => listed(raw).unwrap_or(point),
            })
        };
        let mut own = vec![
            ("coord", Val::Nodes(vec![coord])),
            ("coordIndex", c.index(|(point, ..), _| point)),
            ("ccw", Val::Bool(!st.clockwise)),
            ("creaseAngle", Val::Nums(vec![st.crease])),
        ];
        if let Some(v) = st
            .normal
            .filter(|_| !lines && st.normals != Some(Bind::Overall))
        {
            let b = st.normals.unwrap_or(Bind::VertexBy);
            own.push(("normal", Val::Nodes(vec![v])));
            own.push(("normalIndex", choose(b, &sc.ints(n, "normalIndex"))));
        }
        if let Some(v) = st.uv.filter(|_| st.texture.is_some()) {
            let list = sc.ints(n, "textureCoordIndex");
            own.push(("texCoord", Val::Nodes(vec![v])));
            own.push(("texCoordIndex", choose(Bind::VertexBy, &list)));
        }
        let colours = st.colours != Bind::Overall && st.diffuse.len() > 1;
        if colours {
            let list = sc.ints(n, "materialIndex");
            own.push(("colorIndex", choose(st.colours, &list)));
            own.push(("color", Val::Nodes(vec![self.palette(st)?])));
        }
        let look = self.appearance(st)?;
        let kind = if lines {
            "IndexedLineSet"
        } else {
            "IndexedFaceSet"
        };
        self.old_draw(kind, own, look, &st.xf)
    }

    /// All colours of the material as a node.
    fn palette(&mut self, st: &mut State) -> Result<u32> {
        if let Some(p) = st.paint {
            return Ok(p);
        }
        let all = (0..st.diffuse.len()).flat_map(|i| st.colour(i)).collect();
        let p = self.made("ColorRGBA", vec![("color", Val::Nums(all))])?;
        st.paint = Some(p);
        Ok(p)
    }

    fn old_points(
        &mut self,
        coord: u32,
        run: &[(i64, usize, usize)],
        st: &mut State,
    ) -> Result<()> {
        let all = self.scene.nums(coord, "point");
        let all = all.as_chunks::<3>().0;
        let own = run.iter().filter_map(|(i, ..)| all.get(*i as usize));
        let own = Val::Nums(own.flatten().copied().collect());
        let mut fields = Vec::new();
        if st.colours != Bind::Overall && st.diffuse.len() > 1 {
            let c = (0..run.len()).flat_map(|i| st.colour(i)).collect();
            let c = self.made("ColorRGBA", vec![("color", Val::Nums(c))])?;
            fields.push(("color", Val::Nodes(vec![c])));
        }
        let look = self.appearance(st)?;
        let c = self.made("Coordinate", vec![("point", own)])?;
        fields.push(("coord", Val::Nodes(vec![c])));
        self.old_draw("PointSet", fields, look, &st.xf)
    }

    fn old_text(&mut self, n: u32, st: &mut State) -> Result<()> {
        let look = self.appearance(st)?;
        let sc = &self.scene;
        let f = st.font.unwrap_or(u32::MAX);
        let mut family = sc.strings(f, "family");
        family.extend(sc.strings(f, "name"));
        let justify = match sc.strings(n, "justification").concat().as_str() {
            "CENTER" => "MIDDLE",
            "RIGHT" => "END",
            _ => "BEGIN",
        };
        let own = vec![
            ("size", Val::Nums(vec![sc.num(f, "size", 10.0)])),
            ("spacing", Val::Nums(vec![sc.num(n, "spacing", 1.0)])),
            ("family", Val::Strs(family)),
            ("style", Val::Strs(sc.strings(f, "style"))),
            ("justify", Val::Strs(vec![justify.to_owned()])),
        ];
        let own_text = vec![
            ("string", Val::Strs(sc.strings(n, "string"))),
            ("length", Val::Nums(sc.nums(n, "width"))),
        ];
        let style = self.made("FontStyle", own)?;
        let mut own = own_text;
        own.push(("fontStyle", Val::Nodes(vec![style])));
        self.old_draw("Text", own, look, &st.xf)
    }

    /// Draws one shape; its nodes are not kept.
    fn old_draw(
        &mut self,
        kind: &str,
        own: Vec<(&str, Val)>,
        look: u32,
        xf: &Affine,
    ) -> Result<()> {
        let from = self.scene.nodes.len();
        let g = self.made(kind, own)?;
        let own = vec![
            ("geometry", Val::Nodes(vec![g])),
            ("appearance", Val::Nodes(vec![look])),
        ];
        let s = self.made("Shape", own)?;
        self.shape(s, xf)?;
        self.scene.nodes.truncate(from);
        Ok(())
    }

    fn properties(&mut self, p: u32, st: &mut State) -> Result<()> {
        let sc = &self.scene;
        let word = |name: &str| sc.strings(p, name).concat();
        let (colours, normals) = (word("materialBinding"), word("normalBinding"));
        let packed = sc.ints(p, "orderedRGBA");
        for (field, kind, to) in [
            ("vertex", "Coordinate", "point"),
            ("normal", "Normal", "vector"),
            ("texCoord", "TextureCoordinate", "point"),
        ] {
            let own = self.scene.nums(p, field);
            if own.is_empty() {
                continue;
            }
            let node = Some(self.made(kind, vec![(to, Val::Nums(own))])?);
            match field {
                "vertex" => st.coord = node,
                "normal" => st.normal = node,
                _ => st.uv = node,
            }
        }
        if !packed.is_empty() {
            st.packed(&packed);
            st.colours = bind(&colours, Bind::Overall);
        }
        if !normals.is_empty() {
            st.normals = Some(bind(&normals, Bind::VertexBy));
        }
        Ok(())
    }
}

impl State {
    /// Colours as 0xrrggbbaa.
    fn packed(&mut self, own: &[i64]) {
        let part = |v: i64, by: u32| ((v >> by) & 0xff) as f64 / 255.0;
        self.diffuse = (own.iter())
            .map(|v| [part(*v, 24), part(*v, 16), part(*v, 8)])
            .collect();
        self.clear = own.iter().map(|v| 1.0 - part(*v, 0)).collect();
        self.repaint();
    }
}
