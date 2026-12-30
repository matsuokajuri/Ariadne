//! STEP（AP242）里写着的尺寸、公差和基准：用文字列出来。

use ariadne_lang::t;

use super::p21::{File, Val};
use crate::facts::trim;

/// 最多列多少条。
const MOST: usize = 300;

const KINDS: [&str; 15] = [
    "STRAIGHTNESS_TOLERANCE",
    "FLATNESS_TOLERANCE",
    "ROUNDNESS_TOLERANCE",
    "CYLINDRICITY_TOLERANCE",
    "LINE_PROFILE_TOLERANCE",
    "SURFACE_PROFILE_TOLERANCE",
    "ANGULARITY_TOLERANCE",
    "PERPENDICULARITY_TOLERANCE",
    "PARALLELISM_TOLERANCE",
    "POSITION_TOLERANCE",
    "COAXIALITY_TOLERANCE",
    "CONCENTRICITY_TOLERANCE",
    "SYMMETRY_TOLERANCE",
    "CIRCULAR_RUNOUT_TOLERANCE",
    "TOTAL_RUNOUT_TOLERANCE",
];

fn title(kind: &str) -> &'static str {
    match kind {
        "STRAIGHTNESS_TOLERANCE" => t!("直线度"),
        "FLATNESS_TOLERANCE" => t!("平面度"),
        "ROUNDNESS_TOLERANCE" => t!("圆度"),
        "CYLINDRICITY_TOLERANCE" => t!("圆柱度"),
        "LINE_PROFILE_TOLERANCE" => t!("线轮廓度"),
        "SURFACE_PROFILE_TOLERANCE" => t!("面轮廓度"),
        "ANGULARITY_TOLERANCE" => t!("倾斜度"),
        "PERPENDICULARITY_TOLERANCE" => t!("垂直度"),
        "PARALLELISM_TOLERANCE" => t!("平行度"),
        "POSITION_TOLERANCE" => t!("位置度"),
        "COAXIALITY_TOLERANCE" => t!("同轴度"),
        "CONCENTRICITY_TOLERANCE" => t!("同心度"),
        "SYMMETRY_TOLERANCE" => t!("对称度"),
        "CIRCULAR_RUNOUT_TOLERANCE" => t!("圆跳动"),
        _ => t!("全跳动"),
    }
}

/// 名称和内容：`尺寸`、`⌀10 ±0.1 mm`。
pub fn read(f: &File) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for id in f.kind("DIMENSIONAL_CHARACTERISTIC_REPRESENTATION") {
        let a = f.args(id);
        let (Some(of), Some(rep)) = (a.first().and_then(Val::id), a.get(1).and_then(Val::id))
        else {
            continue;
        };
        all.extend(dimension(f, of, rep).map(|d| (t!("尺寸").to_owned(), d)));
        if all.len() >= MOST {
            return all;
        }
    }
    for (id, e) in f.all() {
        let Some(kind) = KINDS.iter().find(|k| e.iter().any(|e| e.name == **k)) else {
            continue;
        };
        all.extend(tolerance(f, id).map(|v| (title(kind).to_owned(), v)));
        if all.len() >= MOST {
            break;
        }
    }
    all
}

/// 带单位的量：数和单位的写法。
fn measured(f: &File, id: u64) -> Option<(f64, &'static str)> {
    let e = f.get(id);
    let own = e
        .iter()
        .find(|e| e.name == "MEASURE_WITH_UNIT")
        .or_else(|| e.iter().find(|e| e.name.ends_with("MEASURE_WITH_UNIT")))
        .filter(|e| !e.args.is_empty())
        .or_else(|| e.iter().find(|e| e.name.contains("MEASURE")))?;
    let v = own.args.iter().find_map(Val::num)?;
    let unit = own.args.iter().rev().find_map(Val::id);
    Some((v, unit.map_or("", |u| written(f, u))))
}

fn written(f: &File, unit: u64) -> &'static str {
    for e in f.get(unit) {
        match (e.name, &e.args[..]) {
            ("SI_UNIT", [.., prefix, Val::Enum("METRE")]) => {
                return match prefix {
                    Val::Enum("MILLI") => " mm",
                    Val::Enum("CENTI") => " cm",
                    Val::Enum("MICRO") => " µm",
                    _ => " m",
                };
            }
            ("SI_UNIT", [.., Val::Enum("RADIAN")]) => return " rad",
            ("CONVERSION_BASED_UNIT", a) => {
                let name = a.iter().find_map(Val::text).unwrap_or_default();
                return match &*name.to_lowercase() {
                    "inch" | "in" | "inches" => " in",
                    "foot" | "feet" | "ft" => " ft",
                    n if n.starts_with("deg") => "°",
                    _ => "",
                };
            }
            _ => {}
        }
    }
    ""
}

/// 弧度换成度来写。
fn number(v: f64, unit: &'static str) -> (String, &'static str) {
    let (v, unit) = match unit {
        " rad" => (v.to_degrees(), "°"),
        u => (v, u),
    };
    (trim(v, 4).replace('-', "−"), unit)
}

fn dimension(f: &File, of: u64, rep: u64) -> Option<String> {
    let items = f.get(rep).iter().find_map(|e| {
        let list = e.args.iter().find(|a| !a.list().is_empty())?;
        Some(list.list())
    })?;
    let (mut own, mut low, mut high) = (None, None, None);
    for id in items.iter().filter_map(Val::id) {
        let name = f.get(id).iter().find_map(|e| match e.name {
            "REPRESENTATION_ITEM" => e.args.first()?.text(),
            _ => None,
        });
        let v = measured(f, id);
        match name.as_deref().map(str::to_lowercase).as_deref() {
            Some("upper limit") => high = v,
            Some("lower limit") => low = v,
            _ => own = own.or(v),
        }
    }
    // 直径、半径写在尺寸的名字里。
    let name = f.get(of).iter().find_map(|e| {
        let words = e.args.iter().rev().filter_map(Val::text);
        let mut words = words.map(|w| w.to_lowercase());
        words.find(|w| w.contains("diameter") || w.contains("radius"))
    });
    let sign = match name.as_deref() {
        Some(n) if n.contains("spherical") && n.contains("diameter") => "S⌀",
        Some(n) if n.contains("spherical") => "SR",
        Some(n) if n.contains("diameter") => "⌀",
        Some(_) => "R",
        None => "",
    };
    let limits = || {
        let ((a, u), (b, _)) = (low?, high?);
        let ((a, u), (b, _)) = (number(a, u), number(b, u));
        Some((format!("{a}–{b}"), u))
    };
    let (text, unit) = match own {
        Some((v, u)) => number(v, u),
        None => limits()?,
    };
    let more = match (own, limits()) {
        (Some(_), Some((l, _))) => format!(" ({l})"),
        _ => String::new(),
    };
    Some(format!(
        "{sign}{text}{more}{}{unit}",
        deviation(f, of).unwrap_or_default()
    ))
}

/// 尺寸的公差：` ±0.1`、` +0.1/−0.05`、` H7`。
fn deviation(f: &File, of: u64) -> Option<String> {
    let id = f
        .kind("PLUS_MINUS_TOLERANCE")
        .find(|id| f.args(*id).get(1).and_then(Val::id) == Some(of))?;
    let range = f.args(id).first()?.id()?;
    let a = f.args(range);
    if f.is(range, "LIMITS_AND_FITS") {
        let word = |i: usize| a.get(i).and_then(Val::text).unwrap_or_default();
        return Some(format!(" {}{}", word(0), word(2)));
    }
    let own = |i: usize| measured(f, a.get(i)?.id()?).map(|(v, u)| (v, number(v, u).0));
    let ((low, a), (high, b)) = (own(0)?, own(1)?);
    let sign = |v: f64, s: String| if v > 0.0 { format!("+{s}") } else { s };
    Some(match (low + high).abs() < 1e-9 {
        true => format!(" ±{b}"),
        false => format!(" {}/{}", sign(high, b), sign(low, a)),
    })
}

fn tolerance(f: &File, id: u64) -> Option<String> {
    let e = f.get(id);
    let refs = |e: &super::p21::Entity| e.args.iter().filter_map(Val::id).collect::<Vec<_>>();
    // 单独写的：名字、说明、公差值、哪个面，后面可能还有基准。
    let base = e
        .iter()
        .find(|e| e.name == "GEOMETRIC_TOLERANCE")
        .or_else(|| (e.len() == 1).then(|| &e[0]))?;
    let (v, u) = measured(f, *refs(base).first()?)?;
    let (v, u) = number(v, u);
    let zone = f.kind("TOLERANCE_ZONE").any(|z| {
        let a = f.args(z);
        let mine = a
            .iter()
            .any(|a| a.list().iter().any(|a| a.id() == Some(id)));
        let form = a.last().and_then(Val::id);
        let form = form.and_then(|i| f.args(i).first()?.text());
        mine && form.is_some_and(|n| n.contains("cylindrical") || n.contains("circular"))
    });
    let mut out = format!("{}{v}{u}", if zone { "⌀" } else { "" });
    let mut signs = |a: &Val| {
        for m in a.list() {
            out += sign(m);
        }
    };
    for part in e.iter().filter(|e| e.name.ends_with("WITH_MODIFIERS")) {
        part.args.iter().for_each(&mut signs);
    }
    // 基准：一个个写在公差后面。
    let with = |e: &&super::p21::Entity| {
        e.name.contains("DATUM_REFERENCE") || e.name.ends_with("_TOLERANCE")
    };
    let mut systems = Vec::new();
    for a in e.iter().filter(with).flat_map(|e| &e.args) {
        if let Val::List(l) = a {
            systems.extend(l.iter().filter_map(Val::id));
        }
    }
    let mut letters = Vec::new();
    for s in systems {
        datums(f, s, &mut letters, 0);
    }
    if !letters.is_empty() {
        out += &format!("  {}", letters.join(" "));
    }
    Some(out)
}

fn sign(m: &Val) -> &'static str {
    match m {
        Val::Enum("MAXIMUM_MATERIAL_REQUIREMENT" | "MAXIMUM_MATERIAL_CONDITION") => " Ⓜ",
        Val::Enum("LEAST_MATERIAL_REQUIREMENT" | "LEAST_MATERIAL_CONDITION") => " Ⓛ",
        Val::Enum("RECIPROCITY_REQUIREMENT") => " Ⓡ",
        Val::Enum("FREE_STATE") => " Ⓕ",
        Val::Enum("TANGENT_PLANE") => " Ⓣ",
        _ => "",
    }
}

/// 基准体系里的字母。
fn datums(f: &File, id: u64, out: &mut Vec<String>, depth: u32) {
    if depth > 6 || out.len() > 12 {
        return;
    }
    for e in f.get(id) {
        match e.name {
            "DATUM" | "COMMON_DATUM" => {
                if let Some(l) = e.args.iter().rev().find_map(Val::text) {
                    out.push(l);
                    return;
                }
            }
            "DATUM_SYSTEM"
            | "DATUM_REFERENCE"
            | "DATUM_REFERENCE_COMPARTMENT"
            | "GENERAL_DATUM_REFERENCE"
            | "DATUM_REFERENCE_ELEMENT" => {
                // 第三项说的是哪个产品，不往那边找。
                let skip = if e.name == "DATUM_REFERENCE" { 1 } else { 3 };
                let mut below = Vec::new();
                for a in e.args.iter().skip(skip) {
                    a.each_ref(&mut |r| below.push(r));
                }
                let first = out.len();
                below.iter().for_each(|b| datums(f, *b, out, depth + 1));
                // 几个合成一个基准的写成 A-B。
                if e.name == "DATUM_REFERENCE_COMPARTMENT" && out.len() > first + 1 {
                    let all = out.split_off(first).join("-");
                    out.push(all);
                }
                if let (Some(last), Some(l)) = (out.last_mut(), e.args.last()) {
                    l.list().iter().for_each(|m| *last += sign(m));
                }
            }
            _ => {}
        }
    }
}
