//! Minecraft buildings as other programs save them: Sponge's `.schem` (versions 1 to 3),
//! MCEdit's `.schematic` with numbers for blocks, Litematica's `.litematic`, the game's own
//! structures (`.nbt`) and those of its Bedrock edition (`.mcstructure`).

use std::borrow::Cow;
use std::collections::HashMap;

use super::nbt::{self, Tag};
use super::shapes::{Block, Box, boxes};
use super::tints::{DYES, look};
use super::{Cells, Look, Paint, SIDES};
use crate::builder::Builder;
use crate::{Error, Limits, Mesh, Result, Up, bad};

/// Cells of one building, air included.
const MOST: usize = 1 << 27;

/// One kind of block with its properties sorted by name.
pub(super) type Kind = (String, Vec<(String, String)>);

/// A building: its size (x, y, z) and the kind in every cell, x fastest, then z, then y.
struct Site {
    at: [i64; 3],
    size: [usize; 3],
    kinds: Vec<Kind>,
    cells: Vec<u32>,
    /// Cells the file did not have.
    cut: bool,
}

pub(crate) fn read_blocks(b: &[u8], limits: &Limits) -> Result<Mesh> {
    let mut body = Cow::Borrowed(b);
    if b.starts_with(&[0x1F, 0x8B]) {
        let out = specular_png::inflate_gzip(b, limits.max_unpacked);
        body = Cow::Owned(out.map_err(|e| Error::Malformed(format!("gzip: {e:?}")))?);
    }
    let root = nbt::read(&body, false).or_else(|| nbt::read(&body, true));
    let Some(root) = root else {
        return bad("not a building of blocks, or a damaged one");
    };
    let root = root.get("Schematic").unwrap_or(&root);
    let sites = if root.get("Regions").is_some() {
        litematic(root)?
    } else if root.get("block_indices").is_some() || root.get("structure").is_some() {
        vec![bedrock(root)?]
    } else if root.get("BlockData").is_some()
        || root.get("Blocks").is_some_and(|t| t.get("Data").is_some())
    {
        vec![sponge(root)?]
    } else if root.get("Blocks").is_some() {
        vec![mcedit(root)?]
    } else if root.get("blocks").is_some() && root.get("size").is_some() {
        vec![structure(root)?]
    } else {
        return bad("no blocks in this file");
    };
    build(&sites, limits)
}

/// The number of cells, when it is one a computer can hold.
fn volume(size: [i64; 3]) -> Result<[usize; 3]> {
    let all = size.map(|v| usize::try_from(v).unwrap_or(0));
    let n = all.iter().try_fold(1usize, |a, v| a.checked_mul(*v));
    match n {
        Some(0) => bad("a building without a size"),
        Some(n) if n <= MOST => Ok(all),
        _ => Err(Error::TooLarge("a building of too many blocks".into())),
    }
}

fn whole(t: &Tag<'_>, name: &str) -> i64 {
    // Written as a short number: the largest are read as negative ones.
    match t.get(name).and_then(Tag::whole) {
        Some(v) if v < 0 => v + 65536,
        v => v.unwrap_or(0),
    }
}

/// `minecraft:oak_stairs[facing=north,half=top]`.
fn written(w: &str) -> Kind {
    let (name, rest) = w.split_once('[').unwrap_or((w, ""));
    let props = rest.trim_end_matches(']').split(',');
    let props = props.filter_map(|p| p.split_once('='));
    let props = props.map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()));
    (bare(name), props.collect())
}

fn bare(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).trim().to_owned()
}

/// `{Name: …, Properties: {…}}`.
fn state(t: &Tag<'_>) -> Kind {
    let word = |k: &str| t.get(k).map(Tag::text);
    let name = word("Name").or_else(|| word("name")).unwrap_or_default();
    let props = t.get("Properties").or_else(|| t.get("states"));
    let props = props.map_or(&[][..], Tag::map);
    let props = props.iter().map(|(k, v)| (k.clone(), v.text()));
    (bare(&name), props.collect())
}

fn sponge(t: &Tag<'_>) -> Result<Site> {
    let size = volume(["Width", "Height", "Length"].map(|k| whole(t, k)))?;
    let inside = t.get("Blocks").unwrap_or(t);
    let palette = inside.get("Palette").map_or(&[][..], Tag::map);
    let mut kinds: Vec<Kind> = Vec::new();
    for (name, n) in palette {
        let i = n.whole().and_then(|n| usize::try_from(n).ok());
        let Some(i) = i.filter(|i| *i < 1 << 16) else {
            continue;
        };
        if kinds.len() <= i {
            kinds.resize(i + 1, ("air".to_owned(), Vec::new()));
        }
        kinds[i] = written(name);
    }
    let data = inside.get("Data").or_else(|| t.get("BlockData"));
    let Some(data) = data.and_then(Tag::bytes) else {
        return bad("a building without its blocks");
    };
    // Numbers of seven bits a byte.
    let mut cells = Vec::with_capacity(size.iter().product());
    let (mut n, mut shift) = (0u32, 0);
    for b in data {
        n |= u32::from(b & 0x7F).checked_shl(shift).unwrap_or(0);
        shift += 7;
        if b & 0x80 == 0 {
            cells.push(n);
            (n, shift) = (0, 0);
        }
    }
    Ok(Site::new([0; 3], size, kinds, cells))
}

impl Site {
    fn new(at: [i64; 3], size: [usize; 3], kinds: Vec<Kind>, mut cells: Vec<u32>) -> Site {
        let n = size.iter().product();
        let cut = cells.len() < n;
        cells.resize(n, u32::MAX);
        Site {
            at,
            size,
            kinds,
            cells,
            cut,
        }
    }
}

fn mcedit(t: &Tag<'_>) -> Result<Site> {
    let size = volume(["Width", "Height", "Length"].map(|k| whole(t, k)))?;
    let bytes = |k: &str| t.get(k).and_then(Tag::bytes).unwrap_or_default();
    let (ids, data, more) = (bytes("Blocks"), bytes("Data"), bytes("AddBlocks"));
    let mut known: HashMap<(u16, u8), u32> = HashMap::new();
    let mut kinds = Vec::new();
    let mut cells = Vec::with_capacity(ids.len());
    for (i, id) in ids.iter().enumerate() {
        // Half a byte more for each, for numbers above 255.
        let high = more
            .get(i / 2)
            .map_or(0, |m| if i % 2 == 0 { m & 15 } else { m >> 4 });
        let own = (
            u16::from(high) << 8 | u16::from(*id),
            data.get(i).copied().unwrap_or(0) & 15,
        );
        cells.push(*known.entry(own).or_insert_with(|| {
            kinds.push(numbered(own.0, own.1));
            kinds.len() as u32 - 1
        }));
    }
    Ok(Site::new([0; 3], size, kinds, cells))
}

fn litematic(t: &Tag<'_>) -> Result<Vec<Site>> {
    let regions = t.get("Regions").map_or(&[][..], Tag::map);
    let mut out = Vec::new();
    for (_, r) in regions {
        let three = |k: &str| {
            let p = r.get(k);
            ["x", "y", "z"].map(|a| p.and_then(|p| p.get(a)?.whole()).unwrap_or(0))
        };
        let (at, long) = (three("Position"), three("Size"));
        let size = volume(long.map(i64::abs))?;
        // A negative size goes the other way from its place.
        let at = [0, 1, 2].map(|k| at[k] + (long[k] + 1).min(0));
        let palette = r.get("BlockStatePalette").map_or(&[][..], Tag::list);
        let kinds: Vec<Kind> = palette.iter().map(state).collect();
        let wide = (usize::BITS - kinds.len().saturating_sub(1).leading_zeros()).max(2) as usize;
        let empty = Vec::new();
        let longs = match r.get("BlockStates") {
            Some(Tag::Longs(l)) => l,
            _ => &empty,
        };
        let n: usize = size.iter().product();
        let have = (longs.len() * 64 / wide).min(n);
        let cells = (0..have).map(|i| {
            let bit = i * wide;
            let (word, from) = (bit / 64, bit % 64);
            let mut v = longs[word].cast_unsigned() >> from;
            if from + wide > 64 {
                v |= longs
                    .get(word + 1)
                    .map_or(0, |l| l.cast_unsigned() << (64 - from));
            }
            (v & ((1 << wide) - 1)) as u32
        });
        let cells = cells.collect();
        out.push(Site::new(at, size, kinds, cells));
    }
    if out.is_empty() {
        return bad("no blocks in this file");
    }
    Ok(out)
}

fn three(t: Option<&Tag<'_>>) -> [i64; 3] {
    let v = t.map(Tag::wholes).unwrap_or_default();
    [0, 1, 2].map(|k| v.get(k).copied().unwrap_or(0))
}

fn structure(t: &Tag<'_>) -> Result<Site> {
    let size = volume(three(t.get("size")))?;
    let first = t.get("palettes").and_then(|p| p.list().first());
    let palette = t.get("palette").or(first).map_or(&[][..], Tag::list);
    let kinds: Vec<Kind> = palette.iter().map(state).collect();
    let mut cells = vec![u32::MAX; size.iter().product()];
    for b in t.get("blocks").map_or(&[][..], Tag::list) {
        let p = three(b.get("pos")).map(|v| usize::try_from(v).unwrap_or(usize::MAX));
        let kind = b.get("state").and_then(Tag::whole).unwrap_or(-1);
        if (0..3).all(|k| p[k] < size[k]) {
            cells[(p[1] * size[2] + p[2]) * size[0] + p[0]] = kind as u32;
        }
    }
    Ok(Site::new([0; 3], size, kinds, cells))
}

fn bedrock(t: &Tag<'_>) -> Result<Site> {
    let size = volume(three(t.get("size")))?;
    let Some(own) = t.get("structure") else {
        return bad("no blocks in this file");
    };
    let palette = own.get("palette").and_then(|p| p.get("default"));
    let palette = palette.and_then(|p| p.get("block_palette"));
    let palette = palette.map_or(&[][..], Tag::list);
    let kinds: Vec<Kind> = palette.iter().map(|k| translated(state(k))).collect();
    let layers = own.get("block_indices").map_or(&[][..], Tag::list);
    // The second layer holds the water around a block.
    let all = layers.first().map(Tag::wholes).unwrap_or_default();
    let mut cells = vec![u32::MAX; size.iter().product()];
    let cut = all.len() < cells.len();
    // Here x is slowest and z fastest.
    for (i, k) in all.iter().enumerate().take(cells.len()) {
        let (x, y, z) = (i / (size[1] * size[2]), i / size[2] % size[1], i % size[2]);
        cells[(y * size[2] + z) * size[0] + x] = *k as u32;
    }
    let mut site = Site::new([0; 3], size, kinds, cells);
    site.cut = cut;
    Ok(site)
}

/// The Bedrock edition's names for the same properties.
fn translated((name, props): Kind) -> Kind {
    let mut out = Vec::new();
    for (k, v) in props {
        let k = k.rsplit(':').next().unwrap_or(&k).to_owned();
        let facing = |all: [&str; 4]| {
            let i = v.parse::<usize>().ok()?;
            Some(("facing".to_owned(), (*all.get(i)?).to_owned()))
        };
        let own = match k.as_str() {
            "weirdo_direction" => facing(["east", "west", "south", "north"]),
            "direction" => facing(["south", "west", "north", "east"]),
            "facing_direction" => {
                let i = v.parse::<usize>().unwrap_or(9);
                let all = ["down", "up", "north", "south", "west", "east"];
                all.get(i).map(|f| ("facing".to_owned(), (*f).to_owned()))
            }
            "cardinal_direction" | "block_face" => Some(("facing".to_owned(), v.clone())),
            "upside_down_bit" | "upper_block_bit" => {
                let half = if v == "1" { "top" } else { "bottom" };
                Some(("half".to_owned(), half.to_owned()))
            }
            "vertical_half" => {
                out.push(("half".to_owned(), v.clone()));
                Some(("type".to_owned(), v.clone()))
            }
            "top_slot_bit" => {
                let half = if v == "1" { "top" } else { "bottom" };
                Some(("type".to_owned(), half.to_owned()))
            }
            "open_bit" => Some(("open".to_owned(), v.clone())),
            "pillar_axis" => Some(("axis".to_owned(), v.clone())),
            "height" => {
                let n = v.parse::<u8>().unwrap_or(0) + 1;
                Some(("layers".to_owned(), n.to_string()))
            }
            _ => k
                .strip_prefix("wall_connection_type_")
                .map(|side| (side.to_owned(), v.clone())),
        };
        out.push(own.unwrap_or((k, v)));
    }
    let name = match name.as_str() {
        "snow_layer" => "snow".to_owned(),
        "snow" => "snow_block".to_owned(),
        n if n.ends_with("_double_slab") => {
            out.push(("type".to_owned(), "double".to_owned()));
            name
        }
        _ => name,
    };
    (name, out)
}

/// What the numbers of the oldest editions stood for. `*` is a dye, `%` a wood by the data.
const NUMBERS: &str = "air stone grass_block dirt cobblestone %_planks %_sapling bedrock water water \
    lava lava sand gravel gold_ore iron_ore coal_ore %_log %_leaves sponge glass lapis_ore \
    lapis_block dispenser sandstone note_block red_bed powered_rail detector_rail sticky_piston \
    cobweb grass dead_bush piston piston_head *_wool moving_piston dandelion poppy brown_mushroom \
    red_mushroom gold_block iron_block #double #slab bricks tnt bookshelf mossy_cobblestone \
    obsidian torch fire spawner oak_stairs chest redstone_wire diamond_ore diamond_block \
    crafting_table wheat farmland furnace furnace oak_sign oak_door ladder rail cobblestone_stairs \
    oak_wall_sign lever stone_pressure_plate iron_door oak_pressure_plate redstone_ore \
    redstone_ore redstone_torch redstone_torch stone_button snow ice snow_block cactus clay \
    sugar_cane jukebox oak_fence carved_pumpkin netherrack soul_sand glowstone nether_portal \
    jack_o_lantern cake repeater repeater *_stained_glass oak_trapdoor stone stone_bricks \
    brown_mushroom_block red_mushroom_block iron_bars glass_pane melon pumpkin_stem melon_stem \
    vine oak_fence_gate brick_stairs stone_brick_stairs mycelium lily_pad nether_bricks \
    nether_brick_fence nether_brick_stairs nether_wart enchanting_table brewing_stand cauldron \
    end_portal end_portal_frame end_stone dragon_egg redstone_lamp redstone_lamp %_planks \
    %_slab cocoa sandstone_stairs emerald_ore ender_chest tripwire_hook tripwire emerald_block \
    spruce_stairs birch_stairs jungle_stairs command_block beacon cobblestone_wall flower_pot \
    carrots potatoes oak_button skeleton_skull anvil trapped_chest light_weighted_pressure_plate \
    heavy_weighted_pressure_plate comparator comparator daylight_detector redstone_block \
    nether_quartz_ore hopper quartz_block quartz_stairs activator_rail dropper *_terracotta \
    *_stained_glass_pane &_leaves &_log acacia_stairs dark_oak_stairs slime_block barrier \
    iron_trapdoor prismarine sea_lantern hay_block *_carpet terracotta coal_block packed_ice \
    double_plant white_banner white_wall_banner daylight_detector red_sandstone \
    red_sandstone_stairs red_sandstone red_sandstone_slab spruce_fence_gate birch_fence_gate \
    jungle_fence_gate dark_oak_fence_gate acacia_fence_gate spruce_fence birch_fence jungle_fence \
    dark_oak_fence acacia_fence spruce_door birch_door jungle_door acacia_door dark_oak_door \
    end_rod chorus_plant chorus_flower purpur_block purpur_pillar purpur_stairs purpur_block \
    purpur_slab end_stone_bricks beetroots dirt_path end_gateway command_block command_block \
    frosted_ice magma_block nether_wart_block red_nether_bricks bone_block structure_void \
    observer @_shulker_box *_glazed_terracotta *_concrete *_concrete_powder air air \
    structure_block";
const SLABS: [&str; 8] = [
    "smooth_stone",
    "sandstone",
    "oak",
    "cobblestone",
    "brick",
    "stone_brick",
    "nether_brick",
    "quartz",
];

/// The block that has this number and data.
pub(super) fn numbered(id: u16, data: u8) -> Kind {
    // Sixteen numbers each for the dyed boxes and tiles.
    let (slot, dye) = match id {
        219..=234 => (219, id - 219),
        235..=250 => (220, id - 235),
        251.. => (id - 30, u16::from(data)),
        _ => (id, u16::from(data)),
    };
    let Some(own) = NUMBERS.split_ascii_whitespace().nth(usize::from(slot)) else {
        return (format!("block_{id}"), Vec::new());
    };
    let dye = DYES[usize::from(dye & 15)].0;
    let wood = ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak"];
    let name = match own.as_bytes()[0] {
        b'*' | b'@' => own.replace(['*', '@'], dye),
        b'%' if own == "%_log" || own == "%_leaves" => {
            own.replace('%', wood[usize::from(data & 3)])
        }
        b'%' => own.replace('%', wood[usize::from(data & 7).min(5)]),
        b'&' => own.replace('&', wood[4 + usize::from(data & 1)]),
        b'#' => format!("{}_slab", SLABS[usize::from(data & 7)]),
        _ => own.to_owned(),
    };
    let name = match (id, data) {
        (1, 1 | 2) => "granite".to_owned(),
        (1, 3 | 4) => "diorite".to_owned(),
        (1, 5 | 6) => "andesite".to_owned(),
        (3, 1) => "coarse_dirt".to_owned(),
        (3, 2) => "podzol".to_owned(),
        (12, 1) => "red_sand".to_owned(),
        (98, 1) => "mossy_stone_bricks".to_owned(),
        (168, 1) => "prismarine_bricks".to_owned(),
        (168, 2) => "dark_prismarine".to_owned(),
        (31, 2) => "fern".to_owned(),
        _ => name,
    };
    let mut props = Vec::new();
    let mut put = |k: &str, v: &str| props.push((k.to_owned(), v.to_owned()));
    let four = usize::from(data & 3);
    if name.ends_with("_stairs") {
        put("facing", ["east", "west", "south", "north"][four]);
        put("half", if data & 4 != 0 { "top" } else { "bottom" });
    } else if own == "#double" {
        put("type", "double");
    } else if name.ends_with("_slab") {
        put("type", if data & 8 != 0 { "top" } else { "bottom" });
    } else if name == "snow" {
        put("layers", &((data & 7) + 1).to_string());
    } else if name.ends_with("_trapdoor") {
        put("facing", ["north", "south", "west", "east"][four]);
        put("open", if data & 4 != 0 { "true" } else { "false" });
        put("half", if data & 8 != 0 { "top" } else { "bottom" });
    } else if name.ends_with("_door") && data & 8 == 0 {
        put("facing", ["east", "south", "west", "north"][four]);
        put("open", if data & 4 != 0 { "true" } else { "false" });
    } else if name.ends_with("_fence_gate") {
        put("facing", ["south", "west", "north", "east"][four]);
    } else if name.ends_with("torch") && (1..=4).contains(&data) {
        let facing = ["east", "west", "south", "north"][usize::from(data) - 1];
        return (
            "wall_torch".to_owned(),
            vec![("facing".to_owned(), facing.to_owned())],
        );
    } else if matches!(id, 65 | 68) && (2..=5).contains(&data) {
        put(
            "facing",
            ["north", "south", "west", "east"][usize::from(data) - 2],
        );
    }
    (name, props)
}

/// What a kind of block becomes.
enum Form {
    Nothing,
    Full(u16),
    Parts(Look, Vec<Box>),
}

/// Fences, panes and walls of the oldest editions do not say what they lead to.
fn leads(name: &str) -> bool {
    ["_fence", "_pane", "_wall", "_bars"]
        .iter()
        .any(|e| name.ends_with(e))
}

fn build(sites: &[Site], limits: &Limits) -> Result<Mesh> {
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let mut paint = Paint::default();
    let mut unknown = 0;
    let mut count = 0usize;
    for s in sites {
        let mut looks: Vec<Look> = Vec::new();
        let forms: Vec<Form> = s
            .kinds
            .iter()
            .map(|(name, props)| {
                let Some(parts) = boxes(&Block { name, props }) else {
                    return Form::Nothing;
                };
                let (look, known) = look(name);
                unknown += usize::from(!known);
                if !parts.is_empty() {
                    return Form::Parts(look, parts);
                }
                let i = looks.iter().position(|l| *l == look).unwrap_or_else(|| {
                    looks.push(look);
                    looks.len() - 1
                });
                Form::Full(i as u16 + 1)
            })
            .collect();
        let form = |c: u32| forms.get(c as usize).unwrap_or(&Form::Nothing);
        let size = s.size;
        let place = |i: usize| [i % size[0], i / size[0] / size[2], i / size[0] % size[2]];
        let mut cells = Cells {
            size,
            at: vec![0; s.cells.len()],
        };
        for (i, c) in s.cells.iter().enumerate() {
            if let Form::Full(k) = form(*c) {
                let [x, y, z] = place(i);
                cells.at[(z * size[1] + y) * size[0] + x] = *k;
            }
        }
        let from = s.at.map(|v| v as f32);
        cells.pour(&mut b, &mut paint, &looks, |p| {
            [0, 1, 2].map(|k| p[k] + from[k])
        })?;
        for (i, c) in s.cells.iter().enumerate() {
            let (look, parts) = match form(*c) {
                Form::Nothing => continue,
                Form::Full(_) => {
                    count += 1;
                    continue;
                }
                Form::Parts(l, p) => (*l, p),
            };
            count += 1;
            let p = place(i);
            let mut own = Cow::Borrowed(parts);
            let (name, props) = &s.kinds[*c as usize];
            if props.is_empty() && leads(name) {
                own = Cow::Owned(led(s, &forms, p, name));
            }
            let beside = |axis: usize, up: bool| {
                let k = cells.beside(p, axis, up);
                k != 0 && !looks[usize::from(k) - 1].clear()
            };
            for x in own.iter() {
                part(&mut b, &mut paint, look, p, x, from, &beside)?;
            }
        }
    }
    if count == 0 {
        return bad("a building without blocks");
    }
    if sites.iter().any(|s| s.cut) {
        b.note("cut short: some blocks are missing");
    }
    if unknown > 0 {
        b.note("some blocks are of an unknown kind");
    }
    b.note("blocks are shown in plain colours");
    b.note(format!("{count} blocks"));
    let mut mesh = b.finish()?;
    mesh.flat = true;
    Ok(mesh)
}

/// The boxes of a fence that does not say which sides it leads to: those with a cube or
/// another like it.
fn led(s: &Site, forms: &[Form], p: [usize; 3], name: &str) -> Vec<Box> {
    let mut props = Vec::new();
    for (side, dx, dz) in [
        ("north", 0, -1),
        ("east", 1, 0),
        ("south", 0, 1),
        ("west", -1, 0),
    ] {
        let x = p[0].checked_add_signed(dx).filter(|x| *x < s.size[0]);
        let z = p[2].checked_add_signed(dz).filter(|z| *z < s.size[2]);
        let (Some(x), Some(z)) = (x, z) else { continue };
        let c = s.cells[(p[1] * s.size[2] + z) * s.size[0] + x] as usize;
        let on = matches!(forms.get(c), Some(Form::Full(_)))
            || s.kinds
                .get(c)
                .is_some_and(|k| leads(&k.0) || k.0.ends_with("_gate"));
        if on {
            props.push((side.to_owned(), "true".to_owned()));
        }
    }
    let props = &props;
    boxes(&Block { name, props }).unwrap_or_default()
}

/// One box of a block, without the sides that lie against a cube.
fn part(
    b: &mut Builder,
    paint: &mut Paint,
    look: Look,
    p: [usize; 3],
    x: &Box,
    from: [f32; 3],
    beside: &dyn Fn(usize, bool) -> bool,
) -> Result<()> {
    let low = [0, 1, 2].map(|k| f32::from(x[k]) / 16.0);
    let high = [0, 1, 2].map(|k| f32::from(x[k + 3]) / 16.0);
    let at = [0, 1, 2].map(|k| p[k] as f32 + from[k]);
    for (axis, up) in SIDES {
        let edge = if up { x[axis + 3] == 16 } else { x[axis] == 0 };
        if edge && beside(axis, up) {
            continue;
        }
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut corner = [0, 1, 2].map(|k| at[k] + low[k]);
        if up {
            corner[axis] = at[axis] + high[axis];
        }
        let size = [high[u] - low[u], high[v] - low[v]];
        paint.side(b, look, (axis, up), corner, size)?;
    }
    Ok(())
}
