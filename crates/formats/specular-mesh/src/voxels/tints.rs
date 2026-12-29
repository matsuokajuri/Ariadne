//! A plain colour for each block, close to what its picture looks like from far away. The
//! game's pictures belong to the game and are not used.

use super::Look;

/// The sixteen dyes in the order of their numbers; as wool, as terracotta.
pub(crate) const DYES: [(&str, [u8; 3], [u8; 3]); 16] = [
    ("white", [234, 236, 237], [210, 178, 161]),
    ("orange", [241, 118, 20], [162, 84, 38]),
    ("magenta", [190, 69, 180], [150, 88, 109]),
    ("light_blue", [58, 175, 217], [113, 109, 138]),
    ("yellow", [249, 198, 40], [186, 133, 35]),
    ("lime", [112, 185, 26], [104, 118, 53]),
    ("pink", [238, 141, 172], [162, 78, 79]),
    ("gray", [63, 68, 72], [58, 42, 36]),
    ("light_gray", [142, 142, 135], [135, 107, 98]),
    ("cyan", [21, 138, 145], [87, 91, 91]),
    ("purple", [122, 42, 173], [118, 70, 86]),
    ("blue", [53, 57, 157], [74, 60, 91]),
    ("brown", [114, 72, 41], [77, 51, 36]),
    ("green", [85, 110, 28], [76, 83, 42]),
    ("red", [161, 39, 35], [143, 61, 47]),
    ("black", [21, 21, 26], [37, 23, 16]),
];

/// A wood's name, and its planks, bark and leaves.
type Wood = (&'static str, [u8; 3], [u8; 3], [u8; 3]);

const WOODS: [Wood; 13] = [
    ("dark_oak", [67, 43, 20], [60, 47, 26], [60, 92, 34]),
    ("pale_oak", [228, 218, 216], [88, 78, 75], [120, 130, 120]),
    ("oak", [162, 131, 79], [109, 85, 51], [72, 116, 40]),
    ("spruce", [115, 85, 49], [59, 38, 17], [66, 102, 66]),
    ("birch", [192, 175, 121], [217, 215, 210], [104, 135, 68]),
    ("jungle", [160, 115, 81], [85, 68, 25], [58, 128, 26]),
    ("acacia", [168, 90, 50], [103, 97, 87], [92, 130, 32]),
    ("mangrove", [118, 54, 49], [84, 67, 41], [84, 122, 38]),
    ("cherry", [227, 178, 172], [55, 33, 44], [229, 173, 194]),
    ("bamboo", [193, 173, 80], [127, 144, 57], [100, 140, 50]),
    ("crimson", [101, 49, 71], [92, 26, 30], [115, 3, 3]),
    ("warped", [43, 105, 99], [58, 59, 78], [22, 120, 122]),
    ("azalea", [112, 90, 50], [112, 90, 50], [90, 114, 44]),
];

/// Names that say it all, or the part of a name that does; the first that fits counts.
const REST: &[(&str, [u8; 3])] = &[
    ("grass_block", [104, 150, 58]),
    ("grass_path", [148, 122, 65]),
    ("dirt_path", [148, 122, 65]),
    ("podzol", [92, 63, 24]),
    ("mycelium", [111, 99, 101]),
    ("farmland", [110, 76, 46]),
    ("rooted_dirt", [144, 104, 77]),
    ("coarse_dirt", [119, 86, 59]),
    ("dirt", [134, 96, 67]),
    ("mud_brick", [137, 104, 79]),
    ("packed_mud", [142, 107, 80]),
    ("mud", [60, 57, 61]),
    ("moss", [89, 110, 45]),
    ("red_sandstone", [186, 99, 29]),
    ("red_sand", [190, 102, 33]),
    ("sandstone", [216, 203, 155]),
    ("soul_sand", [81, 62, 51]),
    ("soul_soil", [76, 58, 47]),
    ("sand", [219, 207, 163]),
    ("gravel", [132, 127, 127]),
    ("clay", [161, 167, 179]),
    ("raw_iron", [166, 136, 107]),
    ("raw_gold", [222, 169, 47]),
    ("raw_copper", [154, 106, 79]),
    ("coal_block", [16, 16, 16]),
    ("iron_block", [220, 220, 220]),
    ("gold_block", [246, 208, 62]),
    ("diamond_block", [98, 237, 228]),
    ("emerald_block", [42, 203, 87]),
    ("lapis_block", [31, 67, 140]),
    ("redstone_block", [176, 25, 5]),
    ("netherite_block", [66, 61, 63]),
    ("ancient_debris", [94, 66, 58]),
    ("nether_gold_ore", [115, 55, 42]),
    ("quartz_ore", [118, 66, 62]),
    ("coal_ore", [106, 106, 105]),
    ("iron_ore", [136, 129, 123]),
    ("copper_ore", [125, 126, 118]),
    ("gold_ore", [145, 134, 107]),
    ("diamond_ore", [121, 141, 141]),
    ("emerald_ore", [108, 136, 116]),
    ("lapis_ore", [107, 118, 141]),
    ("redstone_ore", [140, 110, 110]),
    ("redstone_lamp", [96, 55, 30]),
    ("redstone_wire", [175, 24, 5]),
    ("redstone_torch", [171, 73, 33]),
    ("oxidized", [82, 163, 133]),
    ("weathered", [109, 146, 110]),
    ("exposed", [162, 126, 104]),
    ("copper", [192, 108, 80]),
    ("mossy_cobblestone", [110, 118, 95]),
    ("mossy_stone", [115, 121, 105]),
    ("cobbled_deepslate", [77, 77, 81]),
    ("deepslate", [80, 80, 83]),
    ("cobblestone", [128, 127, 128]),
    ("prismarine_brick", [99, 172, 158]),
    ("dark_prismarine", [52, 92, 76]),
    ("prismarine", [99, 156, 151]),
    ("purpur", [170, 126, 170]),
    ("quartz", [236, 230, 223]),
    ("polished_blackstone", [53, 49, 57]),
    ("gilded_blackstone", [56, 43, 38]),
    ("blackstone", [42, 36, 41]),
    ("smooth_stone", [159, 159, 159]),
    ("end_stone", [220, 223, 158]),
    ("glowstone", [172, 131, 84]),
    ("dripstone", [134, 107, 92]),
    ("sharpened_stone", [122, 122, 122]),
    ("lodestone", [147, 149, 153]),
    ("resin", [217, 99, 27]),
    ("red_nether_brick", [70, 7, 9]),
    ("nether_brick", [44, 22, 26]),
    ("stone", [126, 126, 126]),
    ("red_mushroom_block", [200, 47, 45]),
    ("brown_mushroom_block", [150, 112, 81]),
    ("mushroom_stem", [203, 196, 186]),
    ("red_mushroom", [217, 75, 68]),
    ("mushroom", [154, 117, 93]),
    ("brick", [151, 97, 83]),
    ("granite", [149, 103, 86]),
    ("diorite", [189, 188, 189]),
    ("andesite", [136, 136, 137]),
    ("tuff", [108, 110, 103]),
    ("calcite", [223, 224, 221]),
    ("amethyst", [134, 98, 191]),
    ("smooth_basalt", [72, 72, 78]),
    ("basalt", [81, 81, 86]),
    ("bedrock", [85, 85, 85]),
    ("crying_obsidian", [33, 10, 60]),
    ("obsidian", [15, 11, 25]),
    ("netherrack", [98, 38, 38]),
    ("nether_wart_block", [115, 3, 3]),
    ("nether_wart", [111, 18, 19]),
    ("magma", [143, 63, 32]),
    ("shroomlight", [241, 147, 71]),
    ("froglight", [245, 235, 190]),
    ("sea_lantern", [172, 200, 190]),
    ("jack_o_lantern", [215, 152, 53]),
    ("carved_pumpkin", [198, 118, 24]),
    ("pumpkin", [198, 118, 24]),
    ("melon", [111, 145, 31]),
    ("hay", [166, 136, 38]),
    ("target", [226, 170, 157]),
    ("bone_block", [229, 226, 207]),
    ("wet_sponge", [171, 181, 70]),
    ("sponge", [195, 192, 74]),
    ("dried_kelp", [50, 59, 39]),
    ("honeycomb", [229, 148, 30]),
    ("honey", [251, 185, 52]),
    ("bee_nest", [202, 160, 74]),
    ("beehive", [180, 146, 90]),
    ("slime", [112, 192, 92]),
    ("sculk", [13, 30, 36]),
    ("packed_ice", [141, 180, 250]),
    ("blue_ice", [116, 168, 253]),
    ("frosted_ice", [140, 181, 252]),
    ("ice", [145, 183, 253]),
    ("snow", [249, 254, 254]),
    ("lava", [212, 90, 18]),
    ("water", [47, 87, 190]),
    ("tinted_glass", [44, 38, 46]),
    ("glass", [205, 228, 232]),
    ("iron_bars", [136, 139, 135]),
    ("iron_door", [194, 193, 193]),
    ("iron_trapdoor", [202, 202, 202]),
    ("tnt", [182, 88, 84]),
    ("bookshelf", [162, 131, 79]),
    ("crafting_table", [128, 102, 63]),
    ("cartography_table", [103, 87, 67]),
    ("fletching_table", [197, 180, 133]),
    ("smithing_table", [57, 58, 70]),
    ("enchanting_table", [90, 40, 45]),
    ("ender_chest", [32, 48, 50]),
    ("chest", [162, 115, 42]),
    ("barrel", [134, 100, 58]),
    ("furnace", [110, 109, 109]),
    ("smoker", [100, 95, 88]),
    ("dispenser", [110, 109, 109]),
    ("dropper", [110, 109, 109]),
    ("observer", [98, 98, 98]),
    ("crafter", [112, 98, 99]),
    ("sticky_piston", [112, 118, 92]),
    ("piston", [130, 115, 85]),
    ("note_block", [89, 59, 41]),
    ("jukebox", [93, 64, 47]),
    ("composter", [112, 70, 32]),
    ("lectern", [173, 137, 83]),
    ("loom", [142, 119, 92]),
    ("hopper", [75, 74, 75]),
    ("cauldron", [74, 73, 74]),
    ("anvil", [69, 69, 69]),
    ("lantern", [106, 91, 84]),
    ("chain", [51, 58, 74]),
    ("campfire", [140, 100, 55]),
    ("torch", [225, 175, 80]),
    ("fire", [212, 140, 54]),
    ("beacon", [118, 221, 215]),
    ("conduit", [160, 139, 113]),
    ("spawner", [37, 47, 62]),
    ("command_block", [181, 136, 108]),
    ("structure_block", [90, 71, 92]),
    ("jigsaw", [81, 71, 82]),
    ("dragon_egg", [13, 9, 16]),
    ("end_portal_frame", [92, 121, 98]),
    ("end_portal", [10, 14, 22]),
    ("nether_portal", [90, 12, 190]),
    ("end_rod", [208, 198, 184]),
    ("chorus_flower", [151, 120, 151]),
    ("chorus", [94, 57, 94]),
    ("respawn_anchor", [76, 24, 150]),
    ("daylight_detector", [131, 116, 95]),
    ("lightning_rod", [198, 110, 80]),
    ("light_weighted_pressure_plate", [246, 208, 62]),
    ("heavy_weighted_pressure_plate", [220, 220, 220]),
    ("bell", [253, 230, 113]),
    ("cactus", [86, 127, 43]),
    ("sugar_cane", [149, 193, 101]),
    ("reeds", [149, 193, 101]),
    ("vine", [66, 105, 32]),
    ("lily_pad", [32, 128, 48]),
    ("kelp", [87, 130, 43]),
    ("seagrass", [50, 127, 8]),
    ("wheat", [167, 151, 73]),
    ("carrots", [82, 125, 38]),
    ("potatoes", [85, 135, 48]),
    ("beetroots", [93, 91, 30]),
    ("dandelion", [147, 172, 44]),
    ("yellow_flower", [147, 172, 44]),
    ("poppy", [160, 60, 40]),
    ("red_flower", [160, 60, 40]),
    ("rose", [131, 66, 37]),
    ("dead_bush", [107, 78, 40]),
    ("deadbush", [107, 78, 40]),
    ("cobweb", [228, 233, 234]),
    ("web", [228, 233, 234]),
    ("cake", [248, 222, 214]),
    ("flower_pot", [124, 68, 53]),
    ("potted_", [124, 68, 53]),
    ("skull", [188, 188, 180]),
    ("head", [150, 120, 95]),
    ("rail", [125, 111, 88]),
    ("ladder", [124, 97, 54]),
    ("lever", [111, 93, 67]),
    ("repeater", [160, 157, 156]),
    ("comparator", [166, 161, 159]),
    ("tripwire", [130, 130, 130]),
    ("brewing_stand", [122, 100, 80]),
    ("grindstone", [140, 140, 140]),
    ("stonecutter", [122, 118, 111]),
    ("cocoa", [139, 97, 55]),
    ("coral", [140, 70, 130]),
    ("sapling", [77, 106, 40]),
    ("fern", [97, 140, 56]),
    ("grass", [104, 150, 58]),
    ("roots", [110, 80, 60]),
    ("bush", [100, 130, 60]),
    ("plant", [97, 140, 56]),
    ("tulip", [120, 140, 80]),
    ("flower", [150, 130, 90]),
    ("leaves", [72, 116, 40]),
    ("log", [109, 85, 51]),
    ("planks", [162, 131, 79]),
    ("wooden", [162, 131, 79]),
    ("wood", [109, 85, 51]),
    ("terracotta", [152, 94, 67]),
    ("hardened_clay", [152, 94, 67]),
    ("shulker_box", [139, 96, 139]),
    ("wool", [234, 236, 237]),
    ("bed", [161, 39, 35]),
];

/// The look of a block, and whether its name was known.
pub(crate) fn look(name: &str) -> (Look, bool) {
    let mut look = Look::new([160, 155, 160]);
    let glass = name.contains("glass") && name != "tinted_glass";
    let color = dyed(name).or_else(|| wood(name)).or_else(|| {
        let own = REST.iter().find(|(part, _)| name.contains(part));
        own.map(|(_, c)| *c)
    });
    if let Some([r, g, b]) = color {
        look.color = [r, g, b, 255];
    }
    if name.contains("water") || name.contains("bubble_column") {
        look.color = [47, 87, 190, 150];
    } else if glass || name == "ice" || name == "frosted_ice" || name.contains("nether_portal") {
        look.color[3] = 100;
    } else if matches!(
        name,
        "slime_block" | "honey_block" | "slime" | "tinted_glass"
    ) {
        look.color[3] = 170;
    }
    look.glows = name.contains("lava")
        || matches!(
            name,
            "glowstone"
                | "sea_lantern"
                | "shroomlight"
                | "jack_o_lantern"
                | "torch"
                | "wall_torch"
                | "fire"
                | "soul_fire"
                | "end_rod"
                | "lit_pumpkin"
                | "lit_redstone_lamp"
                | "beacon"
                | "campfire"
        )
        || name.ends_with("froglight");
    (look, color.is_some())
}

fn dyed(name: &str) -> Option<[u8; 3]> {
    // Longest first: "light_blue" before "blue".
    let mut found: Option<&(&str, [u8; 3], [u8; 3])> = None;
    for d in &DYES {
        let fits = name.strip_prefix(d.0).is_some_and(|r| r.starts_with('_'));
        if fits && found.is_none_or(|f| f.0.len() < d.0.len()) {
            found = Some(d);
        }
    }
    let (dye, wool, clay) = found?;
    let rest = &name[dye.len() + 1..];
    if rest.starts_with("terracotta") || rest.starts_with("hardened_clay") {
        return Some(*clay);
    }
    const OWN: [&str; 14] = [
        "wool",
        "carpet",
        "concrete",
        "concrete_powder",
        "stained_glass",
        "stained_glass_pane",
        "glazed_terracotta",
        "shulker_box",
        "bed",
        "banner",
        "wall_banner",
        "candle",
        "candle_cake",
        "tulip",
    ];
    // Concrete is a little darker than wool.
    let k = if rest.starts_with("concrete") {
        0.88
    } else {
        1.0
    };
    OWN.contains(&rest)
        .then(|| wool.map(|v| (f32::from(v) * k) as u8))
}

fn wood(name: &str) -> Option<[u8; 3]> {
    let bare = name.strip_prefix("stripped_").unwrap_or(name);
    let (_, planks, bark, leaves) = WOODS.iter().find(|(w, ..)| {
        bare.strip_prefix(w)
            .is_some_and(|r| r.is_empty() || r.starts_with('_'))
    })?;
    let ends = |all: &[&str]| all.iter().any(|e| bare.ends_with(e));
    if ends(&["leaves", "sapling", "propagule", "wart_block"]) {
        Some(*leaves)
    } else if ends(&["_log", "_wood", "_stem", "_hyphae", "_block"]) && bare.len() == name.len() {
        Some(*bark)
    } else if ends(&["nylium"]) {
        Some(leaves.map(|v| v / 2 + 40))
    } else {
        Some(*planks)
    }
}
