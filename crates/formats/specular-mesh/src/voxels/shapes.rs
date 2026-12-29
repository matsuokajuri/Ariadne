//! What the blocks that do not fill their cube look like: a few boxes, in sixteenths.

/// From one corner to the other, x east, y up, z south.
pub(crate) type Box = [u8; 6];

/// What a block's name and its properties say.
pub(crate) struct Block<'a> {
    pub name: &'a str,
    pub props: &'a [(String, String)],
}

impl Block<'_> {
    fn is(&self, key: &str) -> &str {
        let p = self.props.iter().find(|(k, _)| k == key);
        p.map_or("", |(_, v)| v.as_str())
    }

    fn yes(&self, key: &str) -> bool {
        !matches!(self.is(key), "" | "false" | "none" | "0")
    }

    fn number(&self, key: &str, usual: u8) -> u8 {
        self.is(key).parse().unwrap_or(usual)
    }
}

/// The four ways, clockwise from north.
fn way(facing: &str) -> usize {
    match facing {
        "east" => 1,
        "south" => 2,
        "west" => 3,
        _ => 0,
    }
}

/// A box drawn for a block that faces north, turned clockwise seen from above.
fn turned(b: Box, by: usize) -> Box {
    let mut b = b;
    for _ in 0..by % 4 {
        b = [16 - b[5], b[1], b[0], 16 - b[2], b[4], b[3]];
    }
    b
}

fn upside(b: Box) -> Box {
    [b[0], 16 - b[4], b[2], b[3], 16 - b[1], b[5]]
}

/// Two leaves standing across each other.
const PLANT: [Box; 2] = [[2, 0, 7, 14, 13, 9], [7, 0, 2, 9, 13, 14]];

/// None: nothing is there at all. Empty: it fills its cube.
pub(crate) fn boxes(b: &Block<'_>) -> Option<Vec<Box>> {
    let n = b.name;
    let ends = |all: &[&str]| all.iter().any(|e| n.ends_with(e));
    let turn = way(b.is("facing"));
    // Older editions write it down as a number, which comes here already as a word.
    let top = b.is("half") == "top" || b.is("half") == "upper";
    Some(match n {
        "air" | "cave_air" | "void_air" | "structure_void" | "barrier" | "light"
        | "light_block" | "moving_piston" | "end_gateway" => return None,
        "double_slab" => Vec::new(),
        _ if ends(&["_slab", "slab"]) => match b.is("type") {
            "top" => vec![[0, 8, 0, 16, 16, 16]],
            "double" => Vec::new(),
            _ => vec![[0, 0, 0, 16, 8, 16]],
        },
        _ if ends(&["_stairs"]) => {
            let low = [0, 0, 0, 16, 8, 16];
            let mut all = vec![low];
            all.extend(match b.is("shape") {
                "outer_left" => vec![[0, 8, 0, 8, 16, 8]],
                "outer_right" => vec![[8, 8, 0, 16, 16, 8]],
                "inner_left" => vec![[0, 8, 0, 16, 16, 8], [0, 8, 8, 8, 16, 16]],
                "inner_right" => vec![[0, 8, 0, 16, 16, 8], [8, 8, 8, 16, 16, 16]],
                _ => vec![[0, 8, 0, 16, 16, 8]],
            });
            let all = all.into_iter().map(|x| turned(x, turn));
            all.map(|x| if top { upside(x) } else { x }).collect()
        }
        _ if ends(&["carpet"]) => vec![[0, 0, 0, 16, 1, 16]],
        "snow" => match b.number("layers", 1).clamp(1, 8) {
            8 => Vec::new(),
            k => vec![[0, 0, 0, 16, 2 * k, 16]],
        },
        _ if ends(&["_fence_gate"]) => {
            let own = [
                [0, 6, 7, 16, 9, 9],
                [0, 12, 7, 16, 15, 9],
                [7, 6, 7, 9, 15, 9],
            ];
            own.into_iter().map(|x| turned(x, turn)).collect()
        }
        _ if ends(&["_fence"]) => arms(
            b,
            [6, 0, 6, 10, 16, 10],
            &[[7, 6, 0, 9, 9, 8], [7, 12, 0, 9, 15, 8]],
        ),
        _ if ends(&["_wall"]) => arms(b, [4, 0, 4, 12, 16, 12], &[[5, 0, 0, 11, 14, 8]]),
        _ if ends(&["_pane", "_bars"]) => arms(b, [7, 0, 7, 9, 16, 9], &[[7, 0, 0, 9, 16, 8]]),
        _ if ends(&["_trapdoor"]) => vec![if b.yes("open") {
            // It hangs on the side it is behind.
            turned([0, 0, 13, 16, 16, 16], turn)
        } else if top {
            [0, 13, 0, 16, 16, 16]
        } else {
            [0, 0, 0, 16, 3, 16]
        }],
        _ if ends(&["_door"]) => {
            let swung = match (b.yes("open"), b.is("hinge")) {
                (false, _) => 0,
                (true, "right") => 3,
                (true, _) => 1,
            };
            vec![turned([0, 0, 13, 16, 16, 16], turn + swung)]
        }
        _ if ends(&["_button", "lever"]) => vec![match b.is("face") {
            "floor" => [5, 0, 6, 11, 2, 10],
            "ceiling" => [5, 14, 6, 11, 16, 10],
            _ => turned([5, 6, 14, 11, 10, 16], turn),
        }],
        _ if ends(&["pressure_plate"]) => vec![[1, 0, 1, 15, 1, 15]],
        _ if ends(&["rail"])
            || matches!(n, "redstone_wire" | "lily_pad" | "tripwire" | "glow_lichen") =>
        {
            vec![[0, 0, 0, 16, 1, 16]]
        }
        "repeater" | "comparator" => vec![[0, 0, 0, 16, 2, 16]],
        "daylight_detector" => vec![[0, 0, 0, 16, 6, 16]],
        _ if ends(&["wall_torch"]) => vec![turned([7, 3, 11, 9, 13, 14], turn)],
        _ if ends(&["torch"]) => vec![[7, 0, 7, 9, 10, 9]],
        _ if ends(&["candle"]) => vec![[7, 0, 7, 9, 6, 9]],
        "ladder" | "vine" => vec![turned([0, 0, 15, 16, 16, 16], turn)],
        _ if ends(&["wall_sign", "wall_banner"]) => vec![turned([0, 4, 14, 16, 12, 16], turn)],
        _ if ends(&["_sign", "sign"]) => vec![[7, 0, 7, 9, 9, 9], [0, 9, 7, 16, 16, 9]],
        _ if ends(&["_banner"]) => vec![[7, 0, 7, 9, 16, 9], [1, 4, 6, 15, 16, 7]],
        _ if ends(&["_bed", "bed"]) => vec![[0, 3, 0, 16, 9, 16]],
        _ if ends(&["chest"]) => vec![[1, 0, 1, 15, 14, 15]],
        _ if ends(&["_head", "_skull", "skull"]) && n != "piston_head" => {
            vec![[4, 0, 4, 12, 8, 12]]
        }
        "piston_head" => match b.is("facing") {
            "up" => vec![[0, 12, 0, 16, 16, 16], [6, 0, 6, 10, 12, 10]],
            "down" => vec![[0, 0, 0, 16, 4, 16], [6, 4, 6, 10, 16, 10]],
            _ => vec![
                turned([0, 0, 0, 16, 16, 4], turn),
                turned([6, 6, 4, 10, 10, 16], turn),
            ],
        },
        _ if ends(&["anvil"]) => vec![
            [2, 0, 2, 14, 4, 14],
            [6, 4, 5, 10, 10, 11],
            turned([3, 10, 0, 13, 16, 16], turn),
        ],
        _ if ends(&["lantern"]) && !matches!(n, "sea_lantern" | "jack_o_lantern") => {
            let up = u8::from(b.yes("hanging"));
            vec![[5, up, 5, 11, 7 + up, 11], [6, 7 + up, 6, 10, 9 + up, 10]]
        }
        _ if ends(&["chain"]) || matches!(n, "end_rod" | "lightning_rod") => {
            vec![match (b.is("axis"), b.is("facing")) {
                ("x", _) | (_, "east" | "west") => [0, 7, 7, 16, 9, 9],
                ("z", _) | (_, "north" | "south") => [7, 7, 0, 9, 9, 16],
                _ => [7, 0, 7, 9, 16, 9],
            }]
        }
        "farmland" | "dirt_path" | "grass_path" => vec![[0, 0, 0, 16, 15, 16]],
        "soul_sand" | "mud" => vec![[0, 0, 0, 16, 14, 16]],
        "honey_block" | "cactus" => vec![[1, 0, 1, 15, 15, 15]],
        "enchanting_table" => vec![[0, 0, 0, 16, 12, 16]],
        "end_portal_frame" => vec![[0, 0, 0, 16, 13, 16]],
        "end_portal" => vec![[0, 6, 0, 16, 12, 16]],
        "nether_portal" => vec![match b.is("axis") {
            "z" => [6, 0, 0, 10, 16, 16],
            _ => [0, 0, 6, 16, 16, 10],
        }],
        "stonecutter" => vec![[0, 0, 0, 16, 9, 16]],
        "bell" => vec![[5, 4, 5, 11, 12, 11]],
        "campfire" | "soul_campfire" => vec![[0, 0, 0, 16, 7, 16]],
        "cake" => vec![[1, 0, 1, 15, 8, 15]],
        "dragon_egg" => vec![[1, 0, 1, 15, 16, 15]],
        "conduit" => vec![[5, 5, 5, 11, 11, 11]],
        "flower_pot" => vec![[5, 0, 5, 11, 6, 11]],
        "brewing_stand" => vec![[1, 0, 1, 15, 2, 15], [7, 0, 7, 9, 14, 9]],
        "lectern" => vec![
            [0, 0, 0, 16, 2, 16],
            [4, 2, 4, 12, 15, 12],
            [0, 12, 1, 16, 16, 15],
        ],
        "hopper" => vec![
            [0, 10, 0, 16, 16, 16],
            [4, 4, 4, 12, 10, 12],
            [6, 0, 6, 10, 4, 10],
        ],
        _ if ends(&["cauldron"]) => vec![
            [0, 3, 0, 16, 4, 16],
            [0, 3, 0, 2, 16, 16],
            [14, 3, 0, 16, 16, 16],
            [2, 3, 0, 14, 16, 2],
            [2, 3, 14, 14, 16, 16],
        ],
        "composter" => vec![
            [0, 0, 0, 16, 2, 16],
            [0, 2, 0, 2, 16, 16],
            [14, 2, 0, 16, 16, 16],
            [2, 2, 0, 14, 16, 2],
            [2, 2, 14, 14, 16, 16],
        ],
        "tripwire_hook" => vec![turned([6, 1, 10, 10, 9, 16], turn)],
        _ if n.starts_with("potted_") => vec![[5, 0, 5, 11, 6, 11], [6, 6, 6, 10, 14, 10]],
        _ if plant(n) => PLANT.to_vec(),
        _ => Vec::new(),
    })
}

/// A post with what leads from it to its neighbours.
fn arms(b: &Block<'_>, post: Box, arm: &[Box]) -> Vec<Box> {
    let mut all = vec![post];
    for (i, side) in ["north", "east", "south", "west"].into_iter().enumerate() {
        if b.yes(side) {
            all.extend(arm.iter().map(|a| turned(*a, i)));
        }
    }
    all
}

fn plant(n: &str) -> bool {
    const ENDS: [&str; 15] = [
        "_sapling",
        "_tulip",
        "_mushroom",
        "_roots",
        "_coral",
        "_fan",
        "_stem",
        "_plant",
        "_bush",
        "_flower",
        "_orchid",
        "_sprouts",
        "_eyeblossom",
        "_propagule",
        "grass",
    ];
    const ALL: &str = " fern large_fern dandelion poppy allium azure_bluet oxeye_daisy cornflower \
        lily_of_the_valley wither_rose torchflower sunflower lilac peony wheat carrots potatoes \
        beetroots nether_wart sugar_cane cobweb web kelp seagrass bamboo sea_pickle fire soul_fire \
        cocoa tallgrass double_plant yellow_flower red_flower deadbush reeds pitcher_crop \
        torchflower_crop spore_blossom small_dripleaf big_dripleaf hanging_moss pink_petals \
        sweet_berry_bush pointed_dripstone twisting_vines weeping_vines cave_vines ";
    ENDS.iter().any(|e| n.ends_with(e))
        && !matches!(n, "crimson_stem" | "warped_stem" | "mushroom_stem")
        && !n.ends_with("mangrove_roots")
        && !n.starts_with("stripped_")
        || ALL.split(' ').any(|w| w == n)
}
