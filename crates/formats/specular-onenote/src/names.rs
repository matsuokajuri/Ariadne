//! The numbers of object kinds and properties. [MS-ONE] 2.1.12 and 2.1.13; the ones that
//! document leaves out come from the property list of onenote_parser 2.1.1 (MPL-2.0,
//! <https://github.com/msiemens/onenote.rs>).

/// Object kinds.
pub mod kind {
    pub const CONTENTS: u32 = 0x0002_0001;
    pub const PAGE_METADATA: u32 = 0x0002_0030;
    pub const CONFLICT_METADATA: u32 = 0x0002_0038;
    pub const SECTION: u32 = 0x0006_0007;
    pub const PAGE: u32 = 0x0006_000B;
    pub const OUTLINE: u32 = 0x0006_000C;
    pub const ELEMENT: u32 = 0x0006_000D;
    pub const TEXT: u32 = 0x0006_000E;
    pub const IMAGE: u32 = 0x0006_0011;
    pub const NUMBER: u32 = 0x0006_0012;
    pub const INK: u32 = 0x0006_0014;
    pub const GROUP: u32 = 0x0006_0019;
    pub const TABLE: u32 = 0x0006_0022;
    pub const ROW: u32 = 0x0006_0023;
    pub const CELL: u32 = 0x0006_0024;
    pub const TITLE: u32 = 0x0006_002C;
    pub const FILE: u32 = 0x0006_0035;
    pub const FRAME: u32 = 0x0006_0058;
}

/// Property ids without their type: the lower 26 bits.
pub mod prop {
    // What hangs below what.
    pub const CONTENT: u32 = 0x1C1F;
    pub const CHILDREN: u32 = 0x1C20;
    pub const STRUCTURE: u32 = 0x1D5F;
    pub const CHILD_SPACES: u32 = 0x1D63;
    pub const METADATA: u32 = 0x3442;
    pub const NUMBERS: u32 = 0x1C26;
    pub const CHILD_LEVEL: u32 = 0x1C03;

    // Sections, pages and tables of contents.
    pub const SECTION_FILE: u32 = 0x1D69;
    pub const SECTION_NAME: u32 = 0x349B;
    pub const CACHED_TITLE: u32 = 0x1CF3;
    pub const CACHED_PAGE_TITLE: u32 = 0x1D3C;
    pub const PAGE_LEVEL: u32 = 0x1DFF;
    pub const CREATED: u32 = 0x1C65;
    pub const DELETED: u32 = 0x1DE9;
    pub const CONFLICT: u32 = 0x1D7C;
    pub const PAGE_WIDTH: u32 = 0x1C01;
    pub const PAGE_HEIGHT: u32 = 0x1C02;
    pub const MARGIN_X: u32 = 0x1D0F;
    pub const MARGIN_Y: u32 = 0x1D10;
    pub const PAGE_RTL: u32 = 0x1C92;
    pub const TOC_CHILDREN: u32 = 0x1CF6;
    pub const TOC_NAME: u32 = 0x1D6B;
    pub const TOC_ORDER: u32 = 0x1CB9;
    pub const SECTION_COLOUR: u32 = 0x1CBE;

    // Layout, in half inches.
    pub const X: u32 = 0x1C14;
    pub const Y: u32 = 0x1C15;
    pub const MAX_WIDTH: u32 = 0x1C1B;
    pub const MAX_HEIGHT: u32 = 0x1C1C;
    pub const SIZED_BY_USER: u32 = 0x1CBD;
    pub const ALIGN_SELF: u32 = 0x1C84;
    pub const ALIGN_IN_PARENT: u32 = 0x1C3E;
    pub const INDENTS: u32 = 0x1C12;
    pub const ELEMENT_RTL: u32 = 0x1C34;
    pub const IS_TITLE: u32 = 0x1CB4;

    // Text.
    pub const TEXT: u32 = 0x1C22;
    pub const TEXT_ASCII: u32 = 0x3498;
    pub const RUN_ENDS: u32 = 0x1E12;
    pub const RUN_STYLES: u32 = 0x1E13;
    pub const RUN_DATA: u32 = 0x3499;
    pub const RUN_OBJECTS: u32 = 0x3458;
    pub const STYLE: u32 = 0x342C;
    pub const TEXT_LANGUAGE: u32 = 0x1CFE;
    pub const SPACE_BEFORE: u32 = 0x342E;
    pub const SPACE_AFTER: u32 = 0x342F;
    pub const LINE_SPACING: u32 = 0x3430;
    pub const ALIGNMENT: u32 = 0x3477;
    pub const TEXT_RTL: u32 = 0x3476;

    // Styles of paragraphs, runs and list numbers.
    pub const BOLD: u32 = 0x1C04;
    pub const ITALIC: u32 = 0x1C05;
    pub const UNDERLINE: u32 = 0x1C06;
    pub const STRIKE: u32 = 0x1C07;
    pub const SUPERSCRIPT: u32 = 0x1C08;
    pub const SUBSCRIPT: u32 = 0x1C09;
    pub const FONT: u32 = 0x1C0A;
    pub const FONT_SIZE: u32 = 0x1C0B;
    pub const COLOUR: u32 = 0x1C0C;
    pub const HIGHLIGHT: u32 = 0x1C0D;
    pub const LANGUAGE: u32 = 0x1C3B;
    pub const STYLE_NAME: u32 = 0x345A;
    pub const LINK: u32 = 0x1E14;
    pub const HIDDEN: u32 = 0x1E16;
    pub const MATH: u32 = 0x3401;
    pub const EMBEDDED: u32 = 0x1E22;
    pub const EMBEDDED_KIND: u32 = 0x3457;

    // List numbers.
    pub const NUMBER_FORMAT: u32 = 0x1C1A;
    pub const NUMBER_FONT: u32 = 0x1C52;
    pub const NUMBER_RESTART: u32 = 0x1CB7;
    pub const NUMBER_GAP: u32 = 0x1CCB;

    // Tables.
    pub const COLUMN_WIDTHS: u32 = 0x1D66;
    pub const BORDERS: u32 = 0x1D5E;
    pub const SHADING: u32 = 0x1E26;

    // Pictures, attached files and frames.
    pub const PICTURE: u32 = 0x1C3F;
    pub const WEB_PICTURE: u32 = 0x34C8;
    pub const PICTURE_WIDTH: u32 = 0x34CD;
    pub const PICTURE_HEIGHT: u32 = 0x34CE;
    pub const PICTURE_NAME: u32 = 0x1DD7;
    pub const ALT_TEXT: u32 = 0x1E58;
    pub const BACKGROUND: u32 = 0x1D13;
    pub const PICTURE_LINK: u32 = 0x1E20;
    pub const FILE_DATA: u32 = 0x1D9B;
    pub const FILE_NAME: u32 = 0x1D9C;
    pub const RECORDING: u32 = 0x1D24;
    pub const FRAME_ADDRESS: u32 = 0x35F3;

    // Tags.
    pub const TAGS: u32 = 0x3489;
    pub const TAG_DEFINITION: u32 = 0x3488;
    pub const TAG_STATUS: u32 = 0x3470;
    pub const TAG_SHAPE: u32 = 0x3464;
    pub const TAG_HIGHLIGHT: u32 = 0x3465;
    pub const TAG_COLOUR: u32 = 0x3466;
    pub const TAG_LABEL: u32 = 0x3468;

    // Ink.
    pub const INK_DATA: u32 = 0x3415;
    pub const STROKES: u32 = 0x3416;
    pub const PATH: u32 = 0x340B;
    pub const PEN: u32 = 0x3409;
    pub const PEN_DIMENSIONS: u32 = 0x340A;
    pub const PEN_HEIGHT: u32 = 0x340C;
    pub const PEN_WIDTH: u32 = 0x340D;
    pub const PEN_COLOUR: u32 = 0x340F;
    pub const PEN_NO_PRESSURE: u32 = 0x3411;
    pub const PEN_RASTER: u32 = 0x3413;
    pub const PEN_TRANSPARENCY: u32 = 0x3414;
    pub const INK_SCALE_X: u32 = 0x1C46;
    pub const INK_SCALE_Y: u32 = 0x1C47;
    pub const INK_START_X: u32 = 0x349E;
    pub const INK_START_Y: u32 = 0x349F;
    pub const INK_WIDTH: u32 = 0x34A0;
    pub const INK_HEIGHT: u32 = 0x34A1;
    pub const INK_SPACE_WIDTH: u32 = 0x1C27;

    // Equations.
    pub const MATH_KIND: u32 = 0x344F;
    pub const MATH_COLUMNS: u32 = 0x3451;
    pub const MATH_CHAR: u32 = 0x3453;
    pub const MATH_CLOSE: u32 = 0x3454;
    pub const MATH_SEPARATOR: u32 = 0x3455;
}
