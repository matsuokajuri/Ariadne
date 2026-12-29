//! Entities → nodes: shapes in the coordinates of their space (model, paper or a block
//! definition), with layer/colour/lineweight/linetype still symbolic (BYLAYER, BYBLOCK) so
//! a block can be instantiated under different references.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use specular_vector::{
    Color, FontSpec, HAlign, LW_DEFAULT, Layer, Linetype, Lineweight, Paragraph, Picture,
    PictureKind, Shape, Span, TextBlock, VAlign, VectorScene,
};

use crate::dim::{self, DimStyle};
use crate::doc::{BlockDef, Ent, Header};
use crate::emit;
use crate::geom::{self, M3, Spline, V3};
use crate::hatch::{self, PatternLine};
use crate::text::{self, Decoder};
use crate::tokens::Group;
use crate::{Limits, aci};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ColorSpec {
    ByLayer,
    ByBlock,
    Is(Color),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LwSpec {
    ByLayer,
    ByBlock,
    Is(Lineweight),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LtSpec {
    ByLayer,
    ByBlock,
    Continuous,
    Is(u32),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Props {
    pub layer: u32,
    pub color: ColorSpec,
    pub lw: LwSpec,
    pub lt: LtSpec,
    pub lt_scale: f64,
    pub handle: u64,
    /// Its hyperlink, one of [`Builder::links`].
    pub link: Option<u32>,
}

/// A paper-space viewport as stored.
#[derive(Clone, Debug)]
pub(crate) struct VpDef {
    pub paper: Rect,
    pub transform: Affine,
    pub frozen: Vec<u32>,
    /// Index into [`Builder::views`]; `None` looks straight down.
    pub view: Option<u32>,
    pub clip: Option<u64>,
}

pub(crate) enum Node {
    Draw {
        props: Props,
        shapes: Vec<Shape>,
    },
    Insert {
        props: Props,
        block: usize,
        xfs: Vec<Affine>,
        attribs: Vec<Node>,
    },
    /// XLINE (both ways) or RAY: clipped to the sheet's extents once they are known.
    Infinite {
        props: Props,
        origin: Point,
        dir: Vec2,
        ray: bool,
    },
    Viewport(Box<VpDef>),
}

/// Where the entities being converted live.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Space {
    /// Model or paper space: ATTDEFs show their tag.
    Top,
    /// A block definition: only constant ATTDEFs show (their value).
    Block,
}

pub(crate) struct Builder<'a> {
    pub limits: &'a Limits,
    pub header: &'a Header,
    pub dec: Decoder,
    pub layers: Vec<Layer>,
    layer_map: HashMap<String, u32>,
    layer_cache: HashMap<&'a [u8], u32>,
    layer_handles: HashMap<u64, u32>,
    pub linetypes: Vec<Linetype>,
    lt_map: HashMap<String, u32>,
    pub fonts: Vec<FontSpec>,
    font_map: HashMap<String, u32>,
    dims: HashMap<String, DimStyle>,
    /// Block name (lower case) → index, and each block's base point.
    pub block_map: HashMap<String, usize>,
    pub block_bases: Vec<V3>,
    pub counts: HashMap<String, u64>,
    pub warnings: Vec<String>,
    /// Addresses of hyperlinks.
    pub links: Vec<String>,
    /// The pictures' files, by the handle of their definition.
    pub pictures: HashMap<u64, Arc<Picture>>,
    /// The blocks, each converted when it was read, and after them the copies in references
    /// that are turned out of the plan view.
    pub templates: Vec<Vec<Node>>,
    pub blocks: Rc<Vec<BlockDef<'a>>>,
    /// The directions viewports look from, other than straight down.
    pub views: Vec<M3>,
    /// What turns the coordinates being read out of the plan view: such a reference, or such
    /// a view.
    pub at: Option<M3>,
    /// The blocks it is inside of, and the entities converted there so far.
    inside: Vec<usize>,
    turned: usize,
    /// Hatch segments generated so far ([`hatch::MAX_TOTAL`]).
    hatched: usize,
    /// INSERT array cells so far ([`MAX_ARRAY_CELLS`]).
    array_cells: u64,
}

/// INSERT array cells a file may declare in all (each is a transform kept per insert).
const MAX_ARRAY_CELLS: u64 = 1_000_000;
/// The block flag of an external reference.
pub(crate) const XREF: i64 = 4;
/// Letters of a text along an arc.
const MAX_ARC_TEXT: usize = 2000;

fn lower(s: &str) -> String {
    s.to_lowercase()
}

impl<'a> Builder<'a> {
    pub fn new(limits: &'a Limits, header: &'a Header, dec: Decoder) -> Builder<'a> {
        Builder {
            limits,
            header,
            dec,
            layers: Vec::new(),
            layer_map: HashMap::new(),
            layer_cache: HashMap::new(),
            layer_handles: HashMap::new(),
            linetypes: Vec::new(),
            lt_map: HashMap::new(),
            fonts: Vec::new(),
            font_map: HashMap::new(),
            dims: HashMap::new(),
            block_map: HashMap::new(),
            block_bases: Vec::new(),
            counts: HashMap::new(),
            warnings: Vec::new(),
            links: Vec::new(),
            pictures: HashMap::new(),
            templates: Vec::new(),
            blocks: Rc::default(),
            views: Vec::new(),
            at: None,
            inside: Vec::new(),
            turned: 0,
            hatched: 0,
            array_cells: 0,
        }
    }

    pub fn warn(&mut self, w: impl Into<String>) {
        let w = w.into();
        if !self.warnings.contains(&w) && self.warnings.len() < 200 {
            self.warnings.push(w);
        }
    }

    // ------------------------------------------------------------------------- tables

    pub fn linetype_table(&mut self, ents: &[Ent<'a>]) {
        for e in ents {
            if !e.is("LTYPE") {
                continue;
            }
            let name = self.dec.decode(e.s(2));
            if name.is_empty() || self.lt_map.contains_key(&lower(&name)) {
                continue;
            }
            let pattern: Vec<f64> =
                e.g.iter()
                    .filter(|g| g.code == 49)
                    .map(|g| g.f64())
                    .take(64)
                    .collect();
            let idx = self.linetypes.len() as u32;
            self.lt_map.insert(lower(&name), idx);
            self.linetypes.push(Linetype {
                name,
                description: self.dec.decode(e.s(3)),
                pattern,
            });
        }
    }

    fn linetype_named(&mut self, name: &[u8]) -> LtSpec {
        if name.is_empty() || name.eq_ignore_ascii_case(b"BYLAYER") {
            return LtSpec::ByLayer;
        }
        if name.eq_ignore_ascii_case(b"BYBLOCK") {
            return LtSpec::ByBlock;
        }
        if name.eq_ignore_ascii_case(b"CONTINUOUS") {
            return LtSpec::Continuous;
        }
        let n = lower(&self.dec.decode(name));
        match self.lt_map.get(&n) {
            Some(&i) if !self.linetypes[i as usize].continuous() => LtSpec::Is(i),
            Some(_) => LtSpec::Continuous,
            None => {
                self.warn(format!("linetype {n} is not defined"));
                LtSpec::Continuous
            }
        }
    }

    pub fn layer_table(&mut self, ents: &[Ent<'a>]) {
        for e in ents {
            if !e.is("LAYER") {
                continue;
            }
            let name = self.dec.decode(e.s(2));
            if self.layer_map.contains_key(&lower(&name)) {
                continue;
            }
            let c = e.i(62, 7);
            let color = match e.get(420) {
                Some(g) => aci::true_color(g.i64()),
                None => aci::color(c.abs()),
            };
            let linetype = match self.linetype_named(e.s(6)) {
                LtSpec::Is(i) => Some(i),
                _ => None,
            };
            let lw = match e.i(370, -3) {
                v if v < 0 => LW_DEFAULT,
                v => v.min(211) as Lineweight,
            };
            let idx = self.layers.len() as u32;
            self.layer_map.insert(lower(&name), idx);
            if e.has(5) {
                self.layer_handles.insert(e.handle(), idx);
            }
            self.layers.push(Layer {
                name,
                generated: None,
                color,
                linetype,
                lineweight: lw,
                on: c >= 0,
                frozen: e.i(70, 0) & 1 != 0,
                plot: e.i(290, 1) != 0,
                items: 0,
            });
        }
        self.layer_index("0");
    }

    /// The layer named `name`, created (visible, foreground, continuous) when the table
    /// does not define it.
    pub fn layer_index(&mut self, name: &str) -> u32 {
        let k = lower(name);
        if let Some(&i) = self.layer_map.get(&k) {
            return i;
        }
        let idx = self.layers.len() as u32;
        self.layer_map.insert(k, idx);
        self.layers.push(Layer {
            name: name.to_string(),
            generated: None,
            color: Color::Foreground,
            linetype: None,
            lineweight: LW_DEFAULT,
            on: true,
            frozen: false,
            plot: true,
            items: 0,
        });
        idx
    }

    fn layer_of(&mut self, raw: &'a [u8]) -> u32 {
        if let Some(&i) = self.layer_cache.get(raw) {
            return i;
        }
        let name = self.dec.decode(raw);
        let name = if name.is_empty() { "0".into() } else { name };
        let i = self.layer_index(&name);
        self.layer_cache.insert(raw, i);
        i
    }

    pub fn layer0(&mut self) -> u32 {
        self.layer_index("0")
    }

    pub fn style_table(&mut self, ents: &[Ent<'a>]) {
        for e in ents {
            if !e.is("STYLE") {
                continue;
            }
            let name = self.dec.decode(e.s(2));
            if name.is_empty() || self.font_map.contains_key(&lower(&name)) {
                continue;
            }
            // Extended data of the ACAD application: TrueType family and bold/italic flags.
            let mut family = None;
            let mut flags = 0i64;
            let mut app = false;
            for g in e.all.iter().filter(|g| g.code >= 1000) {
                match g.code {
                    1001 => app = g.is("ACAD"),
                    1000 if app && family.is_none() => {
                        let f = self.dec.decode(g.tbytes());
                        if !f.is_empty() {
                            family = Some(f);
                        }
                    }
                    1071 if app => flags = g.i64(),
                    _ => {}
                }
            }
            let idx = self.fonts.len() as u32;
            self.font_map.insert(lower(&name), idx);
            let wf = e.f(41, 1.0);
            self.fonts.push(FontSpec {
                style: name,
                file: self.dec.decode(e.s(3)),
                family,
                bold: flags & 0x0200_0000 != 0,
                italic: flags & 0x0100_0000 != 0,
                width_factor: if wf > 0.0 { wf } else { 1.0 },
                oblique: e.f(50, 0.0),
                bigfont: self.dec.decode(e.s(4)),
                shx: None,
            });
        }
        if self.fonts.is_empty() {
            self.font_map.insert("standard".into(), 0);
            self.fonts.push(FontSpec {
                style: "Standard".into(),
                file: "txt".into(),
                family: None,
                bold: false,
                italic: false,
                width_factor: 1.0,
                oblique: 0.0,
                bigfont: String::new(),
                shx: None,
            });
        }
    }

    fn font_of(&mut self, raw: &[u8]) -> u32 {
        if raw.is_empty() {
            return self.font_map.get("standard").copied().unwrap_or(0);
        }
        let n = lower(&self.dec.decode(raw));
        self.font_map
            .get(&n)
            .or_else(|| self.font_map.get("standard"))
            .copied()
            .unwrap_or(0)
    }

    // ------------------------------------------------------------------------- entities

    fn props(&mut self, e: &Ent<'a>) -> Props {
        let layer = self.layer_of(e.s(8));
        let color = if let Some(g) = e.get(420) {
            ColorSpec::Is(aci::true_color(g.i64()))
        } else {
            match e.i(62, 256) {
                0 => ColorSpec::ByBlock,
                256 => ColorSpec::ByLayer,
                c => ColorSpec::Is(aci::color(c.abs())),
            }
        };
        let lw = match e.i(370, -1) {
            -1 => LwSpec::ByLayer,
            -2 => LwSpec::ByBlock,
            v if v < 0 => LwSpec::Is(LW_DEFAULT),
            v => LwSpec::Is(v.min(211) as Lineweight),
        };
        let lt = self.linetype_named(e.s(6));
        let s = e.f(48, 1.0);
        Props {
            layer,
            color,
            lw,
            lt,
            lt_scale: if s > 0.0 { s } else { 1.0 },
            handle: e.handle(),
            link: self.link_of(e),
        }
    }

    /// The hyperlink of an entity: extended data of the PE_URL application, the address,
    /// then what is shown for it and a place inside the document.
    fn link_of(&mut self, e: &Ent<'a>) -> Option<u32> {
        let data = e.all.iter().skip(e.g.len());
        let own = data
            .skip_while(|g| !(g.code == 1001 && g.is("PE_URL")))
            .skip(1)
            .take_while(|g| g.code != 1001);
        let mut said = own.filter(|g| g.code == 1000).map(|g| g.tbytes());
        let mut to = self.dec.decode(said.next()?).trim().to_owned();
        if let Some(place) = said.nth(1).map(|p| self.dec.decode(p))
            && !place.trim().is_empty()
        {
            to = format!("{to}#{}", place.trim().trim_start_matches('#'));
        }
        if to.is_empty() {
            return None;
        }
        self.links.push(to);
        Some(self.links.len() as u32 - 1)
    }

    fn count(&mut self, ty: &[u8]) {
        let name = String::from_utf8_lossy(ty).to_ascii_uppercase();
        *self.counts.entry(name).or_insert(0) += 1;
    }

    /// Converts and counts a list of records.
    pub fn convert_all(&mut self, ents: &[Ent<'a>], space: Space) -> Vec<Node> {
        let mut out = Vec::new();
        for e in ents {
            if self.at.is_none() {
                self.count(e.ty);
                for s in &e.subs {
                    if !(e.is("POLYLINE") && s.is("VERTEX") || e.is("INSERT") && s.is("ATTRIB")) {
                        self.count(s.ty);
                    }
                }
            }
            if e.i(60, 0) == 1 {
                continue;
            }
            if let Some(n) = self.convert(e, space) {
                out.push(n);
            }
        }
        out
    }

    fn draw(&mut self, e: &Ent<'a>, shapes: Vec<Shape>) -> Option<Node> {
        if shapes.is_empty() {
            return None;
        }
        Some(Node::Draw {
            props: self.props(e),
            shapes,
        })
    }

    /// A point in the plan view.
    fn seen(&self, p: V3) -> Point {
        self.at.map_or(p, |m| m.point(p)).xy().to_point()
    }

    /// A direction in the plan view.
    fn along(&self, v: V3) -> Vec2 {
        self.at.map_or(v, |m| m.vector(v)).xy()
    }

    /// The plane of extrusion `n` raised by `elev`, in the plan view.
    fn plane(&self, n: V3, elev: f64) -> Affine {
        match self.at {
            Some(m) => (m * M3::ocs(n, elev)).plan(),
            None => geom::ocs(n, elev),
        }
    }

    fn stroke(path: BezPath) -> Shape {
        Shape::Stroke {
            path,
            weight: 0,
            dash: None,
        }
    }

    fn convert(&mut self, e: &Ent<'a>, space: Space) -> Option<Node> {
        let ty = String::from_utf8_lossy(e.ty).to_ascii_uppercase();
        match ty.as_str() {
            "LINE" => {
                let mut p = BezPath::new();
                p.move_to(self.seen(e.p3(10)));
                p.line_to(self.seen(e.p3(11)));
                self.draw(e, vec![Self::stroke(p)])
            }
            "POINT" => self.draw(e, vec![Shape::Point(self.seen(e.p3(10)))]),
            "CIRCLE" => {
                let r = e.f(40, 0.0);
                if r <= 0.0 {
                    return None;
                }
                let o = self.plane(e.extrusion(), e.f(30, 0.0));
                let mut p = geom::ellipse(e.p2(10), Vec2::new(r, 0.0), Vec2::new(0.0, r));
                p.apply_affine(o);
                self.draw(e, vec![Self::stroke(p)])
            }
            "ARC" => {
                let r = e.f(40, 0.0);
                if r <= 0.0 {
                    return None;
                }
                let a0 = e.f(50, 0.0).to_radians();
                let sweep = ccw_sweep(a0, e.f(51, 360.0).to_radians());
                let mut p = BezPath::new();
                geom::ellipse_arc(
                    &mut p,
                    e.p2(10),
                    Vec2::new(r, 0.0),
                    Vec2::new(0.0, r),
                    a0,
                    sweep,
                    true,
                );
                p.apply_affine(self.plane(e.extrusion(), e.f(30, 0.0)));
                self.draw(e, vec![Self::stroke(p)])
            }
            "ELLIPSE" => {
                let c = self.seen(e.p3(10));
                let m = e.p3(11);
                let n = e.extrusion().norm().unwrap_or(V3::Z);
                let minor = self.along(n.cross(m)) * e.f(40, 1.0);
                let major = self.along(m);
                let s = e.f(41, 0.0);
                let en = e.f(42, std::f64::consts::TAU);
                let sweep = ccw_sweep(s, en);
                let mut p = BezPath::new();
                geom::ellipse_arc(&mut p, c, major, minor, s, sweep, true);
                if (sweep - std::f64::consts::TAU).abs() < 1e-9 {
                    p.close_path();
                }
                self.draw(e, vec![Self::stroke(p)])
            }
            "LWPOLYLINE" => {
                let shapes = self.lwpolyline(e);
                self.draw(e, shapes)
            }
            "POLYLINE" => {
                let shapes = self.polyline(e);
                self.draw(e, shapes)
            }
            "SPLINE" | "HELIX" => {
                let p = self.spline(e)?;
                self.draw(e, vec![Self::stroke(p)])
            }
            "TEXT" => {
                let t = self.text(e, TextKind::Text, None)?;
                self.draw(e, vec![Shape::Text(Box::new(t))])
            }
            "ATTRIB" => {
                if e.i(70, 0) & 1 != 0 {
                    return None;
                }
                let t = self.text(e, TextKind::Attrib, None)?;
                self.draw(e, vec![Shape::Text(Box::new(t))])
            }
            "ATTDEF" => {
                let flags = e.i(70, 0);
                if flags & 1 != 0 {
                    return None;
                }
                let content = match space {
                    Space::Top => e.s(2),
                    Space::Block if flags & 2 != 0 => e.s(1),
                    Space::Block => return None,
                };
                let t = self.text(e, TextKind::Attrib, Some(content))?;
                self.draw(e, vec![Shape::Text(Box::new(t))])
            }
            "MTEXT" => {
                let t = self.mtext(e)?;
                self.draw(e, vec![Shape::Text(Box::new(t))])
            }
            "INSERT" => self.insert(e, space),
            "DIMENSION" | "ARC_DIMENSION" | "LARGE_RADIAL_DIMENSION" if self.pictured(e) => {
                self.block_ref(e, e.s(2), vec![M3::ocs(e.extrusion(), 0.0)], "DIMENSION")
            }
            "DIMENSION" => {
                let shapes = self.dimension(e);
                if shapes.is_none() {
                    self.warn("a dimension was not drawn: the file has no picture of it");
                }
                let place = self.plane(V3::Z, 0.0);
                let on = |s: &Shape| emit::moved(s, place);
                self.draw(e, shapes?.iter().map(on).collect())
            }
            "ARC_DIMENSION" | "LARGE_RADIAL_DIMENSION" => {
                self.warn("a dimension was not drawn: the file has no picture of it");
                None
            }
            "ACAD_TABLE" => {
                // The table's look is its anonymous *T block, placed like an INSERT.
                let end =
                    e.g.iter()
                        .position(|g| g.code == 100 && g.is("AcDbTable"))
                        .unwrap_or(e.g.len());
                let head = Ent {
                    ty: e.ty,
                    g: &e.g[..end],
                    all: &e.g[..end],
                    subs: Vec::new(),
                };
                self.insert(&head, space)
            }
            "SOLID" | "TRACE" => {
                let o = self.plane(e.extrusion(), e.f(30, 0.0));
                let (a, b, c) = (e.p2(10), e.p2(11), e.p2(12));
                let d = if e.has(13) { e.p2(13) } else { c };
                let mut p = BezPath::new();
                p.move_to(a);
                p.line_to(b);
                p.line_to(d);
                p.line_to(c);
                p.close_path();
                p.apply_affine(o);
                self.draw(
                    e,
                    vec![Shape::Fill {
                        path: p,
                        even_odd: false,
                    }],
                )
            }
            "3DFACE" => {
                let pts = [10, 11, 12, 13].map(|c| self.seen(e.p3(c)));
                let hidden = e.i(70, 0);
                let mut p = BezPath::new();
                for i in 0..4 {
                    if hidden & (1 << i) != 0 {
                        continue;
                    }
                    let (a, b) = (pts[i], pts[(i + 1) % 4]);
                    if a != b {
                        p.move_to(a);
                        p.line_to(b);
                    }
                }
                if p.elements().is_empty() {
                    return None;
                }
                self.draw(e, vec![Self::stroke(p)])
            }
            "HATCH" | "MPOLYGON" => {
                let (shapes, color) = self.hatch(e);
                let mut node = self.draw(e, shapes)?;
                if let (Some(c), Node::Draw { props, .. }) = (color, &mut node) {
                    props.color = ColorSpec::Is(c);
                }
                Some(node)
            }
            "LEADER" => {
                let shapes = self.leader(e);
                self.draw(e, shapes)
            }
            "MLEADER" | "MULTILEADER" => {
                let shapes = self.mleader(e);
                self.draw(e, shapes)
            }
            "WIPEOUT" => {
                let p = self.wipeout(e)?;
                let mut node = self.draw(
                    e,
                    vec![Shape::Fill {
                        path: p,
                        even_odd: false,
                    }],
                )?;
                if let Node::Draw { props, .. } = &mut node {
                    props.color = ColorSpec::Is(Color::Background);
                }
                Some(node)
            }
            "XLINE" | "RAY" => {
                let dir = self.along(e.p3(11));
                if dir.hypot() < 1e-12 {
                    return None;
                }
                Some(Node::Infinite {
                    props: self.props(e),
                    origin: self.seen(e.p3(10)),
                    dir,
                    ray: ty == "RAY",
                })
            }
            "IMAGE" => {
                // The picture lives in another file.
                let path = self.image_frame(e)?;
                // Switched off in the drawing: its frame only.
                if e.i(70, 1) & 1 == 0 {
                    return self.draw(e, vec![Self::stroke(path)]);
                }
                let known = e.get(340).and_then(|g| self.pictures.get(&g.handle()));
                let picture = known.cloned().unwrap_or_default();
                let (ins, size) = (self.seen(e.p3(10)), e.p2(13));
                let u = self.along(e.p3(11)) * size.x;
                let v = self.along(e.p3(12)) * size.y;
                let corner = ins + v;
                let fade = e.f(283, 0.0).clamp(0.0, 100.0);
                self.draw(
                    e,
                    vec![Shape::Picture {
                        path,
                        picture,
                        to: Affine::new([u.x, u.y, -v.x, -v.y, corner.x, corner.y]),
                        opacity: (255.0 - fade * 2.55).round() as u8,
                    }],
                )
            }
            "PDFUNDERLAY" => {
                const ON: i64 = 2;
                const CLIP_INSIDE: i64 = 16;
                let flags = e.i(280, ON);
                if flags & ON == 0 {
                    return None;
                }
                let to = self.plane(e.extrusion(), e.f(30, 0.0))
                    * Affine::translate(e.p2(10).to_vec2())
                    * Affine::rotate(e.f(50, 0.0).to_radians())
                    * Affine::scale_non_uniform(e.f(41, 1.0), e.f(42, 1.0));
                let mut clip: Vec<Point> = Self::points(e, 11)
                    .iter()
                    .map(|p| p.xy().to_point())
                    .collect();
                if let [a, b] = clip[..] {
                    clip = vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)];
                }
                let mut path = BezPath::new();
                if clip.len() > 2 && flags & CLIP_INSIDE == 0 {
                    path.move_to(clip[0]);
                    clip[1..].iter().for_each(|p| path.line_to(*p));
                    path.close_path();
                    path.apply_affine(to);
                }
                let known = e.get(340).and_then(|g| self.pictures.get(&g.handle()));
                let Some(picture) = known.cloned() else {
                    self.warn("PDFUNDERLAY entities are not drawn");
                    return None;
                };
                let fade = e.f(282, 0.0).clamp(0.0, 100.0);
                self.draw(
                    e,
                    vec![Shape::Picture {
                        path,
                        picture,
                        to,
                        opacity: (255.0 - fade * 2.55).round() as u8,
                    }],
                )
            }
            "OLE2FRAME" => {
                let area = Rect::from_points(e.p2(10), e.p2(11));
                let data = Self::chunks(e);
                if area.area() <= 0.0 || data.is_empty() {
                    self.warn("OLE2FRAME entities are not drawn");
                    return None;
                }
                let mut picture = Picture::embedded(data);
                picture.kind = PictureKind::Object;
                let place = self.plane(V3::Z, e.f(30, 0.0));
                self.draw(
                    e,
                    vec![Shape::Picture {
                        path: place * area.to_path(0.1),
                        picture: Arc::new(picture),
                        to: place
                            * Affine::translate((area.x0, area.y1))
                            * Affine::scale_non_uniform(area.width(), -area.height()),
                        opacity: 255,
                    }],
                )
            }
            "MESH" => {
                let p = self.mesh(e)?;
                self.draw(e, vec![Self::stroke(p)])
            }
            "ARCALIGNEDTEXT" => {
                let shapes = self.arc_text(e);
                self.draw(e, shapes)
            }
            // Its text, unless that is a file's name (flag 1 not set) or a DIESEL expression.
            "RTEXT" => {
                if e.i(70, 0) & 1 == 0 || e.s(1).windows(2).any(|w| w == b"$(") {
                    self.warn("RTEXT entities are not drawn");
                    return None;
                }
                let t = self.text(e, TextKind::Text, None)?;
                self.draw(e, vec![Shape::Text(Box::new(t))])
            }
            "VIEWPORT" => self.viewport(e),
            "SEQEND" | "VERTEX" | "ENDBLK" => None,
            other => {
                self.warn(format!("{other} entities are not drawn"));
                None
            }
        }
    }

    // --------------------------------------------------------------------- polylines

    fn lwpolyline(&mut self, e: &Ent<'a>) -> Vec<Shape> {
        let mut verts: Vec<(Point, f64, f64, f64)> = Vec::new();
        let cw = e.f(43, 0.0);
        let mut x = None;
        for g in e.g {
            match g.code {
                10 => x = Some(g.f64()),
                20 => {
                    if let Some(x) = x.take()
                        && verts.len() < self.limits.max_points
                    {
                        verts.push((Point::new(x, g.f64()), cw, cw, 0.0));
                    }
                }
                40 => {
                    if let Some(v) = verts.last_mut() {
                        v.1 = g.f64();
                    }
                }
                41 => {
                    if let Some(v) = verts.last_mut() {
                        v.2 = g.f64();
                    }
                }
                42 => {
                    if let Some(v) = verts.last_mut() {
                        v.3 = g.f64();
                    }
                }
                _ => {}
            }
        }
        if verts.len() >= self.limits.max_points {
            self.warn("a polyline was cut at the point limit");
        }
        let closed = e.i(70, 0) & 1 != 0;
        let o = self.plane(e.extrusion(), e.f(38, 0.0));
        poly_shapes(&verts, closed, o)
    }

    fn polyline(&mut self, e: &Ent<'a>) -> Vec<Shape> {
        let flags = e.i(70, 0);
        let vs: Vec<&Ent<'a>> = e.subs.iter().filter(|s| s.is("VERTEX")).collect();
        if flags & 64 != 0 {
            // Polyface mesh: position vertices, then faces of up to four 1-based indices
            // (negative: invisible edge).
            let pos: Vec<Point> = vs
                .iter()
                .filter(|v| v.i(70, 0) & 64 != 0)
                .map(|v| self.seen(v.p3(10)))
                .collect();
            let mut p = BezPath::new();
            for f in vs.iter().filter(|v| v.i(70, 0) & 192 == 128) {
                let idx: Vec<i64> = (71..=74).map(|c| f.i(c, 0)).filter(|&i| i != 0).collect();
                for k in 0..idx.len() {
                    let a = idx[k];
                    let b = idx[(k + 1) % idx.len()];
                    if a < 0 {
                        continue;
                    }
                    let pa = pos.get((a.unsigned_abs() as usize).wrapping_sub(1));
                    let pb = pos.get((b.unsigned_abs() as usize).wrapping_sub(1));
                    if let (Some(&pa), Some(&pb)) = (pa, pb) {
                        p.move_to(pa);
                        p.line_to(pb);
                    }
                }
            }
            return if p.elements().is_empty() {
                vec![]
            } else {
                vec![Self::stroke(p)]
            };
        }
        if flags & 16 != 0 {
            // Polygon mesh: M rows of N vertices.
            let m = e.i(71, 0).max(0) as usize;
            let n = e.i(72, 0).max(0) as usize;
            let pts: Vec<Point> = vs.iter().map(|v| self.seen(v.p3(10))).collect();
            if m == 0 || n == 0 || m.saturating_mul(n) > pts.len() {
                return vec![];
            }
            let mut p = BezPath::new();
            let (mc, nc) = (flags & 1 != 0, flags & 32 != 0);
            for i in 0..m {
                p.move_to(pts[i * n]);
                for j in 1..n {
                    p.line_to(pts[i * n + j]);
                }
                if nc {
                    p.close_path();
                }
            }
            for j in 0..n {
                p.move_to(pts[j]);
                for i in 1..m {
                    p.line_to(pts[i * n + j]);
                }
                if mc {
                    p.close_path();
                }
            }
            return vec![Self::stroke(p)];
        }
        let is3d = flags & 8 != 0;
        let (dw0, dw1) = (e.f(40, 0.0), e.f(41, 0.0));
        let fitted = flags & 6 != 0;
        let verts: Vec<(Point, f64, f64, f64)> = vs
            .iter()
            .filter(|v| !(fitted && v.i(70, 0) & 16 != 0))
            .take(self.limits.max_points)
            .map(|v| {
                (
                    if is3d { self.seen(v.p3(10)) } else { v.p2(10) },
                    v.f(40, dw0),
                    v.f(41, dw1),
                    if is3d { 0.0 } else { v.f(42, 0.0) },
                )
            })
            .collect();
        let o = if is3d {
            Affine::IDENTITY
        } else {
            self.plane(e.extrusion(), e.f(30, 0.0))
        };
        poly_shapes(&verts, flags & 1 != 0, o)
    }

    // ------------------------------------------------------------------------ splines

    fn spline(&mut self, e: &Ent<'a>) -> Option<BezPath> {
        let mut knots = Vec::new();
        let mut weights = Vec::new();
        let mut ctrl = Vec::new();
        let mut fit = Vec::new();
        let mut ends = [None::<V3>; 2];
        let mut seen = false;
        for g in e.g {
            match g.code {
                100 if g.is("AcDbSpline") => seen = true,
                100 if seen && !g.is("AcDbEntity") => break,
                40 => knots.push(g.f64()),
                41 => weights.push(g.f64()),
                10 | 20 | 30 => gather(&mut ctrl, g),
                11 | 21 | 31 => gather(&mut fit, g),
                12 | 13 => ends[g.code as usize - 12] = Some(V3::new(g.f64(), 0.0, 0.0)),
                22 | 23 | 32 | 33 => {
                    if let Some(t) = &mut ends[(g.code % 10) as usize - 2] {
                        *(if g.code < 30 { &mut t.y } else { &mut t.z }) = g.f64();
                    }
                }
                _ => {}
            }
            if ctrl.len() > self.limits.max_points || knots.len() > self.limits.max_points {
                self.warn("a spline was skipped at the point limit");
                return None;
            }
        }
        let ctrl: Vec<Point> = ctrl.into_iter().map(|p| self.seen(p)).collect();
        let fit: Vec<Point> = fit.into_iter().map(|p| self.seen(p)).collect();
        let [t0, t1] = ends.map(|t| t.map(|t| self.along(t)));
        let degree = e.i(71, 3).clamp(1, 32) as usize;
        if !ctrl.is_empty() {
            let s = Spline {
                degree,
                knots,
                ctrl,
                weights,
            };
            if let Some(p) = s.to_path(self.limits.max_points) {
                return Some(p);
            }
            if fit.len() < 2 {
                // Inconsistent knots: fall back to the control polygon.
                self.warn("a spline with inconsistent knots is drawn as its control polygon");
                let mut p = BezPath::new();
                for (i, &q) in s.ctrl.iter().enumerate() {
                    if i == 0 {
                        p.move_to(q);
                    } else {
                        p.line_to(q);
                    }
                }
                return (s.ctrl.len() >= 2).then_some(p);
            }
        }
        if fit.len() >= 2 {
            let mut p = geom::through_points(&fit, t0, t1);
            if e.i(70, 0) & 1 != 0 {
                p.close_path();
            }
            return Some(p);
        }
        None
    }

    // -------------------------------------------------------------------------- text

    /// The dimension styles, each on top of the header's variables.
    pub fn dim_table(&mut self, ents: &[Ent<'a>]) {
        for e in ents.iter().filter(|e| e.is("DIMSTYLE")) {
            let mut s = self.header.dims.clone();
            for g in e.g {
                s.set(g.code, g);
            }
            self.dims.insert(lower(&self.dec.decode(e.s(2))), s);
        }
    }

    /// Whether the file holds the picture of a dimension.
    fn pictured(&self, e: &Ent<'a>) -> bool {
        self.block_map
            .contains_key(&lower(&self.dec.decode(e.s(2))))
    }

    fn dimension(&mut self, e: &Ent<'a>) -> Option<Vec<Shape>> {
        let name = lower(&self.dec.decode(e.s(3)));
        let style = self.dims.get(&name).unwrap_or(&self.header.dims).clone();
        let mut font = self.style_span(e, 1.0);
        // Its 41 and 51 are something else.
        let f = self.fonts.get(font.font as usize);
        font.width_factor = f.map_or(1.0, |f| f.width_factor);
        font.oblique = f.map_or(0.0, |f| f.oblique);
        dim::shapes(e, &style, font, |b| self.dec.decode(b))
    }

    fn style_span(&mut self, e: &Ent<'a>, height: f64) -> Span {
        let font = self.font_of(e.s(7));
        let fs = self.fonts.get(font as usize).cloned().unwrap_or_default();
        let mut sp = Span::new("", font, height);
        let wf = e.f(41, fs.width_factor);
        sp.width_factor = if wf > 0.0 { wf } else { 1.0 };
        sp.oblique = e.f(51, fs.oblique);
        sp
    }

    fn text(&mut self, e: &Ent<'a>, kind: TextKind, content: Option<&[u8]>) -> Option<TextBlock> {
        let raw = content.unwrap_or_else(|| e.get(1).map_or(&b""[..], |g| g.bytes()));
        let s = self.dec.decode(raw);
        if s.trim().is_empty() {
            return None;
        }
        let h = e.f(40, 0.0);
        let h = if h > 0.0 { h } else { 1.0 };
        let base = self.style_span(e, h);
        let spans = text::single_line(&s, &base);
        let ha = e.i(72, 0);
        let va = match kind {
            TextKind::Text => e.i(73, 0),
            TextKind::Attrib => e.i(74, 0),
        };
        let (halign, valign) = match ha {
            1 => (HAlign::Center, valign_of(va)),
            2 => (HAlign::Right, valign_of(va)),
            3 | 5 => (HAlign::Fit, VAlign::Baseline),
            4 => (HAlign::Center, VAlign::Middle),
            _ => (HAlign::Left, valign_of(va)),
        };
        let p10 = e.p2(10);
        let p11 = if e.has(11) { e.p2(11) } else { p10 };
        let mut rot = e.f(50, 0.0).to_radians();
        let mut fit = None;
        let anchor = if halign == HAlign::Fit {
            let d = p11 - p10;
            if d.hypot() > 1e-12 {
                rot = d.atan2();
                fit = Some((d.hypot(), ha == 3));
            }
            p10
        } else if ha == 0 && va == 0 {
            p10
        } else {
            p11
        };
        let mirror = e.i(71, 0);
        let mx = if mirror & 2 != 0 { -1.0 } else { 1.0 };
        let my = if mirror & 4 != 0 { -1.0 } else { 1.0 };
        let transform = self.plane(e.extrusion(), e.f(30, 0.0))
            * Affine::translate(anchor.to_vec2())
            * Affine::rotate(rot)
            * Affine::scale_non_uniform(mx, my);
        Some(TextBlock {
            transform,
            halign: if fit.is_none() && halign == HAlign::Fit {
                HAlign::Left
            } else {
                halign
            },
            valign,
            wrap: 0.0,
            fit,
            line_spacing: 1.0,
            paragraphs: vec![Paragraph { spans, align: None }],
        })
    }

    /// ARCALIGNEDTEXT (Express Tools): letter by letter along an arc, as wide as such letters
    /// mostly are, for the font is not known here.
    fn arc_text(&mut self, e: &Ent<'a>) -> Vec<Shape> {
        let s = self.dec.decode(e.s(1));
        let (radius, height) = (e.f(40, 0.0), e.f(42, 0.0));
        let mut letters: Vec<char> = s.chars().take(MAX_ARC_TEXT).collect();
        if !(radius > 0.0 && height > 0.0) || s.trim().is_empty() {
            return Vec::new();
        }
        if e.i(70, 0) == 1 {
            letters.reverse();
        }
        let factor = e.f(41, 1.0);
        let factor = if factor > 0.0 { factor } else { 1.0 };
        let mut span = self.style_span(e, height);
        span.width_factor = factor;
        span.oblique = 0.0;
        span.bold = e.i(74, 0) == 1;
        span.italic = e.i(75, 0) == 1;
        span.underline = e.i(76, 0) == 1;
        span.family = (e.i(79, 0) == 0)
            .then(|| self.dec.decode(e.s(2)))
            .filter(|f| !f.is_empty());
        let advance = |c: &char| {
            let em = match c {
                'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.4,
                'm' | 'w' | 'M' | 'W' | '@' => 1.2,
                c if *c >= '\u{2E80}' => 1.4,
                _ => 0.8,
            };
            em * height * factor
        };
        let widths: Vec<f64> = letters.iter().map(advance).collect();
        // The text is on the arc's outer side (73: 1), feet towards the centre (71: 2), or not.
        let outer = e.i(73, 1) != 2;
        let feet_in = e.i(71, 2) != 1;
        let off = e.f(44, 0.0);
        let foot = match (outer, feet_in) {
            (true, true) => radius + off,
            (true, false) => radius + off + height,
            (false, true) => radius - off - height,
            (false, false) => radius - off,
        };
        if foot.abs() < 1e-9 {
            return Vec::new();
        }
        // Angles run against the reading direction when the feet are at the centre's side.
        let turn = if feet_in { -1.0 } else { 1.0 };
        let (from, to) = (e.f(50, 0.0).to_radians(), e.f(51, 0.0).to_radians());
        let sweep = ccw_sweep(from, to);
        let (left, right) = (e.f(46, 0.0) / foot, e.f(45, 0.0) / foot);
        let start = if feet_in { from + sweep } else { from };
        let room = sweep - left - right;
        let count = widths.len();
        let spacing = e.f(43, 0.0);
        let total = (widths.iter().sum::<f64>() + spacing * (count - 1) as f64) / foot;
        let (mut at, gap) = match e.i(72, 1) {
            2 => (left, spacing / foot),
            3 => (sweep - right - total, spacing / foot),
            4 => (left + (room - total) / 2.0, spacing / foot),
            _ if count > 1 => {
                let bare = widths.iter().sum::<f64>() / foot;
                (left, (room - bare) / (count - 1) as f64)
            }
            _ => (left + (room - total) / 2.0, 0.0),
        };
        let place = self.plane(e.extrusion(), e.f(30, 0.0)) * Affine::translate(e.p2(10).to_vec2());
        let mut out = Vec::new();
        for (c, w) in letters.iter().zip(widths) {
            let mid = start + turn * (at + w / foot / 2.0);
            at += w / foot + gap;
            if c.is_whitespace() {
                continue;
            }
            let mut span = span.clone();
            span.text = c.to_string();
            let upright = std::f64::consts::FRAC_PI_2 * if feet_in { -1.0 } else { 1.0 };
            out.push(Shape::Text(Box::new(TextBlock {
                transform: place
                    * Affine::translate(Vec2::from_angle(mid) * foot)
                    * Affine::rotate(mid + upright),
                halign: HAlign::Center,
                valign: VAlign::Baseline,
                wrap: 0.0,
                fit: None,
                line_spacing: 1.0,
                paragraphs: vec![Paragraph {
                    spans: vec![span],
                    align: None,
                }],
            })));
        }
        out
    }

    fn mtext(&mut self, e: &Ent<'a>) -> Option<TextBlock> {
        let mut raw: Vec<u8> = Vec::new();
        for g in e.g.iter().filter(|g| g.code == 3) {
            raw.extend_from_slice(g.bytes());
        }
        if let Some(g) = e.get(1) {
            raw.extend_from_slice(g.bytes());
        }
        let s = self.dec.decode(&raw);
        if s.trim().is_empty() {
            return None;
        }
        let h = e.f(40, 0.0);
        let h = if h > 0.0 { h } else { 1.0 };
        let mut base = self.style_span(e, h);
        base.width_factor = self
            .fonts
            .get(base.font as usize)
            .map_or(1.0, |f| f.width_factor);
        base.oblique = self
            .fonts
            .get(base.font as usize)
            .map_or(0.0, |f| f.oblique);
        let paragraphs = text::mtext(&s, &base);
        let attach = e.i(71, 1).clamp(1, 9);
        let halign = match (attach - 1) % 3 {
            0 => HAlign::Left,
            1 => HAlign::Center,
            _ => HAlign::Right,
        };
        let valign = match (attach - 1) / 3 {
            0 => VAlign::Top,
            1 => VAlign::Middle,
            _ => VAlign::Bottom,
        };
        let n = e.extrusion().norm().unwrap_or(V3::Z);
        let x = if e.has(11) { e.p3(11).norm() } else { None };
        let x = x.unwrap_or_else(|| {
            let r = e.f(50, 0.0).to_radians();
            let (ax, ay) = geom::ocs_axes(n);
            V3::new(
                ax.x * r.cos() + ay.x * r.sin(),
                ax.y * r.cos() + ay.y * r.sin(),
                ax.z * r.cos() + ay.z * r.sin(),
            )
        });
        let y = n.cross(x).norm().unwrap_or(V3::new(-x.y, x.x, 0.0));
        let (x, y, ins) = (self.along(x), self.along(y), self.seen(e.p3(10)));
        let spacing = e.f(44, 1.0);
        Some(TextBlock {
            transform: Affine::new([x.x, x.y, y.x, y.y, ins.x, ins.y]),
            halign,
            valign,
            wrap: e.f(41, 0.0).max(0.0),
            fit: None,
            line_spacing: if spacing > 0.0 { spacing } else { 1.0 },
            paragraphs,
        })
    }

    // ---------------------------------------------------------------------- blocks

    fn insert(&mut self, e: &Ent<'a>, space: Space) -> Option<Node> {
        let name = e.s(2);
        let key = lower(&self.dec.decode(name));
        let Some(&block) = self.block_map.get(&key) else {
            self.warn(format!("block {key} is not defined"));
            return None;
        };
        let base = self.block_bases[block];
        let (sx, sy) = (e.f(41, 1.0), e.f(42, 1.0));
        let rot = e.f(50, 0.0).to_radians();
        let mut cols = e.i(70, 1).max(1) as u64;
        let mut rows = e.i(71, 1).max(1) as u64;
        let max = self.limits.max_array.max(1) as u64;
        if cols.saturating_mul(rows) > max {
            self.warn(format!("an INSERT array was cut to {max} copies"));
            cols = cols.min(max);
            rows = rows.min(max / cols).max(1);
        }
        // Arrays share one budget per file: each cell is a transform kept with the insert.
        self.array_cells += cols * rows;
        if self.array_cells > MAX_ARRAY_CELLS {
            self.warn("INSERT arrays past the limit were drawn once");
            cols = 1;
            rows = 1;
        }
        let (cs, rs) = (e.f(44, 0.0), e.f(45, 0.0));
        let head = M3::ocs(e.extrusion(), 0.0)
            * M3::translate(e.p3(10))
            * M3::from_affine(Affine::rotate(rot));
        let tail =
            M3::scale(sx, sy, e.f(43, 1.0)) * M3::translate(V3::new(-base.x, -base.y, -base.z));
        let mut xfs = Vec::with_capacity((rows * cols) as usize);
        for r in 0..rows {
            for c in 0..cols {
                let cell = V3::new(c as f64 * cs, r as f64 * rs, 0.0);
                xfs.push(head * M3::translate(cell) * tail);
            }
        }
        let attribs = if e.subs.is_empty() {
            Vec::new()
        } else {
            e.subs
                .iter()
                .filter(|s| s.is("ATTRIB") && s.i(60, 0) != 1)
                .filter_map(|s| self.convert(s, space))
                .collect()
        };
        Some(self.placed(e, block, xfs, attribs))
    }

    /// A block at `xfs`. Where these turn it out of the plan view, its entities are read again
    /// for each, as what they look like from there depends on their heights.
    fn placed(&mut self, e: &Ent<'a>, block: usize, xfs: Vec<M3>, attribs: Vec<Node>) -> Node {
        let props = self.props(e);
        let blocks = Rc::clone(&self.blocks);
        // Of a drawing referred to only the plan view is known.
        let plan = blocks[block].flags & XREF != 0;
        if plan || self.at.is_none() && xfs.iter().all(M3::is_flat) {
            let at = self.at.unwrap_or(M3::IDENTITY);
            return Node::Insert {
                props,
                block,
                xfs: xfs.into_iter().map(|x| (at * x).plan()).collect(),
                attribs,
            };
        }
        let mut nodes = Vec::new();
        if self.inside.contains(&block) {
            self.warn("a block that contains itself was drawn once");
        } else if self.inside.len() as u32 >= self.limits.max_depth {
            self.warn("blocks nested too deeply were not drawn");
        } else {
            self.inside.push(block);
            let before = self.at;
            for x in xfs {
                self.turned += blocks[block].ents.len() + 1;
                if self.turned > self.limits.max_items {
                    self.warn("too many turned blocks: only some are drawn");
                    break;
                }
                self.at = Some(before.map_or(x, |m| m * x));
                nodes.extend(self.convert_all(&blocks[block].ents, Space::Block));
            }
            self.at = before;
            self.inside.pop();
        }
        self.templates.push(nodes);
        Node::Insert {
            props,
            block: self.templates.len() - 1,
            xfs: vec![Affine::IDENTITY],
            attribs,
        }
    }

    fn block_ref(&mut self, e: &Ent<'a>, name: &[u8], xfs: Vec<M3>, what: &str) -> Option<Node> {
        if name.is_empty() {
            return None;
        }
        let key = lower(&self.dec.decode(name));
        let Some(&block) = self.block_map.get(&key) else {
            self.warn(format!("{what} block {key} is not defined"));
            return None;
        };
        Some(self.placed(e, block, xfs, Vec::new()))
    }

    // ------------------------------------------------------------------------ hatch

    fn hatch(&mut self, e: &Ent<'a>) -> (Vec<Shape>, Option<Color>) {
        let g = e.g;
        let mut c = Cursor { g, i: 0 };
        // Up to the boundary path count.
        let mut elevation = 0.0;
        let mut solid = false;
        while let Some(x) = c.peek() {
            match x.code {
                30 => elevation = x.f64(),
                70 => solid = x.i64() & 1 != 0,
                91 => break,
                _ => {}
            }
            c.i += 1;
        }
        let n_paths = c.take(91).map_or(0, |x| x.i64()).clamp(0, 100_000) as usize;
        let mut paths: Vec<BezPath> = Vec::new();
        let mut points = 0usize;
        for _ in 0..n_paths {
            // Find the next path's flags.
            while let Some(x) = c.peek() {
                if x.code == 92 || x.code == 75 || x.code == 76 {
                    break;
                }
                c.i += 1;
            }
            let Some(flags) = c.take(92) else { break };
            let path = if flags.i64() & 2 != 0 {
                hatch_polyline(&mut c)
            } else {
                hatch_edges(&mut c, self.limits.max_points)
            };
            if let Some(p) = path {
                points += p.elements().len();
                paths.push(p);
            }
            if points > self.limits.max_points {
                self.warn("a hatch boundary was cut at the point limit");
                break;
            }
            if let Some(n) = c.take(97) {
                for _ in 0..n.i64().clamp(0, 1_000_000) {
                    if c.take(330).is_none() {
                        break;
                    }
                }
            }
        }
        // Pattern lines and gradient after the boundaries.
        let mut lines: Vec<PatternLine> = Vec::new();
        let mut gradient = false;
        let mut grad_color = None;
        let rest = &g[c.i.min(g.len())..];
        let mut k = 0;
        while k < rest.len() {
            let x = &rest[k];
            match x.code {
                53 => {
                    let mut l = PatternLine {
                        angle: x.f64().to_radians(),
                        base: Point::ZERO,
                        offset: Vec2::ZERO,
                        dashes: Vec::new(),
                    };
                    let mut j = k + 1;
                    while j < rest.len() {
                        let y = &rest[j];
                        match y.code {
                            43 => l.base.x = y.f64(),
                            44 => l.base.y = y.f64(),
                            45 => l.offset.x = y.f64(),
                            46 => l.offset.y = y.f64(),
                            79 => {}
                            49 => {
                                if l.dashes.len() < 64 {
                                    l.dashes.push(y.f64())
                                }
                            }
                            _ => break,
                        }
                        j += 1;
                    }
                    lines.push(l);
                    k = j;
                    continue;
                }
                450 => gradient = x.i64() != 0,
                421 if gradient && grad_color.is_none() => {
                    grad_color = Some(aci::true_color(x.i64()))
                }
                _ => {}
            }
            k += 1;
        }
        if paths.is_empty() {
            return (Vec::new(), None);
        }
        let o = self.plane(e.extrusion(), elevation);
        if solid || gradient || lines.is_empty() {
            if !solid && !gradient {
                // A pattern without line data: nothing to draw.
                return (Vec::new(), None);
            }
            let mut all = BezPath::new();
            for p in &paths {
                all.extend(p.iter());
            }
            all.apply_affine(o);
            return (
                vec![Shape::Fill {
                    path: all,
                    even_odd: true,
                }],
                if gradient { grad_color } else { None },
            );
        }
        let bounds = paths
            .iter()
            .map(|p| p.bounding_box())
            .reduce(|a, b| a.union(b))
            .unwrap_or(Rect::ZERO);
        let tol = (bounds.width().max(bounds.height()) * 1e-4).max(1e-9);
        let segs = hatch::segments(&paths, tol);
        // Each hatch is capped, and the file's hatches share one budget.
        let cap = self
            .limits
            .max_points
            .min(200_000)
            .min(hatch::MAX_TOTAL.saturating_sub(self.hatched));
        let (mut p, cut) = hatch::pattern(&segs, bounds, &lines, cap);
        self.hatched += p.elements().len();
        if cut {
            self.warn("a hatch pattern was cut at the segment limit");
        }
        if p.elements().is_empty() {
            return (Vec::new(), None);
        }
        p.apply_affine(o);
        (vec![Self::stroke(p)], None)
    }

    // ---------------------------------------------------------------- leaders etc.

    fn arrow_size(&self) -> f64 {
        self.header.dimasz * self.header.dimscale
    }

    fn leader(&mut self, e: &Ent<'a>) -> Vec<Shape> {
        let pts: Vec<Point> = Self::points(e, 10)
            .into_iter()
            .map(|p| self.seen(p))
            .collect();
        if pts.len() < 2 {
            return vec![];
        }
        let mut p = BezPath::new();
        p.move_to(pts[0]);
        for &q in &pts[1..] {
            p.line_to(q);
        }
        let mut out = vec![Self::stroke(p)];
        if e.i(71, 1) != 0
            && let Some(a) = arrow(pts[0], pts[1], self.arrow_size())
        {
            out.push(a);
        }
        out
    }

    fn mleader(&mut self, e: &Ent<'a>) -> Vec<Shape> {
        let mut out = Vec::new();
        let mut depth = 0; // 1 context, 2 leader, 3 leader line
        let mut line: Vec<V3> = Vec::new();
        let mut landing: Option<V3> = None;
        let mut dogleg = (ZERO, 0.0);
        let mut arrow_size = self.arrow_size();
        let mut text_h = 0.0;
        let mut text_at: Option<V3> = None;
        let mut text_dir = V3::new(1.0, 0.0, 0.0);
        let mut content: Option<&[u8]> = None;
        // Per leader: its vertices, the landing point, and the dogleg (direction, length).
        type Leader = (Vec<V3>, Option<V3>, (V3, f64));
        let mut leaders: Vec<Leader> = Vec::new();
        let mut lines_of_leader: Vec<Vec<V3>> = Vec::new();
        for g in e.all {
            match (g.code, depth) {
                (300, _) => depth = 1,
                (302, _) => {
                    depth = 2;
                    landing = None;
                    dogleg = (ZERO, 0.0);
                    lines_of_leader.clear();
                }
                (304, d) if g.is("LEADER_LINE{") && d >= 2 => {
                    depth = 3;
                    line.clear();
                }
                (305, 3) => {
                    lines_of_leader.push(std::mem::take(&mut line));
                    depth = 2;
                }
                (303, 2) => {
                    for l in lines_of_leader.drain(..) {
                        leaders.push((l, landing, dogleg));
                    }
                    depth = 1;
                }
                (301, _) => depth = 0,
                (10 | 20 | 30, 3) => gather(&mut line, g),
                (10, 2) => landing = Some(V3::new(g.f64(), 0.0, 0.0)),
                (20 | 30, 2) => {
                    if let Some(p) = &mut landing {
                        *(if g.code == 20 { &mut p.y } else { &mut p.z }) = g.f64();
                    }
                }
                (11, 2) => dogleg.0.x = g.f64(),
                (21, 2) => dogleg.0.y = g.f64(),
                (31, 2) => dogleg.0.z = g.f64(),
                (40, 2) => dogleg.1 = g.f64(),
                (140, 1) => {
                    if g.f64() > 0.0 {
                        arrow_size = g.f64()
                    }
                }
                (41, 1) => text_h = g.f64(),
                (12, 1) => text_at = Some(V3::new(g.f64(), 0.0, 0.0)),
                (22 | 32, 1) => {
                    if let Some(p) = &mut text_at {
                        *(if g.code == 22 { &mut p.y } else { &mut p.z }) = g.f64();
                    }
                }
                (13, 1) => text_dir.x = g.f64(),
                (23, 1) => text_dir.y = g.f64(),
                (33, 1) => text_dir.z = g.f64(),
                (304, 1) => content = Some(g.bytes()),
                _ => {}
            }
            if g.code == 1001 {
                break;
            }
        }
        for (pts, landing, (dir, len)) in leaders {
            let mut all: Vec<Point> = pts.into_iter().map(|p| self.seen(p)).collect();
            if let Some(l) = landing {
                all.push(self.seen(l));
                if let Some(d) = dir.norm().filter(|_| len > 0.0) {
                    all.push(self.seen(l) + self.along(d) * len);
                }
            }
            if all.len() < 2 {
                continue;
            }
            let mut p = BezPath::new();
            p.move_to(all[0]);
            for &q in &all[1..] {
                p.line_to(q);
            }
            out.push(Self::stroke(p));
            if let Some(a) = arrow(all[0], all[1], arrow_size) {
                out.push(a);
            }
        }
        if let (Some(raw), Some(at)) = (content, text_at) {
            let s = self.dec.decode(raw);
            if !s.trim().is_empty() {
                let h = if text_h > 0.0 { text_h } else { 2.5 };
                let base = self.style_span(e, h);
                let x = text_dir.norm().unwrap_or(V3::new(1.0, 0.0, 0.0));
                let (x, y) = (self.along(x), self.along(V3::Z.cross(x)));
                let at = self.seen(at);
                out.push(Shape::Text(Box::new(TextBlock {
                    transform: Affine::new([x.x, x.y, y.x, y.y, at.x, at.y]),
                    halign: HAlign::Left,
                    valign: VAlign::Top,
                    wrap: 0.0,
                    fit: None,
                    line_spacing: 1.0,
                    paragraphs: text::mtext(&s, &base),
                })));
            }
        }
        out
    }

    fn wipeout(&mut self, e: &Ent<'a>) -> Option<BezPath> {
        let ins = self.seen(e.p3(10));
        let u = self.along(e.p3(11));
        let v = self.along(e.p3(12));
        let size = e.p2(13);
        let (w, h) = (size.x.max(1e-12), size.y.max(1e-12));
        let mut clip = Vec::new();
        let mut x = None;
        for g in e.g {
            match g.code {
                14 => x = Some(g.f64()),
                24 => {
                    if let Some(x) = x.take() {
                        clip.push(Point::new(x, g.f64()));
                    }
                }
                _ => {}
            }
        }
        if clip.len() == 2 {
            let (a, b) = (clip[0], clip[1]);
            clip = vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)];
        }
        if clip.len() < 3 {
            clip = vec![
                Point::new(-0.5, -0.5),
                Point::new(0.5, -0.5),
                Point::new(0.5, 0.5),
                Point::new(-0.5, 0.5),
            ];
        }
        let mut p = BezPath::new();
        for (i, q) in clip.iter().enumerate() {
            // Clip vertices are in image coordinates, centred, y down.
            let px = (q.x + 0.5) * w;
            let py = (0.5 - q.y) * h;
            let pt = ins + u * px + v * py;
            if i == 0 {
                p.move_to(pt);
            } else {
                p.line_to(pt);
            }
        }
        p.close_path();
        Some(p)
    }

    /// An IMAGE's frame: its clip boundary when clipping is on, else the whole picture.
    /// Boundary vertices are pixel coordinates from the top-left corner.
    fn image_frame(&self, e: &Ent<'a>) -> Option<BezPath> {
        let ins = self.seen(e.p3(10));
        let u = self.along(e.p3(11));
        let v = self.along(e.p3(12));
        let size = e.p2(13);
        let (w, h) = (size.x, size.y);
        if !(w > 0.0 && h > 0.0) || u.hypot() * v.hypot() < 1e-300 {
            return None;
        }
        let mut clip = Vec::new();
        if e.i(280, 0) == 1 {
            let mut x = None;
            for g in e.g {
                match g.code {
                    14 => x = Some(g.f64()),
                    24 => {
                        if let Some(x) = x.take() {
                            clip.push(Point::new(x, g.f64()));
                        }
                    }
                    _ => {}
                }
            }
        }
        if clip.len() == 2 {
            let (a, b) = (clip[0], clip[1]);
            clip = vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)];
        }
        if clip.len() < 3 {
            clip = vec![
                Point::new(-0.5, -0.5),
                Point::new(w - 0.5, -0.5),
                Point::new(w - 0.5, h - 0.5),
                Point::new(-0.5, h - 0.5),
            ];
        }
        let mut p = BezPath::new();
        for (i, q) in clip.iter().enumerate() {
            let pt = ins + u * (q.x + 0.5) + v * (h - q.y - 0.5);
            if i == 0 {
                p.move_to(pt);
            } else {
                p.line_to(pt);
            }
        }
        p.close_path();
        Some(p)
    }

    /// The points of the repeated groups `x`, `x + 10` and `x + 20`.
    fn points(e: &Ent<'a>, x: i32) -> Vec<V3> {
        let mut out = Vec::new();
        for g in e.g.iter().filter(|g| [x, x + 10, x + 20].contains(&g.code)) {
            gather(&mut out, g);
        }
        out
    }

    /// The bytes after an entity's last length (group 90), in groups 310.
    fn chunks(e: &Ent<'a>) -> Vec<u8> {
        let from = e.g.iter().rposition(|g| g.code == 90).unwrap_or(0);
        let digit = |c: u8| char::from(c).to_digit(16).map(|d| d as u8);
        let mut out = Vec::new();
        for g in e.g[from..].iter().filter(|g| g.code == 310) {
            for h in g.tbytes().chunks_exact(2) {
                let Some((a, b)) = digit(h[0]).zip(digit(h[1])) else {
                    return Vec::new();
                };
                out.push(a << 4 | b);
            }
        }
        out
    }

    /// Another drawing's model space as this one's nodes, its layers named after the
    /// reference as AutoCAD names them (`plan|WALLS`); layer 0 stays layer 0.
    pub fn adopt(&mut self, name: &str, other: VectorScene) -> Vec<Node> {
        let VectorScene {
            layers,
            linetypes,
            fonts,
            sheets,
            warnings,
            ..
        } = other;
        for w in warnings {
            self.warn(w);
        }
        let fonts: Vec<u32> = fonts
            .into_iter()
            .map(|f| {
                let there = self.fonts.iter().position(|g| *g == f);
                there.unwrap_or_else(|| {
                    self.fonts.push(f);
                    self.fonts.len() - 1
                }) as u32
            })
            .collect();
        let first = self.linetypes.len() as u32;
        self.linetypes.extend(linetypes);
        let map: Vec<u32> = layers
            .iter()
            .map(|l| {
                if l.name == "0" {
                    return self.layer0();
                }
                let own = l.name.contains('|');
                let full = if own {
                    l.name.clone()
                } else {
                    format!("{name}|{}", l.name)
                };
                *self.layer_map.entry(lower(&full)).or_insert_with(|| {
                    self.layers.push(Layer {
                        name: full,
                        linetype: l.linetype.map(|t| t + first),
                        items: 0,
                        ..l.clone()
                    });
                    self.layers.len() as u32 - 1
                })
            })
            .collect();
        let scale = if self.header.ltscale > 0.0 {
            self.header.ltscale
        } else {
            1.0
        };
        let model = sheets.into_iter().next();
        let items = model.map(|s| s.items).unwrap_or_default();
        items
            .into_iter()
            .filter_map(|mut it| {
                let was = layers.get(it.layer as usize)?;
                let mut props = Props {
                    layer: map[it.layer as usize],
                    link: None,
                    // What it has from its layer follows this drawing's settings for it.
                    color: if it.color == was.color {
                        ColorSpec::ByLayer
                    } else {
                        ColorSpec::Is(it.color)
                    },
                    lw: LwSpec::ByLayer,
                    lt: LtSpec::Continuous,
                    lt_scale: 1.0,
                    handle: 0,
                };
                match &mut it.shape {
                    Shape::Stroke { weight, dash, .. } => {
                        if *weight != was.lineweight {
                            props.lw = LwSpec::Is(*weight);
                        }
                        if let Some(d) = dash {
                            props.lt = LtSpec::Is(d.linetype + first);
                            props.lt_scale = d.scale / scale;
                        }
                    }
                    Shape::Text(t) => {
                        for s in t.paragraphs.iter_mut().flat_map(|p| &mut p.spans) {
                            s.font = fonts.get(s.font as usize).copied().unwrap_or(0);
                        }
                    }
                    _ => {}
                }
                Some(Node::Draw {
                    props,
                    shapes: vec![it.shape],
                })
            })
            .collect()
    }

    /// A MESH's control cage as a wireframe, each shared edge once (subdivision is not
    /// applied).
    fn mesh(&self, e: &Ent<'a>) -> Option<BezPath> {
        let mut verts = Vec::new();
        let mut list = Vec::new();
        let mut in_faces = false;
        let mut left = 0usize;
        for g in e.g {
            match g.code {
                10 | 20 | 30 => gather(&mut verts, g),
                93 => {
                    in_faces = true;
                    left = g.i64().max(0) as usize;
                }
                90 if in_faces && left > 0 => {
                    list.push(g.i64());
                    left -= 1;
                }
                94 => in_faces = false,
                _ => {}
            }
        }
        let verts: Vec<Point> = verts.into_iter().map(|p| self.seen(p)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut p = BezPath::new();
        let mut i = 0;
        while i < list.len() {
            let n = list[i].max(0) as usize;
            let end = (i + 1).saturating_add(n).min(list.len());
            let face = &list[i + 1..end];
            i = end;
            for (k, &a) in face.iter().enumerate() {
                let b = face[(k + 1) % face.len()];
                let (Ok(a), Ok(b)) = (usize::try_from(a), usize::try_from(b)) else {
                    continue;
                };
                if a == b
                    || a >= verts.len()
                    || b >= verts.len()
                    || !seen.insert((a.min(b), a.max(b)))
                {
                    continue;
                }
                p.move_to(verts[a]);
                p.line_to(verts[b]);
            }
        }
        (!p.elements().is_empty()).then_some(p)
    }

    fn viewport(&mut self, e: &Ent<'a>) -> Option<Node> {
        if e.i(69, 0) == 1 || e.i(68, 1) == 0 {
            return None;
        }
        // R12 keeps the view in extended data: `MVIEW`, 16, target, direction, twist, height,
        // centre and more, then the names of the frozen layers.
        let mut old =
            e.all[e.g.len().min(e.all.len())..].split(|g| g.code == 1000 && g.is("MVIEW"));
        let old = (!e.has(45))
            .then(|| old.next_back())
            .flatten()
            .unwrap_or(&[]);
        let point = |n: usize| {
            let of = |code| old.iter().filter(move |g| g.code == code).nth(n);
            let [x, y, z] = [1010, 1020, 1030].map(|c| of(c).map_or(0.0, |g| g.f64()));
            V3::new(x, y, z)
        };
        let real = |n: usize| {
            old.iter()
                .filter(|g| g.code == 1040)
                .nth(n)
                .map(|g| g.f64())
        };
        let (twist, vh, centre, target, from) = match (real(0), real(1), real(2), real(3)) {
            (Some(twist), Some(vh), Some(x), Some(y)) => {
                (twist, vh, Vec2::new(x, y), point(0), point(1))
            }
            _ => (
                e.f(51, 0.0),
                e.f(45, 0.0),
                e.p2(12).to_vec2(),
                e.p3(17),
                e.p3(16),
            ),
        };
        // From anywhere but straight above, model space is seen turned.
        let from = from.norm().unwrap_or(V3::Z);
        let turned = from.x.hypot(from.y) > 1e-6 || from.z < 0.0;
        let turn = turned.then(|| M3::facing(from));
        let view = centre + turn.map_or(target, |m| m.point(target)).xy();
        let turn = turn.map(|m| {
            let known = self.views.iter().position(|v| v.near(&m));
            known.unwrap_or_else(|| {
                self.views.push(m);
                self.views.len() - 1
            }) as u32
        });
        let (w, h) = (e.f(40, 0.0), e.f(41, 0.0));
        if !(vh > 0.0 && w > 0.0 && h > 0.0) {
            if !e.has(45) {
                self.warn("R12 viewports are not shown");
            }
            return None;
        }
        let c = e.p2(10);
        let s = h / vh;
        let transform = Affine::translate(c.to_vec2())
            * Affine::rotate(twist.to_radians())
            * Affine::scale(s)
            * Affine::translate(-view);
        let mut frozen: Vec<u32> =
            e.g.iter()
                .filter(|g| g.code == 341)
                .filter_map(|g| self.layer_handles.get(&g.handle()).copied())
                .collect();
        for g in old.iter().filter(|g| g.code == 1003) {
            frozen.push(self.layer_of(g.bytes()));
        }
        let clip = (e.i(90, 0) & 0x10000 != 0)
            .then(|| e.get(340).map(|g| g.handle()))
            .flatten();
        Some(Node::Viewport(Box::new(VpDef {
            paper: Rect::new(c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0),
            transform,
            frozen,
            clip,
            view: turn,
        })))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum TextKind {
    Text,
    Attrib,
}

const ZERO: V3 = V3 {
    x: 0.0,
    y: 0.0,
    z: 0.0,
};

/// Adds a coordinate to the last of `points`; an x starts another.
fn gather(points: &mut Vec<V3>, g: &Group<'_>) {
    match (g.code / 10, points.last_mut()) {
        (1, _) => points.push(V3::new(g.f64(), 0.0, 0.0)),
        (2, Some(p)) => p.y = g.f64(),
        (3, Some(p)) => p.z = g.f64(),
        _ => {}
    }
}

fn valign_of(v: i64) -> VAlign {
    match v {
        1 => VAlign::Bottom,
        2 => VAlign::Middle,
        3 => VAlign::Top,
        _ => VAlign::Baseline,
    }
}

/// Counter-clockwise sweep from `a0` to `a1` in (0, 2π].
fn ccw_sweep(a0: f64, a1: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let mut s = (a1 - a0) % tau;
    if s <= 1e-12 {
        s += tau;
    }
    s
}

/// A filled arrowhead with its tip at `tip`, pointing away from `toward`.
pub(crate) fn arrow(tip: Point, toward: Point, size: f64) -> Option<Shape> {
    let d = toward - tip;
    let len = d.hypot();
    if !(size > 0.0 && len > size) {
        return None;
    }
    let u = d / len;
    let n = Vec2::new(-u.y, u.x) * (size / 6.0);
    let b = tip + u * size;
    let mut p = BezPath::new();
    p.move_to(tip);
    p.line_to(b + n);
    p.line_to(b - n);
    p.close_path();
    Some(Shape::Fill {
        path: p,
        even_odd: false,
    })
}

/// Shapes of a 2D polyline: a stroke, or a fill when it has width.
fn poly_shapes(verts: &[(Point, f64, f64, f64)], closed: bool, o: Affine) -> Vec<Shape> {
    if verts.is_empty() {
        return vec![];
    }
    let n = verts.len();
    let segs = if closed { n } else { n - 1 };
    let wide = verts.iter().any(|v| v.1 > 0.0 || v.2 > 0.0);
    if !wide {
        let mut p = BezPath::new();
        p.move_to(verts[0].0);
        if n == 1 {
            p.line_to(verts[0].0);
        }
        for i in 0..segs {
            let a = verts[i];
            let b = verts[(i + 1) % n];
            geom::bulge_to(&mut p, a.0, b.0, a.3);
        }
        if closed && n > 1 {
            p.close_path();
        }
        p.apply_affine(o);
        return vec![Builder::stroke(p)];
    }
    // Width: one outline per segment (start and end widths, arcs sampled), filled.
    let mut p = BezPath::new();
    for i in 0..segs {
        let a = verts[i];
        let b = verts[(i + 1) % n];
        let samples = geom::bulge_samples(a.0, b.0, a.3, 16);
        let (w0, w1) = (a.1, a.2);
        let center = if a.3.abs() > 1e-10 {
            Some(geom::bulge_arc(a.0, b.0, a.3).0)
        } else {
            None
        };
        let normal = |q: Point| -> Vec2 {
            match center {
                Some(c) => {
                    let r = q - c;
                    let l = r.hypot();
                    if l > 1e-12 { r / l } else { Vec2::ZERO }
                }
                None => {
                    let d = b.0 - a.0;
                    let l = d.hypot();
                    if l > 1e-12 {
                        Vec2::new(-d.y, d.x) / l
                    } else {
                        Vec2::ZERO
                    }
                }
            }
        };
        let mut left = Vec::new();
        let mut right = Vec::new();
        for (q, f) in samples {
            let w = (w0 + (w1 - w0) * f) / 2.0;
            let nn = normal(q) * w;
            left.push(q + nn);
            right.push(q - nn);
        }
        if left.len() < 2 {
            continue;
        }
        p.move_to(left[0]);
        for &q in &left[1..] {
            p.line_to(q);
        }
        for &q in right.iter().rev() {
            p.line_to(q);
        }
        p.close_path();
    }
    p.apply_affine(o);
    vec![Shape::Fill {
        path: p,
        even_odd: false,
    }]
}

struct Cursor<'g, 'a> {
    g: &'g [Group<'a>],
    i: usize,
}

impl<'g, 'a> Cursor<'g, 'a> {
    fn peek(&self) -> Option<&'g Group<'a>> {
        self.g.get(self.i)
    }

    /// The next group if it has `code`.
    fn take(&mut self, code: i32) -> Option<&'g Group<'a>> {
        let g = self.g.get(self.i).filter(|g| g.code == code)?;
        self.i += 1;
        Some(g)
    }

    fn f(&mut self, code: i32) -> Option<f64> {
        self.take(code).map(|g| g.f64())
    }

    fn pt(&mut self, x: i32) -> Option<Point> {
        let a = self.f(x)?;
        let b = self.f(x + 10)?;
        Some(Point::new(a, b))
    }
}

fn hatch_polyline(c: &mut Cursor<'_, '_>) -> Option<BezPath> {
    let has_bulge = c.take(72).is_some_and(|g| g.i64() != 0);
    let _closed = c.take(73);
    let n = c.take(93)?.i64().clamp(0, 10_000_000) as usize;
    let mut verts: Vec<(Point, f64)> = Vec::new();
    for _ in 0..n {
        let Some(p) = c.pt(10) else { break };
        let b = if has_bulge {
            c.f(42).unwrap_or(0.0)
        } else {
            0.0
        };
        verts.push((p, b));
    }
    if verts.len() < 2 {
        return None;
    }
    let mut p = BezPath::new();
    p.move_to(verts[0].0);
    for i in 0..verts.len() {
        let (a, b) = (verts[i], verts[(i + 1) % verts.len()]);
        if i + 1 == verts.len() && a.0 == b.0 {
            break;
        }
        geom::bulge_to(&mut p, a.0, b.0, a.1);
    }
    p.close_path();
    Some(p)
}

fn hatch_edges(c: &mut Cursor<'_, '_>, max_points: usize) -> Option<BezPath> {
    let n = c.take(93)?.i64().clamp(0, 10_000_000) as usize;
    let mut out = BezPath::new();
    for _ in 0..n {
        let Some(t) = c.take(72) else { break };
        let mut seg = BezPath::new();
        match t.i64() {
            1 => {
                let (Some(a), Some(b)) = (c.pt(10), c.pt(11)) else {
                    break;
                };
                seg.move_to(a);
                seg.line_to(b);
            }
            2 => {
                let ctr = c.pt(10).unwrap_or(Point::ZERO);
                let r = c.f(40).unwrap_or(0.0);
                let s = c.f(50).unwrap_or(0.0).to_radians();
                let e = c.f(51).unwrap_or(0.0).to_radians();
                let ccw = c.take(73).is_none_or(|g| g.i64() != 0);
                let sweep = full_or(s, e);
                let (a0, sw) = if ccw { (s, sweep) } else { (-s, -sweep) };
                geom::ellipse_arc(
                    &mut seg,
                    ctr,
                    Vec2::new(r, 0.0),
                    Vec2::new(0.0, r),
                    a0,
                    sw,
                    true,
                );
            }
            3 => {
                let ctr = c.pt(10).unwrap_or(Point::ZERO);
                let major = c.pt(11).unwrap_or(Point::new(1.0, 0.0)).to_vec2();
                let ratio = c.f(40).unwrap_or(1.0);
                let s = c.f(50).unwrap_or(0.0).to_radians();
                let e = c.f(51).unwrap_or(0.0).to_radians();
                let ccw = c.take(73).is_none_or(|g| g.i64() != 0);
                let minor = Vec2::new(-major.y, major.x) * ratio;
                // Angles → ellipse parameters.
                let param = |a: f64| a.sin().atan2(a.cos() * ratio);
                let (s, e) = if ccw { (s, e) } else { (-s, -e) };
                let (ps, pe) = (param(s), param(e));
                let sweep = if ccw {
                    full_or(ps, pe)
                } else {
                    -full_or(pe, ps)
                };
                let sweep = if ratio.abs() < 1e-12 { 0.0 } else { sweep };
                geom::ellipse_arc(&mut seg, ctr, major, minor, ps, sweep, true);
            }
            4 => {
                let degree = c.take(94).map_or(3, |g| g.i64()).clamp(1, 32) as usize;
                let rational = c.take(73).is_some_and(|g| g.i64() != 0);
                let _periodic = c.take(74);
                let nk = c
                    .take(95)
                    .map_or(0, |g| g.i64())
                    .clamp(0, max_points as i64) as usize;
                let nc = c
                    .take(96)
                    .map_or(0, |g| g.i64())
                    .clamp(0, max_points as i64) as usize;
                let mut knots = Vec::with_capacity(nk);
                for _ in 0..nk {
                    let Some(k) = c.f(40) else { break };
                    knots.push(k);
                }
                let mut ctrl = Vec::with_capacity(nc);
                let mut weights = Vec::new();
                for _ in 0..nc {
                    let Some(p) = c.pt(10) else { break };
                    ctrl.push(p);
                    if rational && let Some(w) = c.f(42) {
                        weights.push(w);
                    }
                }
                let mut fit = Vec::new();
                if let Some(nf) = c.take(97) {
                    for _ in 0..nf.i64().clamp(0, max_points as i64) {
                        let Some(p) = c.pt(11) else { break };
                        fit.push(p);
                    }
                    let t0 = c.pt(12).map(|p| p.to_vec2());
                    let t1 = c.pt(13).map(|p| p.to_vec2());
                    if ctrl.is_empty() && fit.len() >= 2 {
                        seg = geom::through_points(&fit, t0, t1);
                    }
                }
                if !ctrl.is_empty() {
                    let s = Spline {
                        degree,
                        knots,
                        ctrl,
                        weights,
                    };
                    if let Some(p) = s.to_path(max_points) {
                        seg = p;
                    } else {
                        seg.move_to(s.ctrl[0]);
                        for &q in &s.ctrl[1..] {
                            seg.line_to(q);
                        }
                    }
                }
            }
            _ => break,
        }
        // Join edges into one boundary: the first move starts it, later ones connect.
        for (k, el) in seg.elements().iter().enumerate() {
            match (k, el) {
                (0, kurbo::PathEl::MoveTo(p)) if !out.elements().is_empty() => out.line_to(*p),
                (_, el) => out.push(*el),
            }
        }
    }
    if out.elements().is_empty() {
        return None;
    }
    out.close_path();
    Some(out)
}

/// The counter-clockwise sweep from `a` to `b`, a full turn when they coincide.
fn full_or(a: f64, b: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let s = (b - a).rem_euclid(tau);
    if s < 1e-9 { tau } else { s }
}
