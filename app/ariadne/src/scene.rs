//! 三维内容：模型、点云、分子、纤维束。能转、能推近，直接画在界面用的那块显卡上。
//!
//! 着色器和模型在后台线程准备，界面线程只按镜头重画。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use ariadne_lang::grouped;
use slint::wgpu_30::wgpu;
use specular_core::CancelToken;
use specular_decode::{MeshModel, PointsModel, Session, Tiles3dModel, Tiles3dView};
use specular_gfx::Gpu;
use specular_mesh::{Bounds, Mesh};
use specular_mol::scene::{Stick, build, default_colouring};
use specular_mol::{Molecule, Style};
use specular_render_3d::{
    Camera, MeshGpu, MeshRenderer, MoleculeGpu, PointColour, PointRenderer, PointView, PointsGpu,
    Projection, SectionPlane, Sections, Shading, SplatRenderer, SplatView, SplatsGpu, StandardView,
    View, canonical_bounds, section,
};

/// 拖一个逻辑像素转多少弧度。
const TURN: f64 = 0.008;
/// 一次最多画多少个点。
const POINTS: u64 = 20_000_000;

static STAGE: OnceLock<Mutex<Stage>> = OnceLock::new();

/// 画三维用的管线，第一次用到才编译；所有文件共用。
struct Stage {
    gpu: Gpu,
    mesh: Option<MeshRenderer>,
    points: Option<PointRenderer>,
    splats: Option<SplatRenderer>,
    show: Option<Show>,
}

impl Stage {
    fn mesh(&mut self) -> (&Gpu, &mut MeshRenderer) {
        let r = self
            .mesh
            .get_or_insert_with(|| MeshRenderer::new(&self.gpu));
        (&self.gpu, r)
    }
}

/// 开好显卡之后调用一次。
pub fn install(
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
) {
    let gpu = Gpu {
        info: adapter.get_info(),
        limits: device.limits(),
        instance,
        adapter,
        device,
        queue,
        init_ms: 0.0,
        stages: Vec::new(),
        lost: Arc::new(AtomicBool::new(false)),
    };
    let _ = STAGE.set(Mutex::new(Stage {
        gpu,
        mesh: None,
        points: None,
        splats: None,
        show: None,
    }));
}

/// 从哪边看，按菜单里的顺序。
const ANGLES: [(StandardView, ariadne_lang::Key); 4] = [
    (StandardView::Iso, key!("视角", "等轴测")),
    (StandardView::Front, key!("视角", "正面")),
    (StandardView::Side, key!("视角", "侧面")),
    (StandardView::Top, key!("视角", "顶面")),
];

/// 菜单里的一行。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Angle(StandardView),
    /// 模型自带的第几段动画。
    Act(usize),
    Shading(Shading),
    Colour(PointColour),
    Style(Style),
    Cut(Option<Side>),
    Other,
    Kind(u32),
    Grid,
}

/// 菜单里的一行写什么、选没选中、前面有没有一块颜色。
pub struct Row {
    pub way: Way,
    pub name: String,
    pub on: bool,
    pub ink: Option<[u8; 3]>,
}

/// 光的强弱换成屏幕上的颜色值。
fn srgb(v: f32) -> u8 {
    let v = match v <= 0.003_130_8 {
        true => v * 12.92,
        false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
    };
    (v * 255.0).round() as u8
}

/// 沿哪个方向剖切；按菜单里的顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Level,
    Left,
    Front,
}

const SIDES: [(Option<Side>, ariadne_lang::Key); 4] = [
    (None, key!("剖切", "不剖切")),
    (Some(Side::Level), key!("剖切", "水平剖切")),
    (Some(Side::Left), key!("剖切", "左右剖切")),
    (Some(Side::Front), key!("剖切", "前后剖切")),
];

/// 三角形比这多的，剖开的口子不封：拖动时要一直重算。
const CAPPED: usize = 1_500_000;
/// 从完整的到剖没了，分多少格。
const STEPS: u32 = 100;

/// 一刀切在哪儿。
struct Cut {
    side: Side,
    /// 反过来，留下另一半。
    other: bool,
    /// 第几格；0 是完整的。
    at: u32,
    caps: Option<MeshGpu>,
}

impl Cut {
    /// 切在这个盒子里的哪个面上；一层层打印的，`layers` 是每一层顶上的高度。
    fn plane(&self, b: &Bounds, layers: Option<&[f32]>) -> Option<SectionPlane> {
        if self.at == 0 {
            return None;
        }
        // 上面、右面、前面（朝着人的是 -Y）先切掉。
        let (axis, way) = match self.side {
            Side::Level => (2, 1.0),
            Side::Left => (0, 1.0),
            Side::Front => (1, -1.0),
        };
        let way = if self.other { -way } else { way };
        let (low, high) = (f64::from(b.min[axis]), f64::from(b.max[axis]));
        let t = f64::from(self.at) / f64::from(STEPS);
        let mut at = match way > 0.0 {
            true => high - (high - low) * t,
            false => low + (high - low) * t,
        };
        if let Some(l) = layers.filter(|_| self.side == Side::Level) {
            // 正好切在两层之间，稍微高一点，免得和料的顶面重合。
            let n = l.len() - 1;
            let k = match self.other {
                true => (self.at as usize - 1).min(n),
                false => n.saturating_sub(self.at as usize),
            };
            at = f64::from(l[k]) + 0.002;
        }
        let mut normal = [0.0; 3];
        normal[axis] = way;
        Some(SectionPlane {
            normal,
            offset: at * way,
        })
    }
}

enum What {
    Mesh {
        gpu: MeshGpu,
        shading: Shading,
    },
    Cloud {
        model: PointsModel,
        gpu: PointsGpu,
        colour: PointColour,
    },
    Splats(Box<SplatsGpu>),
    Molecule {
        molecule: Arc<Molecule>,
        gpu: MoleculeGpu,
        cartoon: Option<MeshGpu>,
        style: Style,
    },
    Tracts(MoleculeGpu),
    Tiles(Box<Tiles>),
}

/// 一片片拼成的大场景：看哪儿就读哪儿的细节。
struct Tiles {
    model: Tiles3dModel,
    shown: Vec<u32>,
    mesh: Option<MeshGpu>,
    points: Option<(PointsModel, PointsGpu)>,
    reading: Option<mpsc::Receiver<Result<Option<Read>, ()>>>,
    /// 有的片读不出来。
    lost: bool,
    /// 上一次按哪个镜头读的。
    asked: Option<(Camera, (u32, u32))>,
}

type Read = (Vec<u32>, Option<MeshGpu>, Option<(PointsModel, PointsGpu)>);

#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    cam: Camera,
    size: (u32, u32),
    unit: f32,
}

pub struct Scene {
    what: What,
    bounds: Bounds,
    cam: Camera,
    /// 正好装满窗口时的倍数，算百分比用。
    base: f64,
    /// 没推近也没挪过：窗口变了要重新装满。
    fitted: bool,
    grid: bool,
    cut: Option<Cut>,
    /// 模型本身：剖开的口子要照着它封，藏起几种路径要重新传。
    model: Option<MeshModel>,
    act: Option<Act>,
    /// 打印的每一层顶上有多高。
    layers: Option<Arc<[f32]>>,
    /// 藏起来的几种路径（第几种材质）。
    hidden: Vec<u32>,
    /// 上一次画的是什么；`None` 是要重画。
    drawn: Option<Drawn>,
}

/// 模型自带的动画，放到哪儿了。
struct Act {
    /// 摆好姿势的模型，不带贴图。
    posed: Mesh,
    clip: usize,
    /// 从这一段的开头算起，秒。
    at: f64,
    /// 上一次往前走是什么时候；`None` 是停着。
    last: Option<Instant>,
    /// 显卡上的还不是这个姿势。
    stale: bool,
}

impl Act {
    fn of(m: &Mesh) -> Option<Act> {
        m.motion.as_ref()?;
        let posed = Mesh {
            positions: m.positions.clone(),
            normals: m.normals.clone(),
            indices: m.indices.clone(),
            parts: m.parts.clone(),
            materials: m.materials.clone(),
            unit: m.unit,
            up: m.up,
            bounds: m.bounds,
            flat: m.flat,
            motion: m.motion.clone(),
            ..Mesh::default()
        };
        Some(Act {
            posed,
            clip: 0,
            at: 0.0,
            last: None,
            stale: true,
        })
    }

    fn length(&self) -> f64 {
        let clips = self.posed.motion.as_ref().map(|m| &m.clips);
        clips.map_or(0.0, |c| f64::from(c[self.clip].length()))
    }

    /// 从头到尾都在里面的盒子。
    fn room(&self) -> Bounds {
        let m = &self.posed;
        let Some(motion) = &m.motion else {
            return canonical_bounds(m);
        };
        // 顶点多的少看几眼。
        let looks = (20_000_000 / m.positions.len().max(1)).clamp(3, 48);
        let still = Mesh {
            bounds: motion
                .reach(self.clip, looks, &m.positions)
                .union(&m.bounds),
            up: m.up,
            ..Mesh::default()
        };
        canonical_bounds(&still)
    }

    /// 该往前走了：返回画面是不是要重画。
    fn go(&mut self) -> bool {
        if let Some(last) = &mut self.last {
            let now = Instant::now();
            // 窗口挡住一阵子再回来，接着刚才的放。
            self.at += now.duration_since(*last).as_secs_f64().min(0.1);
            *last = now;
            let all = self.length();
            if self.at >= all {
                self.at = if all > 0.0 { self.at % all } else { 0.0 };
            }
            self.stale = true;
        }
        if self.stale {
            self.posed.move_to(Some(self.clip), self.at as f32);
        }
        std::mem::take(&mut self.stale)
    }
}

/// 是三维内容就准备好；不是、或者显卡画不了，返回 `None`。
pub fn of(s: &dyn Session) -> Option<Scene> {
    let solid = s.mesh().is_some_and(|m| m.mesh.triangle_count() > 0)
        || s.points().is_some()
        || s.splats().is_some()
        || s.molecule().is_some()
        || s.tracts().is_some()
        || s.tiles3d().is_some();
    if !solid {
        return None;
    }
    let layers = ariadne_read::path::layers(s);
    // 启动时文件比显卡先准备好（见 `loader::ahead`），等一下。
    let mut stage = STAGE.wait().lock().ok()?;
    let what = if let Some(m) = s.mesh().filter(|m| m.mesh.triangle_count() > 0) {
        What::Mesh {
            gpu: upload(&mut stage, m),
            shading: Shading::Shaded,
        }
    } else if let Some(m) = s.points() {
        What::Cloud {
            gpu: PointsGpu::new(&m.loading),
            colour: PointColour::default_for(&m.loading.info.channels),
            model: m.clone(),
        }
    } else if let Some(m) = s.splats() {
        What::Splats(Box::new(SplatsGpu::new(&stage.gpu, Arc::clone(&m.splats))))
    } else if let Some(m) = s.molecule() {
        molecule(&mut stage, &m.molecule, m.molecule.default_style())
    } else if let Some(m) = s.tracts() {
        What::Tracts(tracts(&mut stage, &m.tracts)?)
    } else {
        let m = s.tiles3d()?;
        What::Tiles(Box::new(Tiles {
            model: m.clone(),
            shown: Vec::new(),
            mesh: None,
            points: None,
            reading: None,
            lost: false,
            asked: None,
        }))
    };
    let act = s.mesh().and_then(|m| Act::of(&m.mesh));
    Some(Scene {
        bounds: act.as_ref().map_or_else(|| what.bounds(), Act::room),
        act,
        what,
        cam: Camera::default(),
        base: 1.0,
        fitted: true,
        grid: false,
        // 打印的一打开就能一层层看。
        cut: layers.is_some().then(|| Cut {
            side: Side::Level,
            other: false,
            at: 0,
            caps: None,
        }),
        model: s.mesh().cloned(),
        layers,
        hidden: Vec::new(),
        drawn: None,
    })
}

/// 标题旁的一句：有多少个面、点、原子。
pub fn note(s: &dyn Session) -> Option<String> {
    if let Some(l) = ariadne_read::path::layers(s) {
        return Some(tf!("{n} 层", n = grouped(l.len() as u64)));
    }
    if let Some(m) = s.mesh() {
        // 画线用的细管不算。
        let faces = m.mesh.triangle_count() - m.mesh.thin.triangles;
        (faces > 0).then(|| tf!("{n} 个面", n = grouped(faces as u64)))
    } else if let Some(m) = s.points() {
        Some(tf!("{n} 个点", n = grouped(m.loading.info.total)))
    } else if let Some(m) = s.splats() {
        Some(tf!(
            "{n} 个点",
            n = grouped(m.splats.positions.len() as u64)
        ))
    } else if let Some(m) = s.molecule() {
        Some(tf!(
            "{n} 个原子",
            n = grouped(m.molecule.atoms.len() as u64)
        ))
    } else {
        s.tracts()
            .map(|m| tf!("{n} 条纤维", n = grouped(m.tracts.streamlines() as u64)))
    }
}

fn upload(stage: &mut Stage, m: &MeshModel) -> MeshGpu {
    let (gpu, r) = stage.mesh();
    r.upload(gpu, &m.mesh, &m.textures)
}

fn molecule(stage: &mut Stage, m: &Arc<Molecule>, style: Style) -> What {
    let s = build(m, style, default_colouring(m, style));
    let (gpu, r) = stage.mesh();
    What::Molecule {
        cartoon: s.cartoon.as_ref().map(|c| r.upload(gpu, c, &[])),
        gpu: r.upload_molecule(gpu, &s.balls, &s.sticks, s.bounds),
        molecule: Arc::clone(m),
        style,
    }
}

/// 纤维按走向上色：左右红、前后绿、上下蓝，看这类图的人都认这套颜色。
fn tracts(stage: &mut Stage, t: &specular_neuro::Tractogram) -> Option<MoleculeGpu> {
    let (min, max) = t.bounds()?;
    let bounds = Bounds { min, max };
    let radius = bounds.radius() * 0.003;
    let mut sticks = Vec::with_capacity(t.points.len());
    for s in 0..t.streamlines() {
        for w in t.streamline(s).windows(2) {
            let d: [f32; 3] = std::array::from_fn(|k| w[1][k] - w[0][k]);
            let l = d.iter().map(|v| v * v).sum::<f32>().sqrt();
            if !l.is_finite() || l <= 0.0 {
                continue;
            }
            let c = d.map(|v| (v.abs() / l * 255.0) as u8);
            sticks.push(Stick {
                a: w[0],
                b: w[1],
                radius,
                colours: [[c[0], c[1], c[2], 255]; 2],
            });
        }
    }
    let (gpu, r) = stage.mesh();
    Some(r.upload_molecule(gpu, &[], &sticks, bounds))
}

impl What {
    fn bounds(&self) -> Bounds {
        match self {
            What::Mesh { gpu, .. } => gpu.bounds,
            What::Cloud { gpu, .. } => gpu.bounds,
            What::Splats(g) => Bounds {
                min: g.bounds.min,
                max: g.bounds.max,
            },
            What::Molecule { gpu, .. } | What::Tracts(gpu) => gpu.bounds,
            What::Tiles(t) => t.model.bounds(),
        }
    }
}

impl Scene {
    /// 翻到下一页（同一个物体的另一组数据）时，镜头和看法不变。
    pub fn like(&mut self, old: &Scene) {
        self.cam = old.cam;
        self.base = old.base;
        self.fitted = old.fitted;
        self.grid = old.grid;
        if self.layers.is_none() && old.layers.is_none() && self.cuts() {
            self.cut = old.cut.as_ref().map(|c| Cut { caps: None, ..*c });
            self.close();
        }
        if let (What::Mesh { shading: a, .. }, What::Mesh { shading: b, .. }) =
            (&mut self.what, &old.what)
        {
            *a = *b;
        }
    }

    pub fn turn(&mut self, dx: f32, dy: f32) {
        self.cam.orbit(f64::from(dx) * TURN, f64::from(dy) * TURN);
    }

    /// 转台：绕着竖轴转 `a` 弧度。
    pub fn spin(&mut self, a: f64) {
        self.cam.orbit(a, 0.0);
    }

    /// 平移，`win` 是窗口大小，都是逻辑像素。
    pub fn slide(&mut self, dx: f32, dy: f32, win: (f32, f32)) {
        self.fitted = false;
        let k = self
            .cam
            .units_per_px(&self.bounds, win.0.into(), win.1.into());
        self.cam.pan_px(dx.into(), dy.into(), k);
    }

    /// 推近，指针下面的那一点不动。
    pub fn zoom_by(&mut self, k: f32, at: (f32, f32), win: (f32, f32)) {
        self.fitted = false;
        let (w, h) = (f64::from(win.0), f64::from(win.1));
        let unit = |c: &Camera| c.units_per_px(&self.bounds, w, h);
        let before = unit(&self.cam);
        self.cam.zoom_by(k.into());
        // 别推到什么都看不见，也别缩成一个点。
        self.cam.zoom = self.cam.zoom.clamp(self.base * 0.1, self.base * 400.0);
        let d = unit(&self.cam) - before;
        self.cam.pan[0] += (f64::from(at.0) - w / 2.0) * d;
        self.cam.pan[1] += (f64::from(at.1) - h / 2.0) * d;
    }

    pub fn zoom(&self) -> f32 {
        (self.cam.zoom / self.base) as f32
    }

    pub fn is_fit(&self) -> bool {
        self.fitted
    }

    pub fn fit(&mut self) {
        self.fitted = true;
        self.drawn = None;
    }

    /// 没推近过就按窗口大小重新装满。
    pub fn refit(&mut self, win: (f32, f32)) {
        if self.fitted {
            self.cam.fit(&self.bounds, win.0.into(), win.1.into());
            self.base = self.cam.zoom;
        }
    }

    /// 回到最初的样子：角度也回去。
    pub fn reset(&mut self) {
        let k = self.cam.projection;
        self.cam = Camera {
            projection: k,
            ..Camera::default()
        };
        self.fit();
    }

    /// 菜单里的每一行；`None` 是分隔线。
    pub fn ways(&self) -> Vec<Option<Row>> {
        let mut v = self.views();
        let clips = self.act.as_ref().and_then(|a| {
            let m = a.posed.motion.as_ref()?;
            (m.clips.len() > 1).then_some((a.clip, &m.clips))
        });
        if let Some((now, clips)) = clips {
            v.push(None);
            v.extend(clips.iter().enumerate().map(|(i, c)| {
                Some(Row {
                    way: Way::Act(i),
                    name: match c.name.trim().is_empty() {
                        true => tf!("动画 {n}", n = i + 1),
                        false => c.name.trim().to_owned(),
                    },
                    on: i == now,
                    ink: None,
                })
            }));
        }
        // 打印路径的几种：点一下藏起来、再点一下显示。
        if let (Some(_), Some(m)) = (&self.layers, &self.model)
            && m.mesh.materials.len() > 1
        {
            v.push(None);
            v.extend(m.mesh.materials.iter().enumerate().map(|(i, k)| {
                let i = i as u32;
                Some(Row {
                    way: Way::Kind(i),
                    // 按料上色的没有名字，编上号。
                    name: match k.name.is_empty() {
                        true => tf!("耗材 {n}", n = i + 1),
                        false => k.name.clone(),
                    },
                    on: !self.hidden.contains(&i),
                    ink: Some([0, 1, 2].map(|c| srgb(k.base_color[c]))),
                })
            }));
        }
        // 标在零件旁边的尺寸和公差可以收起来。
        if let (None, Some(m)) = (&self.layers, &self.model) {
            let all = m.mesh.materials.iter().enumerate();
            for (i, k) in all.filter(|(_, k)| k.aside) {
                let i = i as u32;
                if !matches!(
                    v.last(),
                    Some(Some(Row {
                        way: Way::Kind(_),
                        ..
                    }))
                ) {
                    v.push(None);
                }
                v.push(Some(Row {
                    way: Way::Kind(i),
                    name: k.name.clone(),
                    on: !self.hidden.contains(&i),
                    ink: Some([0, 1, 2].map(|c| srgb(k.base_color[c]))),
                }));
            }
        }
        v
    }

    fn views(&self) -> Vec<Option<Row>> {
        self.plain_ways()
            .into_iter()
            .map(|r| {
                r.map(|(way, name, on)| Row {
                    way,
                    name: name.to_owned(),
                    on,
                    ink: None,
                })
            })
            .collect()
    }

    fn plain_ways(&self) -> Vec<Option<(Way, &'static str, bool)>> {
        let mut v: Vec<_> = ANGLES
            .iter()
            .map(|&(a, name)| {
                let (r, d) = a.basis();
                let near = |x: [f64; 3], y: [f64; 3]| (0..3).all(|k| (x[k] - y[k]).abs() < 1e-3);
                let on = near(r, self.cam.right) && near(d, self.cam.down);
                Some((Way::Angle(a), name.text(), on))
            })
            .collect();
        let more: Vec<_> = match &self.what {
            What::Mesh { shading, .. } => [
                (Shading::Shaded, t!("实体")),
                (Shading::Edges, t!("实体和边线")),
                (Shading::Wireframe, t!("线框")),
                (Shading::XRay, t!("半透明")),
            ]
            .iter()
            .map(|&(k, name)| Some((Way::Shading(k), name, k == *shading)))
            .collect(),
            What::Cloud { model, colour, .. } => [
                (PointColour::Rgb, t!("原始颜色")),
                (PointColour::Elevation, t!("按高度着色")),
                (PointColour::Intensity, t!("按反射强度着色")),
                (PointColour::Classification, t!("按类别着色")),
            ]
            .iter()
            .filter(|(k, _)| k.available(&model.loading.info.channels))
            .map(|&(k, name)| Some((Way::Colour(k), name, k == *colour)))
            .collect(),
            What::Molecule {
                molecule, style, ..
            } => [
                (Style::Cartoon, t!("飘带")),
                (Style::BallStick, t!("球棍")),
                (Style::Spacefill, t!("空间填充")),
            ]
            .iter()
            .filter(|(k, _)| *k != Style::Cartoon || molecule.has_cartoon())
            .map(|&(k, name)| Some((Way::Style(k), name, k == *style)))
            .collect(),
            _ => Vec::new(),
        };
        if more.len() > 1 {
            v.push(None);
            v.extend(more);
        }
        if self.cuts() {
            v.push(None);
            let now = self.cut.as_ref().map(|c| c.side);
            v.extend(
                (SIDES.iter())
                    .map(|&(side, name)| Some((Way::Cut(side), name.text(), now == side))),
            );
            if let Some(c) = &self.cut {
                v.push(Some((Way::Other, t!("反转剖切方向"), c.other)));
            }
        }
        v.push(None);
        v.push(Some((Way::Grid, t!("地面网格"), self.grid)));
        v
    }

    pub fn pick(&mut self, w: Way) {
        match w {
            Way::Angle(a) => {
                (self.cam.right, self.cam.down) = a.basis();
                self.fitted = true;
            }
            Way::Act(i) => {
                let Some(a) = &mut self.act else { return };
                (a.clip, a.at, a.stale) = (i, 0.0, true);
                self.bounds = a.room();
                self.act_on(true);
            }
            Way::Grid => self.grid = !self.grid,
            Way::Cut(side) => {
                let other = self.cut.as_ref().is_some_and(|c| c.other);
                // 一层层打印的从完整的开始；别的先切到一半，马上看得见。
                let whole = side == Some(Side::Level) && self.layers.is_some();
                self.cut = side.map(|side| Cut {
                    side,
                    other,
                    at: if whole { 0 } else { STEPS / 2 },
                    caps: None,
                });
                self.close();
            }
            Way::Other => {
                if let Some(c) = &mut self.cut {
                    c.other = !c.other;
                }
                self.close();
            }
            Way::Kind(i) => {
                match self.hidden.iter().position(|h| *h == i) {
                    Some(at) => drop(self.hidden.remove(at)),
                    None => self.hidden.push(i),
                }
                self.again();
            }
            Way::Shading(k) => {
                if let What::Mesh { shading, .. } = &mut self.what {
                    *shading = k;
                }
            }
            Way::Colour(k) => {
                if let What::Cloud { colour, .. } = &mut self.what {
                    *colour = k;
                }
            }
            Way::Style(k) => {
                let next = match &self.what {
                    What::Molecule { molecule: m, .. } => STAGE
                        .get()
                        .and_then(|s| s.lock().ok())
                        .map(|mut s| molecule(&mut s, m, k)),
                    _ => None,
                };
                if let Some(n) = next {
                    // 镜头对着同一个盒子，换样子时画面不跳。
                    self.what = n;
                }
            }
        }
        self.drawn = None;
    }

    /// 有的种类藏起来了：只把剩下的传上去。
    fn again(&mut self) {
        let (Some(m), What::Mesh { gpu, .. }) = (&self.model, &mut self.what) else {
            return;
        };
        let Some(mut stage) = STAGE.get().and_then(|s| s.lock().ok()) else {
            return;
        };
        let mut mesh = (*m.mesh).clone();
        mesh.parts
            .retain(|p| p.material.is_none_or(|k| !self.hidden.contains(&k)));
        let (g, r) = stage.mesh();
        *gpu = r.upload(g, &mesh, &m.textures);
    }

    /// 有没有动画；有的话是不是正在放。
    pub fn acts(&self) -> Option<bool> {
        self.act.as_ref().map(|a| a.last.is_some())
    }

    /// 开始放，或者停住。
    pub fn act_on(&mut self, on: bool) {
        let Some(a) = &mut self.act else { return };
        a.last = on.then(Instant::now);
        // 放的时候剖开的口子不封，停下来再封。
        self.close();
        self.drawn = None;
    }

    /// 放到哪儿了、一共多长。
    pub fn act_at(&self) -> Option<(Duration, Duration)> {
        let a = self.act.as_ref()?;
        Some((
            Duration::from_secs_f64(a.at),
            Duration::from_secs_f64(a.length()),
        ))
    }

    /// 停在几分之几的地方。
    pub fn act_to(&mut self, f: f64) {
        let Some(a) = &mut self.act else { return };
        a.at = a.length() * f.clamp(0.0, 1.0);
        a.last = None;
        a.go();
        a.stale = true;
        self.close();
        self.drawn = None;
    }

    /// 停住，往前或往后走一点；到头了返回假。
    pub fn act_step(&mut self, forward: bool) -> bool {
        let Some((at, all)) = self.act_at() else {
            return false;
        };
        let (at, all) = (at.as_secs_f64(), all.as_secs_f64());
        let to = at + if forward { 1.0 } else { -1.0 } / 30.0;
        self.act_to(to / all.max(1e-6));
        self.act_at().is_some_and(|t| t.0.as_secs_f64() != at)
    }

    /// 能不能剖开看。
    fn cuts(&self) -> bool {
        matches!(
            self.what,
            What::Mesh { .. } | What::Cloud { .. } | What::Tiles(_)
        )
    }

    /// 剖切的滑杆一共几格、停在第几格、旁边写什么；没在剖切的是 `None`。
    pub fn cut(&self) -> Option<(u32, u32, String)> {
        let c = self.cut.as_ref()?;
        if let Some(l) = self.layers.as_ref().filter(|_| c.side == Side::Level) {
            let n = l.len() as u32;
            let k = if c.other {
                c.at + 1
            } else {
                n - c.at.min(n - 1)
            };
            return Some((n, c.at, tf!("第 {n} 层，共 {all} 层", n = k, all = n)));
        }
        Some((STEPS, c.at, format!("{}%", STEPS - c.at)))
    }

    /// 往下一层是往哪边挪一格：打印的从下往上数，滑杆的最上面是最后一层。
    pub fn onward(&self) -> i64 {
        let up = |c: &Cut| self.layers.is_some() && c.side == Side::Level && !c.other;
        if self.cut.as_ref().is_some_and(up) {
            -1
        } else {
            1
        }
    }

    /// 到头了说什么。
    pub fn at_the_end(&self) -> &'static str {
        let first = self.cut.as_ref().is_none_or(|c| c.at == 0) == (self.onward() > 0);
        let layered =
            self.layers.is_some() && (self.cut.as_ref()).is_some_and(|c| c.side == Side::Level);
        match (layered, first) {
            (true, true) => t!("已经是第一层"),
            (true, false) => t!("已经是最后一层"),
            (false, true) => t!("已到达开头"),
            (false, false) => t!("已到达末尾"),
        }
    }

    /// 切到第几格；到头了返回假。
    pub fn cut_to(&mut self, at: i64) -> bool {
        let Some((all, now, _)) = self.cut() else {
            return false;
        };
        let to = at.clamp(0, i64::from(all) - 1) as u32;
        if let Some(c) = self.cut.as_mut().filter(|_| to != now) {
            c.at = to;
            self.close();
            self.drawn = None;
        }
        to != now
    }

    fn sections(&self) -> Sections {
        let plane = (self.cut.as_ref()).and_then(|c| c.plane(&self.bounds, self.layers.as_deref()));
        Sections {
            planes: plane.into_iter().collect(),
            section_box: None,
        }
    }

    /// 把剖开的口子封上，看得出哪儿是实心的。
    fn close(&mut self) {
        let all = self.sections();
        let mesh = match &self.act {
            Some(a) if a.last.is_some() => None,
            Some(a) => Some(&a.posed),
            None => self.model.as_ref().map(|m| &*m.mesh),
        };
        let mesh = mesh
            .filter(|m| self.layers.is_none() && m.triangle_count() <= CAPPED)
            .filter(|_| !all.is_empty());
        let caps = mesh.and_then(|m| {
            let caps = section::caps(m, None, &all).mesh?;
            let mut stage = STAGE.get()?.lock().ok()?;
            let (gpu, r) = stage.mesh();
            Some(r.upload_caps(gpu, &caps))
        });
        if let Some(c) = &mut self.cut {
            c.caps = caps;
        }
    }

    /// 还有数据没传完。
    pub fn busy(&self) -> bool {
        match &self.what {
            What::Cloud { gpu, .. } => !gpu.complete(),
            What::Splats(g) => !g.complete() || g.sorting(),
            What::Tiles(t) => {
                t.reading.is_some() || t.points.as_ref().is_some_and(|(_, g)| !g.complete())
            }
            _ => false,
        }
    }

    /// 画到 `size` 物理像素的贴图上；和上次一样就返回 `None`。
    /// `unit` 是一个逻辑像素有几个物理像素。
    pub fn paint(&mut self, size: (u32, u32), unit: f32) -> Paint {
        // 后台正在传别的模型，等下一次。
        let Some(mut stage) = STAGE.get().and_then(|s| s.try_lock().ok()) else {
            return Paint::Later;
        };
        let stage = &mut *stage;
        let mut fresh = self.feed(stage);
        self.refit((size.0 as f32, size.1 as f32));
        if let What::Tiles(t) = &mut self.what {
            fresh |= t.follow(&self.cam, &self.bounds, size);
        }
        let now = Drawn {
            cam: self.cam,
            size,
            unit,
        };
        if !fresh && self.drawn == Some(now) {
            return if self.busy() {
                Paint::Later
            } else {
                Paint::Same
            };
        }
        self.drawn = Some(now);
        let texture = self.draw(stage, size, unit);
        Paint::New(texture, self.busy())
    }

    /// 把读好的数据分批传上去；画面因此变了就返回真。
    fn feed(&mut self, stage: &mut Stage) -> bool {
        if let (What::Mesh { gpu: g, .. }, Some(a)) = (&mut self.what, &mut self.act) {
            let (gpu, r) = stage.mesh();
            return a.go() && r.repose(gpu, g, &a.posed);
        }
        let gpu = &stage.gpu;
        match &mut self.what {
            What::Cloud { model, gpu: g, .. } => {
                let r = stage.points.get_or_insert_with(|| PointRenderer::new(gpu));
                let changed = g.feed(r, gpu, &model.loading);
                if changed {
                    self.bounds = g.bounds;
                }
                changed
            }
            What::Splats(g) => {
                let landed = g.sorting();
                g.feed(gpu) | landed
            }
            What::Tiles(t) => {
                let r = stage.points.get_or_insert_with(|| PointRenderer::new(gpu));
                t.points
                    .as_mut()
                    .is_some_and(|(m, g)| g.feed(r, gpu, &m.loading))
            }
            _ => false,
        }
    }

    fn draw(&mut self, stage: &mut Stage, size: (u32, u32), unit: f32) -> wgpu::Texture {
        let cuts = self.sections();
        let rect = [0, 0, size.0, size.1];
        let view = |shading| View {
            rect,
            camera: self.cam,
            shading,
            grid: self.grid,
            scale: unit,
        };
        let gpu = &stage.gpu;
        let show = stage.show.get_or_insert_with(|| Show::new(&gpu.device));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let target = show.begin(&gpu.device, &mut enc, size);
        let points = |n: usize, colour| PointView {
            rect,
            camera: self.cam,
            grid: self.grid,
            scale: unit,
            colour,
            size: dot(size, unit, n),
            world: false,
            edl: true,
            budget: POINTS,
        };
        // 画完还原：这几套管线所有文件共用。
        let caps = self.cut.as_ref().and_then(|c| c.caps.as_ref());
        match &mut self.what {
            What::Mesh { gpu: g, shading } => {
                let r = stage.mesh.get_or_insert_with(|| MeshRenderer::new(gpu));
                // 会动的，镜头对着整段动画的地方，不跟着姿势变。
                r.set_frame(self.act.is_some().then_some(self.bounds));
                r.set_sections(&cuts);
                r.draw_sectioned(gpu, &mut enc, &target, size, g, caps, &view(*shading));
                r.set_frame(None);
                r.set_sections(&Sections::default());
            }
            What::Molecule {
                gpu: g, cartoon, ..
            } => {
                let r = stage.mesh.get_or_insert_with(|| MeshRenderer::new(gpu));
                r.draw_scene(
                    gpu,
                    &mut enc,
                    &target,
                    size,
                    cartoon.as_ref(),
                    Some(g),
                    &view(Shading::Shaded),
                );
            }
            What::Tracts(g) => {
                let r = stage.mesh.get_or_insert_with(|| MeshRenderer::new(gpu));
                r.draw_scene(
                    gpu,
                    &mut enc,
                    &target,
                    size,
                    None,
                    Some(g),
                    &view(Shading::Shaded),
                );
            }
            What::Cloud { gpu: g, colour, .. } => {
                let r = stage.points.get_or_insert_with(|| PointRenderer::new(gpu));
                r.set_frame(None);
                let v = points(g.len(), *colour);
                r.set_sections(&cuts);
                r.draw(gpu, &mut enc, &target, size, g, &v);
                r.set_sections(&Sections::default());
            }
            What::Splats(g) => {
                let r = stage.splats.get_or_insert_with(|| SplatRenderer::new(gpu));
                let v = SplatView {
                    rect,
                    camera: self.cam,
                    grid: self.grid,
                };
                r.draw(gpu, &mut enc, &target, size, g, &v);
            }
            What::Tiles(t) => {
                let m = stage.mesh.get_or_insert_with(|| MeshRenderer::new(gpu));
                let r = stage.points.get_or_insert_with(|| PointRenderer::new(gpu));
                m.set_frame(Some(self.bounds));
                r.set_frame(Some(self.bounds));
                m.set_sections(&cuts);
                r.set_sections(&cuts);
                if let Some(g) = &t.mesh {
                    m.draw(gpu, &mut enc, &target, size, g, &view(Shading::Shaded));
                }
                if let Some((_, g)) = &mut t.points {
                    let v = points(g.len(), PointColour::Rgb);
                    let under = t.mesh.is_some().then(|| m.depth()).flatten();
                    r.draw_over(gpu, &mut enc, &target, size, g, &v, under);
                }
                m.set_frame(None);
                r.set_frame(None);
                m.set_sections(&Sections::default());
                r.set_sections(&Sections::default());
            }
        }
        let out = show.finish(&gpu.device, &mut enc);
        gpu.queue.submit([enc.finish()]);
        out
    }
}

/// 点画多大：点少就大一些，铺得开。
fn dot((w, h): (u32, u32), unit: f32, n: usize) -> f32 {
    let room = f64::from(w) * f64::from(h) / f64::from(unit * unit) / n.max(1) as f64;
    (room.sqrt() * 0.45).clamp(1.5, 7.0) as f32
}

impl Scene {
    /// 有一部分读不出来，画面里缺着。
    pub fn lost(&self) -> bool {
        matches!(&self.what, What::Tiles(t) if t.lost)
    }
}

pub enum Paint {
    /// 和上次一样。
    Same,
    /// 现在画不了，或者还在等数据，下一次刷新再来。
    Later,
    /// 新画面，和还要不要接着刷新。
    New(wgpu::Texture, bool),
}

impl Tiles {
    /// 镜头变了就在后台读该读的那些片，读好换上。
    fn follow(&mut self, cam: &Camera, b: &Bounds, size: (u32, u32)) -> bool {
        let mut fresh = false;
        if let Some(rx) = &self.reading {
            match rx.try_recv() {
                Ok(Ok(Some((shown, mesh, points)))) => {
                    self.shown = shown;
                    self.mesh = mesh;
                    self.points = points;
                    self.reading = None;
                    fresh = true;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Ok(Ok(None)) => self.reading = None,
                Ok(Err(())) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.reading = None;
                    self.lost = true;
                }
            }
        }
        if self.asked == Some((*cam, size)) {
            return fresh;
        }
        self.asked = Some((*cam, size));
        let p = cam.pose(b, size.0.into(), size.1.into());
        let view = Tiles3dView {
            eye: p.eye,
            dir: p.direction,
            up: p.up,
            fov_y: p.fov,
            ortho_height: (p.projection == Projection::Orthographic).then_some(p.height),
            width_px: size.0.into(),
            height_px: size.1.into(),
        };
        let (tx, rx) = mpsc::channel();
        let (model, shown) = (self.model.clone(), self.shown.clone());
        self.reading = Some(rx);
        specular_thread::spawn("ariadne-tiles", move || {
            let _ = tx.send(read_tiles(&model, &view, &shown));
        });
        fresh
    }
}

/// 该显示的和已经显示的一样就返回 `None`，读不出来就是 `Err`。
fn read_tiles(model: &Tiles3dModel, view: &Tiles3dView, shown: &[u32]) -> Result<Option<Read>, ()> {
    let want = model.select(view);
    if want.is_empty() || want == shown {
        return Ok(None);
    }
    let s = model.scene(&want, &CancelToken::new()).map_err(|_| ())?;
    let mesh = match &s.mesh {
        Some(m) => {
            let stage = STAGE.get().and_then(|s| s.lock().ok());
            Some(upload(&mut *stage.ok_or(())?, m))
        }
        None => None,
    };
    let points = s.points.map(|m| {
        let g = PointsGpu::new(&m.loading);
        (m, g)
    });
    Ok(Some((want, mesh, points)))
}

/// 渲染器画的是线性光、范围更大的颜色；这里转成屏幕上的颜色，底子留透明。
struct Show {
    pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    scene: Option<wgpu::Texture>,
    out: Vec<wgpu::Texture>,
    next: usize,
}

const OUTPUTS: usize = 3;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Show {
    fn new(device: &wgpu::Device) -> Show {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ariadne scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ariadne scene"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Show {
            layout: pipe.get_bind_group_layout(0),
            pipe,
            scene: None,
            out: Vec::new(),
            next: 0,
        }
    }

    /// 清空的画布。
    fn begin(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        size: (u32, u32),
    ) -> wgpu::TextureView {
        let fits = |t: &wgpu::Texture| (t.width(), t.height()) == size;
        if !self.scene.as_ref().is_some_and(fits) {
            let make = |format, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("ariadne scene"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: usage
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
            };
            self.scene = Some(make(
                specular_gfx::compose::HDR,
                wgpu::TextureUsages::empty(),
            ));
            // 界面可能还在用上一张，几张轮流写。
            self.out = (0..OUTPUTS)
                .map(|_| make(FORMAT, wgpu::TextureUsages::COPY_SRC))
                .collect();
        }
        let view = self
            .scene
            .as_ref()
            .expect("上面刚建好")
            .create_view(&Default::default());
        pass(enc, &view);
        view
    }

    fn finish(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder) -> wgpu::Texture {
        self.next = (self.next + 1) % OUTPUTS;
        let out = self.out[self.next].clone();
        let from = self
            .scene
            .as_ref()
            .expect("begin 建的")
            .create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne scene"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&from),
            }],
        });
        let to = out.create_view(&Default::default());
        let mut p = pass(enc, &to);
        p.set_pipeline(&self.pipe);
        p.set_bind_group(0, &bind, &[]);
        p.draw(0..3, 0..1);
        drop(p);
        out
    }
}

fn pass<'a>(enc: &'a mut wgpu::CommandEncoder, to: &wgpu::TextureView) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ariadne scene"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 点越多画得越小，但总看得见。
    #[test]
    fn few_points_are_drawn_larger() {
        let at = |n| dot((1600, 1000), 1.0, n);
        assert_eq!(at(10), 7.0);
        assert!(at(20_000) > at(200_000));
        assert_eq!(at(50_000_000), 1.5);
    }

    #[test]
    fn planes_cut_where_the_bar_says() {
        let b = Bounds {
            min: [0.0, -10.0, 0.0],
            max: [10.0, 10.0, 0.6],
        };
        let cut = |side, other, at| Cut {
            side,
            other,
            at,
            caps: None,
        };
        let keeps = |c: Cut, l: Option<&[f32]>, p: [f64; 3]| {
            c.plane(&b, l).is_none_or(|s| s.distance(p) <= 0.0)
        };
        assert!(cut(Side::Left, false, 0).plane(&b, None).is_none());
        let half = |o| cut(Side::Left, o, 50);
        assert!(keeps(half(false), None, [4.9, 0.0, 0.0]));
        assert!(!keeps(half(false), None, [5.1, 0.0, 0.0]));
        assert!(!keeps(half(true), None, [4.9, 0.0, 0.0]));
        // 前面先切掉。
        let front = || cut(Side::Front, false, 25);
        assert!(!keeps(front(), None, [0.0, -6.0, 0.0]));
        assert!(keeps(front(), None, [0.0, -4.0, 0.0]));
        // 三层里拿掉顶上一层，剩下的正好到第二层的顶。
        let l = Some(&[0.2, 0.4, 0.6][..]);
        let one = |o| cut(Side::Level, o, 1);
        assert!(keeps(one(false), l, [0.0, 0.0, 0.4]));
        assert!(!keeps(one(false), l, [0.0, 0.0, 0.41]));
        assert!(!keeps(one(true), l, [0.0, 0.0, 0.2]));
        assert!(keeps(one(true), l, [0.0, 0.0, 0.21]));
    }
}
