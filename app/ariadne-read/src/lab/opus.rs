//! 布鲁克 OPUS（`.0`、`.1` ……）：目录里每一条写着是什么、多长、在哪儿。数据和说明它的参数
//! 分开放，种类对得上的是一对。

use ariadne_lang::{t, tf};
use specular_decode::specular_spectra::{Axis, Plot, Spectra, Technique};

use super::{Read, double, even, facts, int, number, plot, singles, size, waves, word};

pub fn is(b: &[u8]) -> bool {
    b.starts_with(&[0x0A, 0x0A, 0xFE, 0xFE])
}

/// 目录里的一条。
#[derive(Clone, Copy, Debug)]
struct Block {
    kind: u32,
    from: usize,
    len: usize,
}

impl Block {
    fn bits(&self, from: u32, n: u32) -> u32 {
        self.kind >> from & ((1 << n) - 1)
    }

    /// 1 是样品，2 是参考，3 是两个相比的。
    fn whose(&self) -> u32 {
        self.bits(2, 2)
    }

    /// 0 是数据，1 是数据的参数，别的是仪器、采集之类的参数。
    fn part(&self) -> u32 {
        self.bits(4, 6)
    }

    fn what(&self) -> u32 {
        self.bits(10, 5)
    }

    fn form(&self) -> u32 {
        self.bits(19, 3)
    }

    /// 参数和数据是不是一对：除了那几位都一样。
    fn pair(&self, other: &Block) -> bool {
        const PART: u32 = 0x3F << 4;
        (self.kind ^ other.kind) & 0x003F_FFFF & !PART == 0
    }
}

#[derive(Clone, Debug)]
enum Value {
    Number(f64),
    Text(String),
}

struct Params(Vec<(String, Value)>);

impl Params {
    fn read(b: &[u8], block: &Block) -> Params {
        let mut out = Vec::new();
        let end = block.from.saturating_add(block.len).min(b.len());
        let mut at = block.from;
        while at + 8 <= end && out.len() < 4096 {
            let Some(name) = word(b, at, 3).filter(|n| n != "END") else {
                break;
            };
            let (Some(kind), Some(len)) = (super::low(b, at + 4), super::low(b, at + 6)) else {
                break;
            };
            let len = usize::from(u16::from_le_bytes(len)) * 2;
            let value = match i16::from_le_bytes(kind) {
                0 => int(b, at + 8).map(|v| Value::Number(f64::from(v as i32))),
                1 => double(b, at + 8).map(Value::Number),
                _ => word(b, at + 8, len).map(Value::Text),
            };
            out.extend(value.map(|v| (name, v)));
            at += 8 + len;
        }
        Params(out)
    }

    fn get(&self, name: &str) -> Option<&Value> {
        self.0.iter().find(|p| p.0 == name).map(|p| &p.1)
    }

    fn number(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            Value::Number(v) => Some(*v).filter(|v| v.is_finite()),
            Value::Text(s) => s.trim().parse().ok(),
        }
    }

    fn text(&self, name: &str) -> Option<String> {
        Some(match self.get(name)? {
            Value::Number(v) => number(*v),
            Value::Text(s) => s.clone(),
        })
    }
}

fn y_axis(what: u32) -> &'static str {
    match what {
        1 => "Single beam",
        2 => "Interferogram",
        3 => "Phase",
        4 | 19 => "Absorbance",
        5 | 18 => "Transmittance",
        6 => "Kubelka-Munk",
        11 => "Emission",
        12 => "Reflectance",
        14 => "Power",
        15 => "log(1/R)",
        16 => "ATR",
        17 => "Photoacoustic",
        _ => "Intensity",
    }
}

fn x_axis(unit: &str, raman: bool) -> Axis {
    match unit {
        "" | "WN" => waves(raman),
        "MI" | "WL" => Axis::new("Wavelength", "µm", false),
        "NM" => Axis::new("Wavelength", "nm", false),
        "LGW" => Axis::new("log Wavenumber", "", true),
        "SEC" => Axis::new("Time", "s", false),
        "MIN" => Axis::new("Time", "min", false),
        "PNT" => Axis::new("Data point", "", false),
        other => Axis::new("X", other, false),
    }
}

/// 一段数据画成一页。
fn page(b: &[u8], d: &Block, state: &Params) -> Option<Plot> {
    let end = d.from.saturating_add(d.len).min(b.len());
    let raw = b.get(d.from..end)?;
    let mut y = match state.number("DPF") {
        Some(2.0) => (raw.as_chunks::<4>().0.iter())
            .map(|c| f64::from(i32::from_le_bytes(*c)))
            .collect(),
        _ => singles(raw),
    };
    let n = state.number("NPT").filter(|n| *n >= 1.0)? as usize;
    // 压缩着存的在后面，前面是别的；一般的后面补了几个。
    if d.form() == 4 && y.len() > n {
        y.drain(..y.len() - n);
    }
    y.truncate(n);
    let by = state.number("CSF").filter(|v| *v != 0.0).unwrap_or(1.0);
    y.iter_mut().for_each(|v| *v *= by);
    let raman = d.what() == 10;
    let unit = match d.what() {
        2 => "PNT".to_owned(),
        _ => state.text("DXU").unwrap_or_default(),
    };
    let (first, last) = match (state.number("FXV"), state.number("LXV")) {
        (Some(a), Some(b)) if d.what() != 2 && a != b => (a, b),
        _ => (0.0, (y.len().max(2) - 1) as f64),
    };
    let at = even(first, last, y.len());
    let name = y_axis(d.what());
    let own = crate::spectra::axis(name);
    let title = match d.whose() {
        1 => tf!("{name}（样品）", name = own),
        2 => tf!("{name}（参考）", name = own),
        _ => own,
    };
    let mut p = plot(
        title,
        x_axis(&unit, raman),
        Axis::new(name, "", false),
        at,
        y,
    );
    p.notes = match d.bits(17, 2) {
        1 => vec![t!("一阶导数").to_owned()],
        2 => vec![t!("二阶导数").to_owned()],
        3 => vec![t!("高阶导数").to_owned()],
        _ => Vec::new(),
    };
    Some(p)
}

pub fn read(b: &[u8]) -> Read {
    let (from, count) = (size(b, 12)?, size(b, 20)?);
    let all: Vec<Block> = (0..count.min(4096))
        .map_while(|i| {
            let at = from.checked_add(i * 12)?;
            Some(Block {
                kind: int(b, at)?,
                len: size(b, at + 4)?.saturating_mul(4),
                from: size(b, at + 8)?,
            })
        })
        .collect();
    let states: Vec<(&Block, Params)> = (all.iter().filter(|s| s.part() == 1))
        .map(|s| (s, Params::read(b, s)))
        .collect();
    let mut data: Vec<&Block> = (all.iter())
        .filter(|d| d.part() == 0 && !matches!(d.what(), 0 | 13) && d.form() != 5)
        .collect();
    let series = data.iter().filter(|d| d.form() == 2).count();
    data.retain(|d| d.form() != 2);
    // 算好的结果在前，样品、参考的单光束在后，干涉图和相位最后。
    data.sort_by_key(|d| {
        let raw = matches!(d.what(), 2 | 3);
        (raw, if d.whose() == 0 { 0 } else { 4 - d.whose() }, d.from)
    });
    data.sort_by_key(|d| (matches!(d.what(), 2 | 3), matches!(d.whose(), 1 | 2)));
    let mut used = vec![false; states.len()];
    let mut pages = Vec::new();
    let mut kind = Technique::Infrared;
    for d in data {
        let fits = |i: &usize| {
            let (s, p) = &states[*i];
            let n = p.number("NPT").unwrap_or(0.0);
            s.pair(d) && n >= 1.0 && n * 4.0 <= d.len as f64
        };
        let mut own = (0..states.len()).filter(fits);
        let first = own.next();
        let Some(i) = first
            .filter(|i| !used[*i])
            .or_else(|| own.find(|i| !used[*i]))
        else {
            continue;
        };
        used[i] = true;
        if let Some(p) = page(b, d, &states[i].1) {
            if d.what() == 10 && pages.is_empty() {
                kind = Technique::Raman;
            }
            pages.push(p);
        }
    }
    let mut facts = facts("OPUS", kind);
    let more: Vec<Params> = (all.iter().filter(|p| p.part() > 1))
        .map(|p| Params::read(b, p))
        .collect();
    let find = |name: &str| more.iter().find_map(|p| p.text(name));
    facts.title = find("SNM");
    facts.instrument = find("INS");
    facts.origin = find("CNM");
    let (day, time) = states
        .iter()
        .find_map(|s| Some((s.1.text("DAT")?, s.1.text("TIM").unwrap_or_default())))
        .unwrap_or_default();
    facts.date = Some(format!("{day} {time}").trim().to_owned()).filter(|d| !d.is_empty());
    for (name, label, unit) in [
        ("SFM", t!("样品形态"), ""),
        ("NSS", t!("扫描次数"), ""),
        ("NSR", t!("背景扫描次数"), ""),
        ("RES", t!("分辨率"), " cm⁻¹"),
        ("EXP", t!("实验方法"), ""),
        ("SRC", t!("光源"), ""),
        ("BMS", t!("分束器"), ""),
        ("DTC", t!("检测器"), ""),
    ] {
        let own = find(name).filter(|v| !v.is_empty());
        (facts.fields).extend(own.map(|v| (label.to_owned(), format!("{v}{unit}"))));
    }
    if series > 0 {
        facts
            .warnings
            .push(tf!("未显示的时间序列：{n}", n = series));
    }
    Some(Spectra { facts, pages })
}
