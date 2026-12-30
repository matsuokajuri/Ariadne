//! LDtk：一份 JSON，里面有几关、每关几层；先写的一层在最上面。

use std::sync::Arc;

use ariadne_lang::t;
use serde_json::Value;
use specular_core::Source;
use specular_drawpage::kurbo::{Rect, Shape};

use super::{Level, Maps, Thing, Tile, bytes, color, count, label, near, shape};

/// 所有关放在一张图里时，最多这么多样东西。
const MOST: usize = 2_000_000;

fn num(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or(0.0)
}

fn pair(v: &Value) -> Option<(f64, f64)> {
    Some((v.get(0)?.as_f64()?, v.get(1)?.as_f64()?))
}

fn all<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

/// 每关是什么，和它在整个世界里的位置、深浅。
struct Placed {
    level: Level,
    at: Option<(f64, f64)>,
    depth: f64,
}

pub fn read(source: &Arc<Source>) -> Option<Maps> {
    let v: Value = serde_json::from_slice(source.bytes()).ok()?;
    if !v["__header__"].is_object() && !v["defs"].is_object() {
        return None;
    }
    let mut out = Maps::default();
    let mut placed = Vec::new();
    // 新版的可以有几个世界，各有各的关。
    let worlds = all(&v, "worlds");
    let own = std::iter::once(&v).chain(worlds);
    for world in own {
        let layout = world["worldLayout"].as_str().unwrap_or_default();
        let free = matches!(layout, "Free" | "GridVania");
        for l in all(world, "levels") {
            let mut p = level(l, &v, source, &mut out);
            if !free || worlds.len() > 1 {
                p.at = None;
            }
            placed.push(p);
        }
    }
    let count_of = count(placed.len());
    let things: usize = placed.iter().map(|p| p.level.things.len()).sum();
    let spread = placed.len() > 1 && placed.iter().all(|p| p.at.is_some()) && things <= MOST;
    if spread {
        out.levels.push(together(&placed));
    }
    out.levels.extend(placed.into_iter().map(|p| p.level));
    out.about.push((t!("关卡数量"), count_of));
    let defs = &v["defs"];
    let layers = all(defs, "layers").len();
    out.about.push((t!("图层数量"), count(layers)));
    let sets = all(defs, "tilesets").len();
    out.about.push((t!("图块集数量"), count(sets)));
    let version = v["jsonVersion"].as_str().unwrap_or_default();
    out.about.push((t!("文件版本"), version.to_owned()));
    Some(out)
}

/// 所有关按位置摆在一起。
fn together(all: &[Placed]) -> Level {
    let edge = |p: &Placed| {
        let (x, y) = p.at.unwrap_or_default();
        Rect::new(x, y, x + p.level.size.0, y + p.level.size.1)
    };
    let whole = all.iter().map(edge).reduce(|a, b| a.union(b));
    let whole = whole.unwrap_or(Rect::ZERO);
    let mut order: Vec<&Placed> = all.iter().collect();
    order.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    let mut out = Level {
        name: t!("全部关卡").to_owned(),
        size: (whole.width(), whole.height()),
        back: Some([40, 42, 48, 255]),
        things: Vec::new(),
    };
    for p in order {
        let (x, y) = p.at.unwrap_or_default();
        let (dx, dy) = (x - whole.x0, y - whole.y0);
        if let Some(c) = p.level.back {
            out.things.push(Thing::Mark(crate::page::Mark::Rect {
                x: dx as f32,
                y: dy as f32,
                w: p.level.size.0 as f32,
                h: p.level.size.1 as f32,
                color: c,
            }));
        }
        for t in &p.level.things {
            let mut t = t.clone();
            match &mut t {
                Thing::Tile(t) => {
                    t.to[0] += dx;
                    t.to[1] += dy;
                }
                Thing::Mark(m) => m.shift(dx as f32, dy as f32),
            }
            out.things.push(t);
        }
    }
    out
}

fn level(l: &Value, whole: &Value, source: &Source, out: &mut Maps) -> Placed {
    let own = source.path();
    // 每关另存一个文件的，这里只有名字和大小。
    let outer = l["externalRelPath"].as_str().and_then(|p| {
        let path = near(own, p)?;
        let read = bytes(&path).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if read.is_none() {
            out.lost.push(p.rsplit('/').next().unwrap_or(p).to_owned());
        }
        read
    });
    let l = outer.as_ref().unwrap_or(l);
    let size = (num(l, "pxWid"), num(l, "pxHei"));
    let back = l["__bgColor"].as_str().or(l["bgColor"].as_str());
    let mut things = Vec::new();
    let picture = l["bgRelPath"].as_str().and_then(|p| near(own, p));
    if let (Some(path), pos) = (picture, &l["__bgPos"]) {
        let set = out.pictures.add(path, None);
        let cut: Vec<f64> = all(pos, "cropRect")
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        let (to, scale) = (pair(&pos["topLeftPx"]), pair(&pos["scale"]));
        if let ([x, y, w, h], Some(to), Some(k)) = (&cut[..], to, scale) {
            things.push(Thing::Tile(Tile {
                set,
                from: [*x, *y, *w, *h].map(|v| v as i32),
                to: [to.0, to.1, w * k.0, h * k.1],
                flip: 0,
                opacity: 1.0,
            }));
        }
    }
    for layer in all(l, "layerInstances").iter().rev() {
        if layer["visible"].as_bool() != Some(false) {
            draw(layer, &whole["defs"], source, out, &mut things);
        }
    }
    let at = (num(l, "worldX"), num(l, "worldY"));
    Placed {
        level: Level {
            name: l["identifier"].as_str().unwrap_or_default().to_owned(),
            size: (size.0.max(1.0), size.1.max(1.0)),
            back: back.and_then(color),
            things,
        },
        at: Some(at),
        depth: num(l, "worldDepth"),
    }
}

fn draw(layer: &Value, defs: &Value, source: &Source, out: &mut Maps, things: &mut Vec<Thing>) {
    let grid = num(layer, "__gridSize").max(1.0);
    let (dx, dy) = (
        num(layer, "__pxTotalOffsetX"),
        num(layer, "__pxTotalOffsetY"),
    );
    let opacity = layer["__opacity"].as_f64().unwrap_or(1.0) as f32;
    let find = |list: &str, id: &Value| {
        all(defs, list)
            .iter()
            .find(|d| !id.is_null() && d["uid"] == *id)
    };
    let set = &layer["__tilesetDefUid"];
    let set = if set.is_null() {
        &layer["overrideTilesetUid"]
    } else {
        set
    };
    let picture = layer["__tilesetRelPath"].as_str();
    let picture = picture.and_then(|p| near(source.path(), p));
    let picture = picture.map(|p| out.pictures.add(p, None));
    let mut any = false;
    for t in all(layer, "autoLayerTiles")
        .iter()
        .chain(all(layer, "gridTiles"))
    {
        let (Some(set_n), Some(at), Some(from)) = (picture, pair(&t["px"]), pair(&t["src"])) else {
            continue;
        };
        any = true;
        // 图块比格子大的，照图块自己的大小。
        let size = find("tilesets", set).map_or(grid, |s| num(s, "tileGridSize"));
        let size = if size > 0.0 { size } else { grid };
        things.push(Thing::Tile(Tile {
            set: set_n,
            from: [from.0, from.1, size, size].map(|v| v as i32),
            to: [at.0 + dx, at.1 + dy, size, size],
            flip: t["f"].as_u64().unwrap_or(0) as u8 & 3,
            opacity: opacity * t["a"].as_f64().unwrap_or(1.0) as f32,
        }));
    }
    let kind = layer["__type"].as_str().unwrap_or_default();
    // 只有格子、没有铺图块的层：每种格子有自己的颜色。
    if kind == "IntGrid" && !any {
        let def = find("layers", &layer["layerDefUid"]);
        let values = def.map_or(&[][..], |d| all(d, "intGridValues"));
        let wide = num(layer, "__cWid").max(1.0) as usize;
        for (i, v) in all(layer, "intGridCsv").iter().enumerate() {
            let own = values.iter().find(|d| !v.is_null() && d["value"] == *v);
            let own = own.and_then(|d| color(d["color"].as_str()?));
            if let Some(c) = own.filter(|_| v.as_i64() != Some(0)) {
                things.push(Thing::Mark(crate::page::Mark::Rect {
                    x: ((i % wide) as f64 * grid + dx) as f32,
                    y: ((i / wide) as f64 * grid + dy) as f32,
                    w: grid as f32,
                    h: grid as f32,
                    color: super::faint(c, f64::from(opacity)),
                }));
            }
        }
    }
    for e in all(layer, "entityInstances") {
        let Some(at) = pair(&e["px"]) else { continue };
        let (w, h) = (num(e, "width"), num(e, "height"));
        let pivot = pair(&e["__pivot"]).unwrap_or_default();
        let (x, y) = (at.0 - w * pivot.0 + dx, at.1 - h * pivot.1 + dy);
        let c = e["__smartColor"].as_str().and_then(color);
        let c = c.unwrap_or([200, 200, 200, 255]);
        let name = e["__identifier"].as_str().unwrap_or_default();
        let t = &e["__tile"];
        let held = find("tilesets", &t["tilesetUid"]).and_then(|s| s["relPath"].as_str());
        match held.and_then(|p| near(source.path(), p)) {
            Some(path) => {
                let from = ["x", "y", "w", "h"].map(|k| num(t, k) as i32);
                // 放得进框里的最大的样子。
                let (tw, th) = (f64::from(from[2]).max(1.0), f64::from(from[3]).max(1.0));
                let k = (w / tw).min(h / th);
                let (tw, th) = (tw * k, th * k);
                things.push(Thing::Tile(Tile {
                    set: out.pictures.add(path, None),
                    from,
                    to: [x + (w - tw) * pivot.0, y + (h - th) * pivot.1, tw, th],
                    flip: 0,
                    opacity,
                }));
            }
            None => {
                let path = Rect::new(x, y, x + w, y + h).to_path(0.1);
                shape(path, c, true, things);
                label(name, (x, y - 1.5), 6.0, [255, 255, 255, 255], things);
            }
        }
    }
}
