//! Olympus FluoView（OIF、OIB）和 Zeiss AxioVision（ZVI）的显微镜图像。
//!
//! 每个平面单独存着：OIF 是旁边文件夹里的一个个 TIFF，OIB 把同样的文件装进一个复合文件，
//! ZVI 是复合文件里的一条条记录。这里读出各平面和它们的通道、层、时刻，按 OME-TIFF 的写法
//! 在内存里拼好，交给上游合成和翻看。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_cfb::Cfb;
use specular_core::Source;
use specular_decode::{DecodeError, Format, Result, Session};

use crate::facts::{self, Facts};

/// 所有平面加起来最多这么大。
const MOST: u64 = 3 << 30;
/// 最多这么多个平面。
const PLANES: usize = 100_000;

/// 这是哪家的，写在信息里。
pub fn name(path: &Path) -> Option<&'static str> {
    match crate::extension(path).as_str() {
        "oif" => Some("Olympus FluoView (OIF)"),
        "oib" => Some("Olympus FluoView (OIB)"),
        "zvi" => Some("Zeiss AxioVision (ZVI)"),
        _ => None,
    }
}

pub fn is(ext: &str, b: &[u8]) -> bool {
    match ext {
        "oif" => ini(b).contains_key("ProfileSaveInfo"),
        "oib" | "zvi" => specular_cfb::sniff(b),
        _ => false,
    }
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let own = match crate::extension(source.path()).as_str() {
        "oif" => oif(source)?,
        "oib" => oib(source.bytes())?,
        _ => zvi(source.bytes())?,
    };
    let (tiff, blank) = own.tiff()?;
    let made = Arc::new(Source::from_vec(source.path(), tiff));
    let mut lacks = Vec::new();
    if blank > 0 {
        lacks.push(tf!("缺少 {n} 个图像平面，以空白显示", n = blank));
    }
    if own.tiles > 1 {
        lacks.push(tf!("图像由 {n} 块拼接而成，仅显示第一块", n = own.tiles));
    }
    crate::remarks::put(&made, lacks);
    if !own.rows.is_empty() {
        let title = t!("显微镜图像").into();
        facts::put(
            &made,
            Facts {
                title,
                rows: own.rows,
            },
        );
    }
    // 带 OME 说明的 TIFF 和切片扫描归同一个解码器，它自己认得出是哪一种。
    crate::registry().open_as(made, Format::Svs)
}

/// 一个平面在哪个通道、哪一层、哪个时刻。
type Place = (u32, u32, u32);

/// 一整套平面。
#[derive(Default)]
struct Stack {
    size: (u32, u32),
    /// 一个样本几个字节。
    bytes: u32,
    /// 一个像素几个样本：3 是彩色。
    samples: u32,
    planes: BTreeMap<Place, Vec<u8>>,
    channels: BTreeMap<u32, Channel>,
    /// 横、竖、层间，微米；时刻之间，秒。
    step: [Option<f64>; 4],
    zoom: Option<f64>,
    tiles: usize,
    rows: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct Channel {
    name: String,
    /// 红、绿、蓝。
    colour: Option<[u8; 3]>,
    emission: Option<f64>,
}

impl Stack {
    /// 拼成 OME-TIFF，和其中空白的平面有几个。
    fn tiff(&self) -> Result<(Vec<u8>, usize)> {
        let each = |f: fn(&Place) -> u32| -> Vec<u32> {
            let all: BTreeSet<u32> = self.planes.keys().map(f).collect();
            all.into_iter().collect()
        };
        let (cs, zs, ts) = (each(|p| p.0), each(|p| p.1), each(|p| p.2));
        let count = cs
            .len()
            .checked_mul(zs.len())
            .and_then(|n| n.checked_mul(ts.len()))
            .filter(|&n| n <= PLANES)
            .ok_or(DecodeError::TooLarge)?;
        let (w, h) = self.size;
        if count == 0 || w == 0 || h == 0 {
            return Err(crate::broken());
        }
        let long = u64::from(w) * u64::from(h) * u64::from(self.bytes * self.samples);
        if long.saturating_mul(count as u64) > MOST {
            return Err(DecodeError::TooLarge);
        }
        let long = long as usize;
        let mut out = Vec::new();
        out.try_reserve_exact((long + 256) * count + 65536)
            .map_err(|_| DecodeError::TooLarge)?;
        out.extend(b"II*\0\0\0\0\0");
        let words = self.xml(&cs, zs.len(), ts.len());
        let mut link = 4;
        let mut blank = 0;
        for &t in &ts {
            for &z in &zs {
                for &c in &cs {
                    let at = out.len() as u32;
                    match self.planes.get(&(c, z, t)) {
                        Some(d) => {
                            let n = d.len().min(long);
                            out.extend(&d[..n]);
                            out.resize(at as usize + long, 0);
                        }
                        None => {
                            blank += 1;
                            out.resize(at as usize + long, 0);
                        }
                    }
                    let text = (link == 4).then_some(words.as_bytes());
                    link = self.directory(&mut out, link, (at, long as u32), text);
                }
            }
        }
        Ok((out, blank))
    }

    /// 一个平面的目录，写在它的像素后面；`link` 是上一个目录里指向这里的地方。
    fn directory(
        &self,
        out: &mut Vec<u8>,
        link: usize,
        (at, long): (u32, u32),
        text: Option<&[u8]>,
    ) -> usize {
        if out.len() % 2 == 1 {
            out.push(0);
        }
        let bits = self.bytes * 8;
        let depth = out.len() as u32;
        if self.samples > 1 {
            for _ in 0..self.samples {
                out.extend((bits as u16).to_le_bytes());
            }
        }
        let words = out.len() as u32;
        if let Some(t) = text {
            out.extend(t);
            out.push(0);
            if out.len() % 2 == 1 {
                out.push(0);
            }
        }
        let here = out.len() as u32;
        out[link..link + 4].copy_from_slice(&here.to_le_bytes());
        let mut all: Vec<(u16, u16, u32, u32)> = vec![
            (256, 4, 1, self.size.0),
            (257, 4, 1, self.size.1),
            (
                258,
                3,
                self.samples,
                if self.samples > 1 { depth } else { bits },
            ),
            (259, 3, 1, 1),
            (262, 3, 1, if self.samples > 1 { 2 } else { 1 }),
        ];
        if let Some(t) = text {
            all.push((270, 2, t.len() as u32 + 1, words));
        }
        all.extend([
            (273, 4, 1, at),
            (277, 3, 1, self.samples),
            (278, 4, 1, self.size.1),
            (279, 4, 1, long),
        ]);
        out.extend((all.len() as u16).to_le_bytes());
        for (tag, kind, n, v) in all {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(n.to_le_bytes());
            out.extend(v.to_le_bytes());
        }
        out.extend([0; 4]);
        out.len() - 4
    }

    fn xml(&self, cs: &[u32], z: usize, t: usize) -> String {
        let c = cs.len();
        let mut s = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><OME xmlns=\"http://www.openmicroscopy.org/Schemas/OME/2016-06\">",
        );
        if let Some(m) = self.zoom {
            let _ = write!(
                s,
                "<Instrument ID=\"Instrument:0\"><Objective ID=\"Objective:0\" NominalMagnification=\"{m}\"/></Instrument>",
            );
        }
        let _ = write!(
            s,
            "<Image ID=\"Image:0\"><Pixels ID=\"Pixels:0\" DimensionOrder=\"XYCZT\" Type=\"uint{}\" SizeX=\"{}\" SizeY=\"{}\" SizeZ=\"{z}\" SizeC=\"{}\" SizeT=\"{t}\"",
            self.bytes * 8,
            self.size.0,
            self.size.1,
            c * self.samples as usize,
        );
        for (k, v) in [
            "PhysicalSizeX",
            "PhysicalSizeY",
            "PhysicalSizeZ",
            "TimeIncrement",
        ]
        .iter()
        .zip(self.step)
        {
            if let Some(v) = v.filter(|v| *v > 0.0 && v.is_finite()) {
                let _ = write!(s, " {k}=\"{v}\"");
            }
        }
        s.push('>');
        for (i, c) in cs.iter().enumerate() {
            let own = self.channels.get(c).cloned().unwrap_or_default();
            let _ = write!(
                s,
                "<Channel ID=\"Channel:0:{i}\" SamplesPerPixel=\"{}\" Name=\"{}\"",
                self.samples,
                quick_xml::escape::escape(&own.name),
            );
            if let Some([r, g, b]) = own.colour {
                let _ = write!(s, " Color=\"{}\"", i32::from_be_bytes([r, g, b, 255]));
            }
            if let Some(e) = own.emission {
                let _ = write!(s, " EmissionWavelength=\"{e}\"");
            }
            s.push_str("/>");
        }
        let _ = write!(
            s,
            "<TiffData IFD=\"0\" PlaneCount=\"{}\"/></Pixels></Image></OME>",
            c * z * t,
        );
        s
    }
}

// Olympus

type Ini = BTreeMap<String, BTreeMap<String, String>>;

/// 分节的设置，一般是 UTF-16。
fn ini(b: &[u8]) -> Ini {
    let text = crate::mail::plain_text(b);
    let mut all = Ini::new();
    let mut now = String::new();
    for l in text.lines().map(str::trim) {
        if let Some(s) = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            now = s.to_owned();
            all.entry(now.clone()).or_default();
        } else if let Some((k, v)) = l.split_once('=') {
            let v = v.trim().trim_matches('"').to_owned();
            all.entry(now.clone())
                .or_default()
                .insert(k.trim().to_owned(), v);
        }
    }
    all
}

fn number(s: Option<&String>) -> Option<f64> {
    s?.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

/// 换成微米（长度）或秒（时间）。
fn unit(v: f64, s: Option<&String>) -> f64 {
    match s.map(|s| s.trim().to_lowercase()).as_deref() {
        Some("nm") => v / 1000.0,
        Some("mm") => v * 1000.0,
        Some("ms") => v / 1000.0,
        Some("min") => v * 60.0,
        _ => v,
    }
}

/// `s_C001Z002T003.tif`：各个字母后面的数。参考图（`-R`）和缩略图不算。
fn placed(name: &str) -> Option<(u32, u32, u32, u32)> {
    let stem = name.to_ascii_uppercase();
    let stem = stem.strip_suffix(".TIF").or(stem.strip_suffix(".TIFF"))?;
    let mut rest = stem.rsplit_once('_')?.1;
    if rest.is_empty() {
        return None;
    }
    let mut at = (0, 0, 0, 0);
    while let Some(c) = rest.chars().next() {
        let tail = rest.get(1..)?;
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        let v: u32 = tail[..n].parse().ok()?;
        match c {
            'C' => at.0 = v,
            'Z' => at.1 = v,
            'T' => at.2 = v,
            'L' => at.3 = v,
            _ => return None,
        }
        rest = &tail[n..];
    }
    Some(at)
}

fn oif(source: &Arc<Source>) -> Result<Stack> {
    let path = source.path();
    let whole = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let folder = [
        format!("{whole}.files"),
        format!("{stem}.files"),
        stem.into_owned(),
    ]
    .iter()
    .map(|n| path.with_file_name(n))
    .find(|p| p.is_dir())
    .ok_or_else(|| crate::told(tf!("缺少文件夹 {name}", name = format!("{whole}.files"))))?;
    let mut all = Vec::new();
    for e in std::fs::read_dir(&folder)?.flatten().take(PLANES) {
        let name = e.file_name().to_string_lossy().into_owned();
        if placed(&name).is_some() {
            all.push((name, e.path()));
        }
    }
    olympus(&ini(source.bytes()), &all, &|p| {
        Source::open(p).ok().map(|s| s.bytes().to_vec())
    })
}

fn oib(b: &[u8]) -> Result<Stack> {
    let file = Cfb::open(b).map_err(|_| crate::broken())?;
    let info = file
        .list()
        .map(|(p, _)| p.to_owned())
        .find(|p| p.to_ascii_lowercase().ends_with("oibinfo.txt"))
        .and_then(|p| file.read(&p).ok())
        .ok_or_else(crate::broken)?;
    // 流的名字换成原来的文件名；所在的文件夹不影响辨认。
    let names: BTreeMap<String, String> = ini(&info).into_values().flatten().collect();
    let mut main = None;
    let mut all = Vec::new();
    for (p, _) in file.list() {
        let own = p.rsplit('/').next().unwrap_or(p);
        let Some(v) = names.get(own) else {
            continue;
        };
        let name = v.rsplit(['/', '\\']).next().unwrap_or(v).to_owned();
        if name.to_ascii_lowercase().ends_with(".oif") {
            main = Some(p.to_owned());
        } else if placed(&name).is_some() {
            all.push((name, p.to_owned()));
        }
    }
    let main = main
        .and_then(|p| file.read(&p).ok())
        .ok_or_else(crate::broken)?;
    olympus(&ini(&main), &all, &|p| {
        file.read(p).ok().map(|b| b.into_owned())
    })
}

/// 设置和各平面的 TIFF 合成一套；`read` 按 `all` 里的记号取内容。
fn olympus<P>(
    main: &Ini,
    all: &[(String, P)],
    read: &dyn Fn(&P) -> Option<Vec<u8>>,
) -> Result<Stack> {
    let mut s = Stack {
        samples: 1,
        bytes: 2,
        ..Stack::default()
    };
    // 光谱扫描：每个波段当一个通道。
    let bands: BTreeSet<(u32, u32)> = all
        .iter()
        .filter_map(|(n, _)| placed(n))
        .map(|p| (p.0, p.3))
        .collect();
    let band = |c: u32, l: u32| bands.iter().position(|b| *b == (c, l)).unwrap_or(0) as u32;
    for (name, at) in all {
        let (c, z, t, l) = placed(name).expect("looked at before");
        let Some((size, deep, data)) = read(at).and_then(|b| plane(&b)) else {
            // 读不出来的留空，后面数得出来。
            continue;
        };
        if s.planes.is_empty() {
            s.size = size;
            s.bytes = deep;
        }
        if s.size == size && s.bytes == deep {
            s.planes.insert((band(c, l), z, t), data);
        }
        if s.planes.len() as u64 * u64::from(size.0) * u64::from(size.1) * u64::from(deep) > MOST {
            return Err(DecodeError::TooLarge);
        }
    }
    let empty = BTreeMap::new();
    let part = |n: &str| main.get(n).unwrap_or(&empty);
    let picture = part("Reference Image Parameter");
    for i in 0..9 {
        let a = part(&format!("Axis {i} Parameters Common"));
        let which = match a.get("AxisCode").map(|c| c.to_uppercase()).as_deref() {
            Some("X") => 0,
            Some("Y") => 1,
            Some("Z") => 2,
            Some("T") => 3,
            _ => continue,
        };
        let u = a.get("UnitName");
        let n = number(a.get("MaxSize")).unwrap_or(0.0);
        let span = number(a.get("EndPosition"))
            .zip(number(a.get("StartPosition")))
            .map(|(b, a)| (b - a).abs());
        let gaps = if which < 2 { n } else { n - 1.0 };
        s.step[which] = number(a.get("Interval"))
            .map(f64::abs)
            .filter(|v| *v > 0.0 && which > 1)
            .or_else(|| span.filter(|_| gaps > 0.0).map(|v| v / gaps))
            .map(|v| unit(v, u));
    }
    for (i, k) in ["Width", "Height"].iter().enumerate() {
        let v = number(picture.get(&format!("{k}ConvertValue"))).filter(|v| *v > 0.0);
        if let Some(v) = v {
            s.step[i] = Some(unit(v, picture.get(&format!("{k}Unit"))));
        }
    }
    for (i, (c, l)) in bands.iter().enumerate() {
        let own = part(&format!("Channel {c} Parameters"));
        let gui = part(&format!("GUI Channel {c} Parameters"));
        let get = |k: &str| own.get(k).or(gui.get(k)).filter(|v| !v.is_empty());
        let mut name = get("DyeName")
            .or(get("CH Name"))
            .cloned()
            .unwrap_or_default();
        if *l > 0 {
            let _ = write!(name, " λ{l}");
        }
        let c = Channel {
            name: name.trim().to_owned(),
            colour: None,
            emission: number(get("EmissionWavelength")).filter(|v| *v > 0.0),
        };
        s.channels.insert(i as u32, c);
    }
    let taken = part("Acquisition Parameters Common");
    let mut row = |k: &str, v: Option<&String>| {
        if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
            s.rows.push((k.to_owned(), v.trim().to_owned()));
        }
    };
    row(t!("拍摄时间"), taken.get("ImageCaputreDate"));
    row(t!("设备"), part("Version Info").get("SystemName"));
    Ok(s)
}

/// 单通道的 TIFF：大小、一个样本几个字节和像素。
fn plane(b: &[u8]) -> Option<((u32, u32), u32, Vec<u8>)> {
    let file = specular_tiff::Tiff::open(b).ok()?;
    let page = file.pages().first()?;
    let deep = u32::from(page.ifd().bits).div_ceil(8).clamp(1, 2);
    let opts = specular_tiff::DecodeOptions::default();
    let own = page
        .decode_values(b, file.little_endian, 0, None, &opts)
        .ok()?;
    let mut out = Vec::with_capacity(own.data.len() / 4 * deep as usize);
    for v in own.data.as_chunks::<4>().0 {
        let v = f32::from_ne_bytes(*v);
        if deep == 1 {
            out.push(v as u8);
        } else {
            out.extend((v as u16).to_le_bytes());
        }
    }
    Some(((own.width, own.height), deep, out))
}

// Zeiss

/// 一段字节，从前往后读。
struct Bytes<'a>(&'a [u8], usize);

/// 记录里的一个值。
#[derive(Clone, Debug, PartialEq)]
enum Value {
    None,
    Number(f64),
    Date(f64),
    Text(String),
}

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let own = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(own)
    }

    fn small(&mut self) -> Option<i16> {
        Some(i16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn int(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn real(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// 一个带类型的值。
    fn value(&mut self) -> Option<Value> {
        Some(match self.small()? {
            0 | 1 => Value::None,
            2 | 11 => Value::Number(f64::from(self.small()?)),
            3 | 19 | 22 | 23 => Value::Number(f64::from(self.int()?)),
            4 => {
                let v = f32::from_le_bytes(self.take(4)?.try_into().ok()?);
                Value::Number(f64::from(v))
            }
            5 => Value::Number(self.real()?),
            7 => Value::Date(self.real()?),
            20 | 21 => {
                let v = i64::from_le_bytes(self.take(8)?.try_into().ok()?);
                Value::Number(v as f64)
            }
            8 | 69 => {
                let n = usize::try_from(self.int()?).ok()?;
                Value::Text(words(self.take(n)?))
            }
            9 | 13 => {
                self.take(16)?;
                Value::None
            }
            63 | 65 => {
                let n = usize::try_from(self.int()?).ok()?;
                self.take(n)?;
                Value::None
            }
            66 => {
                let n = usize::try_from(self.small()?).ok()?;
                Value::Text(words(self.take(n)?))
            }
            // 不认识的：到下一个整数为止。
            _ => {
                while self.small()? != 3 {}
                self.1 -= 2;
                Value::None
            }
        })
    }
}

fn words(b: &[u8]) -> String {
    let wide: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let text = if b.len().is_multiple_of(2) && b.iter().skip(1).step_by(2).any(|&c| c == 0) {
        String::from_utf16_lossy(&wide)
    } else {
        String::from_utf8_lossy(b).into_owned()
    };
    text.trim_matches(['\0', ' ']).to_owned()
}

/// ZVI 里的一个平面：在哪里、第几块、大小、一个像素几个字节、内容。
struct Item<'a> {
    at: Place,
    tile: i32,
    size: (u32, u32),
    bytes: u32,
    data: Packed<'a>,
}

enum Packed<'a> {
    Plain(&'a [u8]),
    Zlib(&'a [u8]),
    Jpeg(&'a [u8]),
}

fn item(b: &[u8]) -> Option<Item<'_>> {
    let mut r = Bytes(b, 0);
    for _ in 0..11 {
        r.value()?;
    }
    r.take(2)?;
    let long = usize::try_from(r.int()?).ok()?;
    r.take(8)?;
    let (z, c, t) = (r.int()?, r.int()?, r.int()?);
    r.take(4)?;
    let tile = r.int()?;
    r.take(long.checked_sub(28)?)?;
    for _ in 0..5 {
        r.value()?;
    }
    r.take(4)?;
    let size = (u32::try_from(r.int()?).ok()?, u32::try_from(r.int()?).ok()?);
    r.take(4)?;
    let bytes = u32::try_from(r.int()?).ok()?;
    r.take(8)?;
    let valid = r.int()?;
    let rest = b.get(r.1..)?;
    let data = match valid {
        0 | 1 if rest.starts_with(b"WZL") => Packed::Zlib(rest.get(8..)?),
        0 | 1 => Packed::Jpeg(rest),
        _ => Packed::Plain(rest),
    };
    let place = |v: i32| u32::try_from(v).unwrap_or(0);
    (size.0 > 0 && size.1 > 0 && matches!(bytes, 1 | 2 | 3 | 6)).then(|| Item {
        at: (place(c), place(z), place(t)),
        tile,
        size,
        bytes,
        data,
    })
}

/// 标签号和值。
fn tags(b: &[u8]) -> BTreeMap<i32, Value> {
    let mut all = BTreeMap::new();
    let mut r = Bytes(b, 8);
    let Some(n) = r.int() else {
        return all;
    };
    for _ in 0..n.clamp(0, 100_000) {
        let mut one = || {
            let v = r.value()?;
            r.take(2)?;
            let id = r.int()?;
            r.take(10)?;
            Some((id, v))
        };
        let Some((id, v)) = one() else {
            break;
        };
        all.entry(id).or_insert(v);
    }
    all
}

fn zvi(b: &[u8]) -> Result<Stack> {
    let file = Cfb::open(b).map_err(|_| crate::broken())?;
    let mut found: Vec<(u32, String)> = file
        .list()
        .filter_map(|(p, _)| {
            let low = p.to_ascii_lowercase();
            let n = low
                .strip_prefix("image/item(")?
                .strip_suffix(")/contents")?;
            Some((n.parse().ok()?, p.to_owned()))
        })
        .take(PLANES)
        .collect();
    found.sort_unstable();
    let mut s = Stack::default();
    let mut tiles = BTreeSet::new();
    let mut held = 0u64;
    for (_, p) in &found {
        let Ok(own) = file.read(p) else {
            continue;
        };
        let Some(i) = item(&own) else {
            continue;
        };
        tiles.insert(i.tile);
        if tiles.first() != Some(&i.tile) {
            continue;
        }
        let samples = if i.bytes.is_multiple_of(3) { 3 } else { 1 };
        let first = s.planes.is_empty();
        if first {
            s.size = i.size;
            s.samples = samples;
            s.bytes = if matches!(i.data, Packed::Jpeg(_)) {
                1
            } else {
                i.bytes / samples
            };
        }
        if s.size != i.size || s.samples != samples {
            continue;
        }
        let long = u64::from(i.size.0) * u64::from(i.size.1) * u64::from(s.bytes * samples);
        held += long;
        if held > MOST {
            return Err(DecodeError::TooLarge);
        }
        let Some(data) = pixels(&i, long as usize, s.bytes, samples) else {
            continue;
        };
        s.planes.insert(i.at, data);
        let end = p.len() - "contents".len();
        let own = file.read(&format!("{}Tags/Contents", &p[..end]));
        let Ok(own) = own.map(|b| tags(&b)) else {
            continue;
        };
        let num = |k: i32| match own.get(&k) {
            Some(Value::Number(v)) if *v > 0.0 && v.is_finite() => Some(*v),
            _ => None,
        };
        let text = |k: i32| match own.get(&k) {
            Some(Value::Text(v)) if !v.is_empty() => Some(v.clone()),
            _ => None,
        };
        s.channels.entry(i.at.0).or_insert_with(|| Channel {
            name: text(1284).unwrap_or_default(),
            // Windows 的颜色：低位是红。
            colour: num(1282).map(|v| {
                let [r, g, b, _] = (v as i64 as u32).to_le_bytes();
                [r, g, b]
            }),
            emission: None,
        });
        if first {
            s.step = [num(769), num(772), num(775), None];
            let mut row = |k: &str, v: Option<String>| {
                s.rows.extend(v.map(|v| (k.to_owned(), v)));
            };
            row(t!("标题"), text(1537));
            row(t!("作者"), text(1538));
            row(t!("注释"), text(1540));
            row(t!("物镜"), text(2049));
        }
    }
    // 彩色照片只有一个“通道”，名字和颜色是整幅的。
    if s.samples > 1 {
        s.channels.clear();
    }
    s.tiles = tiles.len();
    Ok(s)
}

fn pixels(i: &Item, long: usize, deep: u32, samples: u32) -> Option<Vec<u8>> {
    let mut own = match i.data {
        Packed::Plain(b) => b.get(..long)?.to_vec(),
        Packed::Zlib(b) => specular_gis::codec::inflate(b, long)
            .ok()
            .filter(|d| d.len() >= long)?,
        Packed::Jpeg(b) => return jpeg(b, i.size, samples),
    };
    own.truncate(long);
    if samples == 3 {
        // 存的是蓝、绿、红。
        let n = deep as usize;
        for p in own.chunks_exact_mut(3 * n) {
            let (a, rest) = p.split_at_mut(n);
            a.swap_with_slice(&mut rest[n..]);
        }
    }
    Some(own)
}

fn jpeg(b: &[u8], size: (u32, u32), samples: u32) -> Option<Vec<u8>> {
    let own = Arc::new(Source::from_vec("a.jpg", b.to_vec()));
    let s = crate::registry().open_as(own, Format::Jpeg).ok()?;
    let r = s
        .decode(
            &specular_decode::DecodeRequest::full(1),
            &specular_core::CancelToken::new(),
        )
        .ok()?;
    let p = crate::pixels::to_rgba(r, specular_core::Orientation::NORMAL).ok()?;
    if (p.w, p.h) != size {
        return None;
    }
    let rgba = p.data.as_chunks::<4>().0;
    Some(if samples == 3 {
        rgba.iter().flat_map(|p| [p[0], p[1], p[2]]).collect()
    } else {
        rgba.iter().map(|p| p[0]).collect()
    })
}

#[cfg(test)]
mod tests;
