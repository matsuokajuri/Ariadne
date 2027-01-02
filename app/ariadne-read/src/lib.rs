//! Ariadne 自己读的格式。
//!
//! Specular 的解码器不显示、或者只显示一个开头的文件，在这里排成页面，
//! 仍然以 [`Session`] 的样子交出去，播放器那边不用区分。

#[macro_use]
extern crate ariadne_lang;

mod accents;
mod aside;
pub mod ass;
pub mod bearings;
mod blender;
mod blockbench;
mod board;
mod book;
mod caj;
mod cast;
mod cert;
mod chain;
mod chem;
mod chm;
pub mod circuit;
mod city;
mod code;
mod coding;
pub mod colour;
mod cut;
mod dgn;
mod dwf;
mod dwg;
mod emoji;
#[cfg(windows)]
mod envelope;
mod facts;
mod fem;
pub mod fields;
mod fla;
pub mod flash;
mod fonts;
mod home;
mod icons;
mod keys;
mod lab;
mod letters;
mod lexer;
mod lightburn;
pub mod lights;
pub mod links;
mod live;
pub mod live_photo;
mod loose;
pub mod lyric;
mod lzx;
mod mail;
mod maps;
mod markdown;
mod markup;
mod maya;
mod mdp;
mod mermaid;
mod metafile;
mod mind;
mod molecule;
mod montage;
mod names;
pub mod office;
mod optics;
mod packed;
mod page;
mod partial;
pub mod path;
mod permit;
mod phylo;
pub mod pixels;
mod plain;
mod plist;
mod postscript;
mod presets;
mod quarto;
mod remarks;
mod resin;
mod saved;
mod scene;
pub mod scratch;
mod screenplay;
mod sealed;
mod shape;
mod shelf;
mod shortcut;
mod site;
mod slices;
pub mod solid;
mod songs;
pub mod spectra;
mod stitch;
mod substitute;
mod surfer;
mod svga;
mod tape;
mod terminal;
mod tiles;
mod tone;
mod torrent;
mod turn;
mod typeset;
mod warc;
mod waves;
mod web;
mod winhelp;
mod wolfram;
pub mod words;
mod wpg;
mod xfa;

use std::collections::HashSet;
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, LazyLock};

pub use book::{Side, Spread, spread};
pub use coding::{Read, Way, coding, read_as, ways};
pub use colour::PEAK;
pub use facts::{Facts, facts, lonlat, size, trim};
pub use keys::{forget, is_locked, remember};
pub use lights::Light;
pub use names::{Names, Scale};
pub use office::review;
pub use office::table::{Hits, Jump, Lines, Plan, Spot, Table, Tally};
pub use permit::forbids_copying;
pub use plain::{Leaf, Taste, set_leaf, set_taste};
pub use sealed::is_lyric as is_sealed_lyric;
pub use shape::{
    Shape, has_notes, line, lines, notes, presents, raw, rows, shape, table, write_with,
};
pub use slices::curve::{Curve, curve, has_curves};
pub use slices::{Values, Window, members, values, window, windowed};
use specular_core::Source;
use specular_decode::drawing::specular_vector::Generated;
use specular_decode::remark::Unshown;
use specular_decode::specular_mesh::ImageData;
use specular_decode::{DecodeError, Format, PageLabel, Registry, Result, Session, SlideImage};
pub use specular_drawpage::standing;
pub use turn::{can_turn, turn, turns};
pub use typeset::families;
pub use web::{set_heard, untagged};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    specular_decode::set_readers(specular_decode::Readers {
        drawing: dwg::outside,
        picture: |b| pixels::decode_rgba("picture", b).map(|p| (p.w, p.h, p.data)),
    });
    specular_decode::set_ifc_tessellator(&solid::ForIfc);
    specular_decode::specular_mesh::letters::set_letters(letters::line);
    Registry::default()
});

pub(crate) fn registry() -> &'static Registry {
    &REGISTRY
}

/// 解码器认这个扩展名，而且开得了：要另装程序或许可证不允许的不算。
pub fn knows(path: &Path) -> bool {
    static ALL: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        let mut all: HashSet<_> = registry().extension_claims().into_keys().collect();
        for e in ["braw", "ecw", "sid", "zarrurl"] {
            all.remove(e);
        }
        all
    });
    ALL.contains(extension(path).as_str())
}

/// 要放在 `main` 的第一句：这一份程序若是被自己叫起来读数据库的，读完就退出，不往下走。
pub fn host() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == specular_sandbox::EMBEDDED_ARG)
    {
        specular_decode_host::run();
    }
    specular_sandbox::client::embed();
}

/// 程序启动时调用一次：电子书、Markdown 和没嵌字体的 PDF 也用系统里的字体。
pub fn install() {
    host();
    specular_pdf::use_platform_fonts(substitute::find);
    specular_pdf::use_passwords(keys::used);
    #[cfg(windows)]
    specular_pdf::use_certificates(envelope::open);
    specular_subs::charset::use_judge(plain::second);
    specular_textdoc::markdown::use_painter(code::html);
    specular_decode::notebook::use_voice(|kind| tf!("输出内容未显示（{kind}）", kind));
    dress();
}

/// 界面换了语言：没说自己是哪国文字的书换一套字体。已经打开的要重新打开。
pub fn dress() {
    specular_epub::use_platform_fonts(specular_epub::PlatformFonts {
        serif: &["Georgia", "Times New Roman"],
        sans: &["Segoe UI", "Arial"],
        mono: &["Cascadia Mono", "Consolas"],
        by_language: &[
            ("zh", &["Microsoft YaHei"]),
            ("ja", &["Yu Gothic", "Meiryo"]),
            ("ko", &["Malgun Gothic"]),
        ],
        fallback: home::home().fallback,
    });
}

/// 程序启动后调用一次：上次没来得及删的临时文件，这次删掉。
pub fn sweep() {
    specular_thread::spawn("ariadne-sweep", scratch::sweep);
}

/// 程序退出前调用：等临时文件删干净。
pub fn tidy() {
    scratch::tidy();
}

/// 打开一个文件：先看这里有没有更好的读法，再交给 Specular，都不认识就看是不是文字。
pub fn open(source: Arc<Source>) -> Result<Arc<dyn Session>> {
    if !source.is_folder() && source.bytes().is_empty() {
        return Err(told(t!("文件为空")));
    }
    let registry = registry();
    if let Some(r) = own(&source) {
        return r;
    }
    match registry.open(Arc::clone(&source)) {
        Ok(s) => {
            if let Some(r) = xfa::open(&source, s.as_ref()) {
                return r;
            }
            let s = turn::applied(s)?;
            let book = s
                .font()
                .and_then(|f| fonts::open(&f.file, source, s.info().format));
            book.unwrap_or_else(|| Ok(slices::spread(s)))
        }
        // 自己认识的图片，坏了就说坏了：交给别人也打不开，还要等上半天。
        Err(e) if is_still(&source) => Err(e),
        Err(_) if let Some(why) = slices::marks::alone(source.bytes()) => Err(told(&why)),
        // 要密码的，别拿它的源代码给人看。
        Err(e) if keys::is_locked(&e) => Err(e),
        // PDF 的源代码也没法看。
        Err(e) if source.bytes().starts_with(b"%PDF-") => Err(e),
        // 数据库和数据表：里面是地图的上游已经开了，剩下的当表格看。
        Err(e) => path::sliced(&source)
            .or_else(|| office::records::open(&source))
            .or_else(|| office::lotus::open(&source))
            .or_else(|| other(&source, Guess::Sure))
            .or_else(|| {
                remarks::put(
                    &source,
                    only_source(&e, source.path()).into_iter().collect(),
                );
                as_text(&source)
            })
            .or_else(|| other(&source, Guess::Maybe))
            .unwrap_or_else(|| Err(sealed::whose(source.path()).unwrap_or(e))),
    }
}

/// 认得出是图纸，但是画不了，只好显示源代码的：说明原因。
fn only_source(e: &DecodeError, path: &Path) -> Option<String> {
    /// 用文字写的图形、模型、地图和书。别的扩展名也可能就是源代码，不能说它坏了。
    const DRAWN: &str = " svg eps ps dxf stl ply step stp iges igs gltf geojson topojson kml gpx \
                         wrl x3d dae amf off 3dxml fb2 drawio kicad_sch kicad_pcb ";
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    (!matches!(e, DecodeError::Cancelled) && DRAWN.contains(&format!(" {ext} ")))
        .then(|| t!("文件无法按其格式显示，当前显示文件源代码").into())
}

/// 开头写明了是哪种图片，而且那种图片自己就读得了。
fn is_still(source: &Source) -> bool {
    if source.is_folder() {
        return false;
    }
    let b = source.bytes();
    let has = |at: usize, all: &[&[u8]]| {
        let b = b.get(at..).unwrap_or_default();
        all.iter().any(|m| b.starts_with(m))
    };
    let marks: [&[u8]; 10] = [
        b"\x89PNG",
        b"\xFF\xD8\xFF",
        b"GIF87a",
        b"GIF89a",
        b"v/1\x01",
        b"II*\0",
        b"MM\0*",
        b"\0\0\0\x0CJXL ",
        b"\0\0\0\x0CjP  ",
        b"\xFF\x4F\xFF\x51",
    ];
    has(0, &marks)
        || has(0, &[b"RIFF"]) && has(8, &[b"WEBP"])
        || has(4, &[b"ftyp"]) && has(8, &[b"avif", b"avis", b"heic", b"heix", b"mif1"])
        // 只有两个字的，再对一下头有多长。
        || has(0, &[b"BM"]) && matches!(b.get(14..18), Some([12 | 40 | 52 | 56 | 64 | 108 | 124, 0, 0, 0]))
}

/// 问“别的读法”时有多少把握。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guess {
    /// 内容就像它认识的才打开。
    Sure,
    /// 只有扩展名对也试试。
    Maybe,
    /// 里面有视频画面才打开（Flash：没有视频的是矢量动画，不归它管）。
    Film,
}

/// 谁都不认识时，程序另外接进来的读法（见 [`also`]）。
pub type Other = fn(&Arc<Source>, Guess) -> Option<Result<Arc<dyn Session>>>;

static OTHER: std::sync::OnceLock<Other> = std::sync::OnceLock::new();

/// 接一个最后才问的读法，程序开头调用一次。
pub fn also(f: Other) {
    let _ = OTHER.set(f);
}

fn other(source: &Arc<Source>, how: Guess) -> Option<Result<Arc<dyn Session>>> {
    if source.is_folder() || source.bytes().is_empty() {
        return None;
    }
    if needs_key(source.bytes()) {
        let why = t!("音频内容已加密，需要游戏中的密钥，无法播放");
        return Some(Err(told(why)));
    }
    OTHER.get().and_then(|f| f(source, how))
}

/// 游戏里的音频（HCA、ADX），加了密的。没有密钥也解得出声音来，不过全是噪声。
fn needs_key(b: &[u8]) -> bool {
    if b.len() < 32 {
        return false;
    }
    // HCA：每段的名字最高位可能是 1；加密的方式在 `ciph` 里，56 是要密钥的。
    let plain = |at: usize| {
        let own = b.get(at..at + 4)?;
        Some([0, 1, 2, 3].map(|i| own[i] & 0x7F))
    };
    if plain(0) == Some(*b"HCA\0") {
        let end = usize::from(u16::from_be_bytes([b[6], b[7]])).min(b.len());
        let at = (8..end.saturating_sub(5)).find(|i| plain(*i) == Some(*b"ciph"));
        return at.is_some_and(|i| b[i + 4..i + 6] == [0, 56]);
    }
    // ADX：开头写着版权说明从哪儿开始；第 19 个字节是 8 或 9 的加了密。
    let adx = b.starts_with(&[0x80, 0]) && {
        let at = usize::from(u16::from_be_bytes([b[2], b[3]]));
        at >= 6 && b.get(at - 2..at + 4) == Some(b"(c)CRI")
    };
    adx && matches!(b.get(19), Some(8 | 9))
}

/// 自己读得更好的；不归这里管的返回 `None`。
fn own(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    if source.is_folder() {
        return None;
    }
    let path = source.path();
    let open = |kind, format| Some(plain::open(Arc::clone(source), kind, format));
    let ext = extension(path);
    if let Some(why) = sealed::why(&ext, source.bytes()) {
        return Some(Err(why));
    }
    // 心电、脑电的数据和标注，说明在旁边。
    if matches!(ext.as_str(), "dat" | "atr" | "qrs" | "eeg")
        && let Some(s) = waves::described(source)
    {
        return Some(s);
    }
    match ext.as_str() {
        // 布鲁克导出的数据列；同名的是 WPS 演示的模板。
        "dpt" if lab::is_columns(source.bytes()) => lab::open(source),
        "nfo" | "diz" => open(plain::Kind::Art, Format::Nfo),
        "txt" | "text" => open(plain::Kind::Prose, Format::PlainText),
        // Excel 存成的网页：几张表分在几个文件里，浏览器只看得到第一张。
        e if web::is_page(e) => web::is_workbook(source.bytes())
            .then(|| office::open_web(source))
            .flatten()
            .or_else(|| web::open(source)),
        // 游戏里的地形，和一种 MIDI 同名。
        "hmp" if source.bytes().starts_with(b"HMP") && source.bytes().get(4) == Some(&0) => {
            Some(Err(DecodeError::UnsupportedFormat))
        }
        // 脑电的 `.bdf`，和有限元模型、点阵字体同名。
        "bdf" if waves::is(source.bytes()) => Some(waves::open(source)),
        e if solid::is_solid(e) => solid_or_other(source),
        "brep" | "brp" | "fcstd" | "fcstd1" | "sat" | "sab" | "smt" | "smb" => {
            solid::open_shape(source)
        }
        // 绣花机的 .tap 和刀路的同名。
        "tap" if source.bytes().starts_with(b"LA:") => stitch::open(source, "tap"),
        e if stitch::is_stitch(e) && e != "tap" => stitch::open(source, e),
        e if path::is_path(e) => path::open(source),
        "emf" | "wmf" | "emz" | "wmz" => metafile::open(source),
        "wpg" => wpg::open(source),
        "dgn" if dgn::sniff(source.bytes()) => dgn::open(source),
        e if office::glimpse::is_glimpse(e) => office::glimpse::open(source, e),
        "icl" | "exe" | "dll" | "ocx" | "cpl" | "scr" | "mun" => icons::open(source),
        "fla" | "xfl" => fla::open(source),
        "swf" if flash::is_video(source.bytes()) => {
            other(source, Guess::Film).or_else(|| flash::open(source))
        }
        // 没有 Edge 的，里面的视频还能放。
        "swf" => flash::open(source).or_else(|| other(source, Guess::Film)),
        e if office::is_office(e) => office_named(source, e),
        // `.key` 也可以是密钥。
        e if office::iwork::is(e) && office::iwork::sniff(source.bytes()) => {
            Some(office::iwork::open(source))
        }
        // 字幕和歌词单独打开，就是一份文字。
        "srt" | "vtt" | "ass" | "ssa" | "lrc" | "smi" | "sami" | "sbv" | "mpl" | "elrc"
        | "lrcx" | "spl" | "yrc" | "krc" | "lys" | "lyl" | "lqe" => as_text(source),
        "csv" => Some(office::csv::open(Arc::clone(source), Format::Csv)),
        "tsv" | "tab" => Some(office::csv::open(Arc::clone(source), Format::Tsv)),
        "dif" | "slk" | "sylk" => office::exchange::open(source),
        // Works 后来的 .wks、.xlr 其实是 Excel 的。
        "wks" | "wk1" | "wk3" | "wk4" | "wrk" | "wr1" | "123" | "wq1" | "wq2" | "wb1" | "wb2"
        | "wb3" | "qpw" | "wdb" => {
            office::lotus::open(source).or_else(|| office_named(source, "xls"))
        }
        "log" if !specular_decode::sniff::is_skyscan_log(path) => {
            open(plain::Kind::Log, Format::PlainText)
        }
        "dxf" => dwg::open_dxf(source),
        // 写坏了的，就照样显示成代码。
        "xml" if office::is_flat(source.bytes()) => office::open(source, "").ok().map(Ok),
        "xml" if office::project::is_xml(source.bytes()) => office::project::open(source),
        // 名叫 svg 的不一定是图片：说明了是 SVG 的才是，浏览器也这么认。
        "xml" if is_named_svg(source.bytes()) => as_text(source),
        e @ ("eot" | "dfont" | "suit") => fonts::open_wrapped(source, e),
        e @ ("sfd" | "glyphs" | "glif" | "ufoz" | "ttx") => {
            fonts::draft(source, e).or_else(|| as_text(source))
        }
        "plist" if fonts::in_ufo(source.path()) => {
            fonts::draft(source, "plist").or_else(|| as_text(source))
        }
        // 模板 .dwt、备份 .bak 里也是图纸，看内容就行。
        "grd" if surfer::sniff(source.bytes()) => Some(surfer::open(source)),
        e if presets::is(source.bytes(), e) => Some(presets::open(source, e)),
        _ if dwg::is_dwg(source.bytes()) => Some(dwg::open(source)),
        "dwf" | "w2d" => dwf::open(source),
        "dwfx" => dwf::open_xps(source),
        _ if chm::sniff(source.bytes()) => Some(chm::open(source)),
        _ if winhelp::sniff(source.bytes()) => Some(winhelp::open(source)),
        "md" | "markdown" | "mdown" | "mkd" => markdown::open(source),
        "textpack" => markdown::open_pack(source),
        // 同名的游戏模型是二进制的，交给上游。
        "mdx" if !source.bytes().starts_with(b"MDLX") => markdown::open(source),
        "mdl" if !source.bytes().starts_with(b"ID") => as_text(source),
        "smd" if !source.bytes().trim_ascii_start().starts_with(b"version") => as_text(source),
        e if quarto::is(e) => markdown::open_quarto(source),
        "ipynb" => markdown::open_notebook(source),
        "mlx" => live::open(source),
        "nb" | "cdf" if wolfram::is(source.bytes()) => wolfram::open(source),
        "m" if live::is_plain(source.bytes()) => live::open(source),
        "webarchive" => saved::open_webarchive(source),
        "maff" => Some(saved::open_maff(source)),
        "wacz" => Some(warc::open(source)),
        "ma" => maya::open(source).or_else(|| as_text(source)),
        e if e == "blend" || source.bytes().starts_with(b"BLENDER") => Some(blender::open(source)),
        _ if warc::is_warc(source.bytes()) => Some(warc::open(source)),
        _ if plist::is_binary(source.bytes()) => saved::open_list(source),
        // 也是 ProjectLibre 的计划，Java 写的。
        "pod" if source.bytes().starts_with(&[0xac, 0xed]) => office::project::open(source),
        e if markup::Kind::of(e).is_some() => markup::open(source, markup::Kind::of(e)?),
        "mmd" | "mermaid" => mermaid::open(source),
        "nwk" | "newick" | "tre" | "tree" | "treefile" | "contree" | "nex" | "nexus" | "nxs" => {
            phylo::open(source).or_else(|| as_text(source))
        }
        "bpmn" | "dmn" => drawn_or_text(source, Format::Bpmn),
        "graphml" | "gexf" => drawn_or_text(source, Format::Graph),
        // 多半是地图；写成 graph [ … ] 的是图。
        "gml" => city::open(source).or_else(|| drawn_or_text(source, Format::Graph)),
        "citygml" => city::open(source).or_else(|| as_text(source)),
        "json" | "jsonl" | "cityjson" | "xml" if let Some(own) = city::open(source) => Some(own),
        "torrent" => torrent::open(source),
        e if optics::is(e, source.bytes()) => Some(optics::open(source)),
        e if cert::is(e) => cert::open(source).or_else(|| as_text(source)),
        "lbrn" | "lbrn2" => lightburn::open(source).or_else(|| as_text(source)),
        e if fem::is(e) => fem::open(source, e),
        e if molecule::is(e) => molecule::open(source, e),
        "" if molecule::is_named(path) => molecule::open(source, "vasp"),
        "cif" | "mmcif" if let Some(own) = molecule::open_parts(source) => Some(own),
        e if resin::is(e) => resin::open(source, e),
        e if screenplay::is(e) => screenplay::open(source, e),
        "cdxml" | "cdx" => chem::open(source).or_else(|| as_text(source)),
        e @ ("url" | "webloc" | "desktop") => shortcut::open(source, e).or_else(|| as_text(source)),
        e if tone::is_tone(e) => tone::open(source, e),
        "one" | "onetoc2" => office::onenote::open(source),
        // 搬运用的那几种是文本，别当文章打开；压缩过的也别去里面找别的。
        "avro" | "orc" | "sav" | "zsav" | "por" | "dta" | "sas7bdat" | "xpt" | "rds" | "rda"
        | "rdata" => office::records::open(source),
        // 翻译软件的 `.tmx` 是另一回事。
        "json" | "tmx" if tiles::is_tiled(source.bytes()) => Some(tiles::open(source)),
        e if office::records::pairs::is(e)
            || e == "ts" && office::records::pairs::is_qt(source.bytes()) =>
        {
            office::records::open(source).or_else(|| as_text(source))
        }
        // 读不出来的，照文本或别的来。
        e if lab::is(e, source.bytes()) => lab::open(source),
        _ if waves::is(source.bytes()) => Some(waves::open(source)),
        "mseed" | "miniseed" | "ms3" | "seed" | "sac" => Some(waves::open(source)),
        // 只有井的说明、没有数据的，说明还是能看。
        "las" if waves::well::is(source.bytes()) => waves::well::open(source)
            .filter(Result::is_ok)
            .or_else(|| as_text(source)),
        "hea" => waves::physio(source).or_else(|| as_text(source)),
        "vhdr" => waves::brain(source).or_else(|| as_text(source)),
        "scrivx" => shelf::scriv::open(source).or_else(|| as_text(source)),
        "evtx" | "evt" | "pcap" | "pcapng" | "cap" | "odb" | "prism" | "mks" => {
            office::records::open(source)
        }
        "gz" if let Some(own) = office::records::traces::unpacked(source) => {
            office::records::open(&own)
        }
        "pzfx" => office::records::open(source).or_else(|| as_text(source)),
        e if office::records::genes::is(e, source.bytes()) => office::records::open(source)
            .filter(Result::is_ok)
            .or_else(|| as_text(source)),
        "raw" if specular_decode::specular_jcamp::spice::sniff(source.bytes()) => {
            office::records::open(source)
        }
        e if office::records::weights::is(e)
            || office::records::kin::is(e)
            || office::records::pickle::is(e) =>
        {
            office::records::open(source).or_else(|| as_text(source))
        }
        "pub" => office::publisher::open(source),
        "ofd" => office::ofd::open(source),
        "xopp" | "xoj" => office::xournal::open(source),
        "cdr" | "cdt" | "cmx" => office::corel::open(source),
        "sdocx" => office::sdocx::open(source),
        "rmdoc" => office::remarkable::open(source),
        _ if office::remarkable::is_page(source.bytes()) => office::remarkable::open(source),
        _ if scene::is(source.bytes(), &ext) => Some(scene::open(source, &ext)),
        _ if office::supernote::sniff(source.bytes()) => Some(office::supernote::open(source)),
        "apkg" | "colpkg" => office::records::anki::open(source),
        "sla" => office::idml::scribus::open(source).or_else(|| as_text(source)),
        "idml" | "idms" | "icml" | "icma" | "icmt" => {
            office::idml::open(source).or_else(|| as_text(source))
        }
        // MindNode 存成的文件夹里，内容是这个。
        "xml" if mind::is_node(source) => mind::open(source, "mindnode"),
        e @ ("mindnode" | "xmind" | "mmap" | "mmat" | "smmx" | "itmz" | "km" | "mm" | "opml") => {
            mind::open(source, e)
        }
        e @ ("eml" | "emlx" | "msg" | "oft" | "mbox" | "mbx" | "ics" | "ical" | "ifb" | "vcs"
        | "vcf" | "vcard" | "nws" | "pst" | "ost" | "dbx" | "olm" | "tnef" | "enex") => {
            mail::open(source, e)
        }
        "p7m" => Some(mail::open_sealed(source)),
        _ if mail::is_packed(source.bytes()) => mail::open(source, "tnef"),
        "mpp" | "mpt" | "mpx" | "xer" | "gan" | "planner" | "mrproject" => {
            office::project::open(source)
        }
        "epub" | "mobi" | "azw" | "azw3" | "azw4" | "kfx" | "prc" | "fb2" | "umd" | "snb"
        | "fb3" | "tcr" | "lrf" => shelf::replica(source).or_else(|| book::open(source)),
        "tgs" => sticker(source),
        "svga" => Some(svga::open(source)),
        "bbmodel" => blockbench::open(source),
        "livp" => live_photo::open(source),
        e if songs::is(e) => songs::open(source),
        e if tape::is(e) => tape::open(source),
        e if packed::is(e) => packed::open(source),
        "xml" if songs::is_score(source.bytes()) => songs::open(source),
        "epro" | "epro2" | "elibz" | "elibz2" => Some(circuit::open(source)),
        "json" if circuit::like(source) => Some(circuit::open(source)),
        "ldtk" | "tmj" => Some(tiles::open(source)),
        "cast" => cast::open(source).or_else(|| as_text(source)),
        e @ ("wkt" | "ewkt" | "wkb" | "ewkb" | "e00" | "czml" | "qgs" | "qgz") => {
            maps::open(source, e).or_else(|| as_text(source))
        }
        "ttyrec" => Some(cast::open(source).unwrap_or_else(|| Err(broken()))),
        _ if montage::like(source) => montage::open(source).or_else(|| as_text(source)),
        "mdp" => mdp::open(source),
        e @ ("pgn" | "fen" | "epd" | "sgf" | "gib" | "ngf" | "ugi" | "kif" | "kifu" | "ki2"
        | "ki2u" | "csa" | "xqf") => board::open(source, e),
        // 同名的多半是漫画压缩包。
        e @ ("cbr" | "cbl") if board::is_bridge(source.bytes()) => board::open(source, e),
        // 多半是蛋白质的结构，也可能是 Palm 上的书。
        "pdb" => book::open(source),
        "caj" => caj::open(source),
        // 看内容：EPS、PS、老版本的 AI，还有“打印到文件”得到的。
        _ if postscript::is_postscript(source) => postscript::open(source),
        _ => None,
    }
}

/// Telegram 的动画贴纸：压缩过的 Lottie。
fn sticker(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let mut text = Vec::new();
    let mut all = flate2::read::GzDecoder::new(source.bytes()).take(64 << 20);
    all.read_to_end(&mut text).ok()?;
    let own = Source::from_vec(source.path().with_extension("json"), text);
    Some(registry().open_as(Arc::new(own), Format::Lottie))
}

/// 图表：文件里写了怎么摆的画出来，只写了内容的照原文显示。
fn drawn_or_text(source: &Arc<Source>, format: Format) -> Option<Result<Arc<dyn Session>>> {
    match registry().open_as(Arc::clone(source), format) {
        Err(DecodeError::Unsupported(_)) => as_text(source),
        Err(_) => None,
        ok => Some(ok),
    }
}

/// 最外面一层叫 `svg`，却没说是 SVG 图片的 XML。
fn is_named_svg(b: &[u8]) -> bool {
    let head = &b[..b.len().min(64 << 10)];
    let has = |w: &[u8]| memchr::memmem::find(head, w).is_some();
    has(b"<svg") && !has(b"http://www.w3.org/2000/svg")
}

/// STEP、IGES 零件自己读；同样写法的建筑模型（IFC）交给上游。
fn solid_or_other(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let head = &source.bytes()[..source.bytes().len().min(8192)];
    let building = head.windows(4).any(|w| w.eq_ignore_ascii_case(b"'IFC"));
    (!building).then(|| solid::open(source))
}

/// 扩展名是 Office 的。很多网站和软件导出的 .xls、.doc 其实是网页或者文本。
fn office_named(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    if office::old::rtf::sniff(source.bytes()) && !web::ready() {
        // 没有 Edge：上游的解码器只认文字，也比打不开强。
        return Some(registry().open_as(Arc::clone(source), Format::Rtf));
    }
    if office::is_open(source.bytes()) && !office::is_sheet(ext) && !web::ready() {
        // 同上：排得粗一点，但看得到。
        return Some(registry().open_as(Arc::clone(source), Format::OpenDocument));
    }
    if office::is_genuine(source.bytes()) || office::prose::knows(source) {
        return Some(office::open(source, ext));
    }
    if office::is_sheet(ext)
        && web::disguised(source.bytes()).is_some()
        && let Some(s) = office::open_web(source)
    {
        return Some(s);
    }
    web::open_disguised(source).or_else(|| {
        let text = plain::source_file(source, false).ok()?.head_text(4096);
        // .pot 既是 PowerPoint 的模板，也是翻译用的模板。
        if ext == "pot" && text.lines().any(|l| l.starts_with("msgid ")) {
            return office::records::open(source).or_else(|| as_text(source));
        }
        Some(if office::is_sheet(ext) {
            office::csv::open(
                Arc::clone(source),
                if text.contains('\t') {
                    Format::Tsv
                } else {
                    Format::Csv
                },
            )
        } else {
            plain::open(Arc::clone(source), plain::Kind::Prose, Format::PlainText)
        })
    })
}

/// 内容是文字的，当代码或文本显示。
fn as_text(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    if source.is_folder() || source.bytes().is_empty() {
        return None;
    }
    let file = plain::source_file(source, false).ok()?;
    let name = source.path().file_name()?.to_string_lossy().into_owned();
    let show = |f| {
        Some(plain::show(
            f,
            &name,
            plain::Kind::Code,
            Arc::clone(source),
            Format::PlainText,
        ))
    };
    // 天文数据的说明每 80 个字一行，中间没有换行符。
    if source.bytes().starts_with(b"SIMPLE  =") {
        let text = file.head_text(usize::MAX);
        if text.is_ascii() && !text[..text.len().min(2880)].contains('\n') {
            let lines: Vec<&str> = text
                .as_bytes()
                .chunks(80)
                .map(|l| str::from_utf8(l).unwrap_or_default().trim_end())
                .collect();
            let text = lines.join("\n").into_bytes();
            if let Ok(f) = plain::text_file(Arc::new(text), false) {
                return show(f);
            }
        }
    }
    if extension(source.path()) == "json"
        && let Some(s) = code::spread_json(&file.head_text(usize::MAX))
        && let Ok(f) = plain::text_file(Arc::new(s.into_bytes()), false)
    {
        return show(f);
    }
    show(file)
}

/// 颜色是杜比视界自己的，视频里又没有写怎么换成普通颜色的。
fn dolby(s: &dyn Session) -> Option<String> {
    let v = s.video()?;
    v.dolby
        .is_some_and(|d| d.1 && v.unplayable.is_none())
        .then(|| t!("此视频仅支持杜比视界设备，颜色无法正确显示").to_owned())
}

/// 笔记、Markdown 里引用了、但没显示出来的图片；笔记里显示不了的输出。
fn left_out(s: &dyn Session) -> Vec<String> {
    let all = s.header().map(|h| &h.summary[..]).unwrap_or_default();
    let count = |key| all.iter().find(|(k, _)| *k == key).map(|(_, n)| n);
    let pictures = count("pictures-not-shown").map(|n| tf!("{n} 张图片未显示", n));
    let outputs = count("outputs-not-shown").map(|n| tf!("{n} 项输出内容未显示", n));
    pictures.into_iter().chain(outputs).collect()
}

/// 图纸查看器说“这种对象没画”时的写法，前面是对象的名字。
const NOT_DRAWN: &str = " entities are not drawn";

/// 列几个名字，一个也没有就返回 `None`。
fn some(v: Vec<&str>) -> Option<String> {
    (!v.is_empty()).then(|| ariadne_lang::some(&v))
}

/// 文档里有、可是页面上看不到的东西。
fn unshown(s: &dyn Session) -> Vec<String> {
    let all = s.unshown();
    let files = all.iter().filter_map(|u| match u {
        Unshown::Attachment(name) => Some(&**name),
        _ => None,
    });
    let files = some(files.collect()).map(|f| tf!("包含未显示的附件：{files}", files = f));
    let form = all
        .contains(&Unshown::LiveForm)
        .then(|| t!("动态表单（XFA）需使用 Adobe Acrobat 查看，当前仅显示占位页").to_owned());
    let lost = all.iter().find_map(|u| match u {
        Unshown::Damaged(n) if *n > 0 => Some(tf!("已跳过 {n} 处损坏的数据", n)),
        _ => None,
    });
    let media = all
        .contains(&Unshown::Media)
        .then(|| t!("不支持播放文档中的视频和音频").to_owned());
    let models = all
        .contains(&Unshown::Models)
        .then(|| t!("不支持显示文档中的三维模型").to_owned());
    let (whole, lacking) = all
        .iter()
        .find_map(|u| match u {
            Unshown::Pages { all, lacking } => Some((*all, *lacking)),
            _ => None,
        })
        .unwrap_or_default();
    // 数不出缺几页的：电子书断在半路。
    let short = all.contains(&Unshown::Pages {
        all: None,
        lacking: 0,
    });
    let short = short.then(|| ended().to_owned());
    let n = s.page_count();
    let pages = whole.map(|all| tf!("共 {all} 页，仅 {n} 页可以显示", all, n));
    let lacking = (lacking > 0).then(|| tf!("{n} 页的内容不完整", n = lacking));
    let pictures = all
        .contains(&Unshown::Pictures)
        .then(|| no_pictures().to_owned());
    let channels = all.iter().find_map(|u| match u {
        Unshown::Channels(n) => Some(tf!("{n} 个通道未显示", n)),
        _ => None,
    });
    let positions = all
        .contains(&Unshown::Positions)
        .then(|| t!("图像包含多个焦平面、时间点或位置，仅显示第一个").to_owned());
    pages
        .into_iter()
        .chain(channels)
        .chain(positions)
        .chain(short)
        .chain(lacking)
        .chain(form)
        .chain(files)
        .chain(media)
        .chain(models)
        .chain(lost)
        .chain(pictures)
        .collect()
}

/// 内容不对，解不下去。
fn broken() -> specular_decode::DecodeError {
    specular_decode::DecodeError::Malformed("broken data".into())
}

/// 文件断在半路，没下载完或者没拷完。
pub fn cut_short(b: &[u8]) -> bool {
    cut::short(b)
}

/// 打开了，但有些东西没画出来：告诉用户缺了什么。`short`：文件后面缺了一截。
pub fn missing(s: &dyn Session, short: bool) -> Vec<String> {
    let mut all = undrawn(s);
    let end = ended();
    if short {
        // 断了的文件，别的话多半是它引起的，先说它。
        all.retain(|l| l != end);
        all.insert(0, end.to_owned());
    }
    all
}

/// 到现在为止画过的页上，有没有图片解不开。
pub fn lost_pictures(s: &dyn Session) -> bool {
    s.unshown().contains(&Unshown::Pictures)
}

pub fn no_pictures() -> &'static str {
    t!("部分图片未显示")
}

/// 画面解出来了，但是有一截是空的。
pub fn torn() -> &'static str {
    t!("图像数据已损坏或不完整，部分画面缺失")
}

/// 文件断在半路，前面的都读出来了。
fn ended() -> &'static str {
    t!("文件不完整，末尾数据缺失")
}

fn undrawn(s: &dyn Session) -> Vec<String> {
    let mut all = remarks::of(s);
    // 换成预览图的，图本身缺什么不用再说。
    if all.is_empty() || s.info().format != Format::Eps {
        all.extend(lacking(s));
    }
    all
}

fn lacking(s: &dyn Session) -> Vec<String> {
    if let Some(m) = s.mesh() {
        let told = partial::of_notes(&m.mesh.notes);
        let mut lost: Vec<&str> = m
            .mesh
            .images
            .iter()
            .filter_map(|i| match i {
                ImageData::Missing { name, .. } => name.rsplit(['/', '\\']).next(),
                ImageData::Bytes { .. } => None,
            })
            .filter(|n| !n.is_empty())
            .collect();
        lost.sort_unstable();
        lost.dedup();
        let lost = some(lost).map(|l| tf!("缺少贴图：{files}", files = l));
        let bare = facts::no_surface(s);
        return told.into_iter().chain(lost).chain(bare).collect();
    }
    let Some(d) = s.drawing() else {
        let page = s.as_any().and_then(|a| a.downcast_ref());
        let torn = page.map_or_else(|| office::torn(s), page::PageSession::torn);
        if !torn.is_empty() {
            return torn;
        }
        return partial::of_coding(s)
            .into_iter()
            .chain(dolby(s))
            .chain(slices::missing(s))
            .chain(facts::no_surface(s))
            .chain(left_out(s))
            .chain(unshown(s))
            .collect();
    };
    let warnings = &d.prepared.scene.warnings;
    let (objects, others): (Vec<_>, Vec<_>) = warnings
        .iter()
        .cloned()
        .partition(|w| w.ends_with(NOT_DRAWN));
    let mut kinds: Vec<&str> = objects
        .iter()
        .filter_map(|w| w.strip_suffix(NOT_DRAWN))
        .map(entity)
        .collect();
    let mut seen = HashSet::new();
    kinds.retain(|k| seen.insert(*k));
    let lost = some(kinds);
    // `external reference 名字 is not loaded`
    let outside = |w: &str| {
        let name = w.strip_prefix("external reference ")?;
        Some(name.strip_suffix(" is not loaded")?.to_owned())
    };
    let (names, others): (Vec<_>, Vec<_>) = others.into_iter().partition(|w| outside(w).is_some());
    let names: Vec<String> = names.iter().filter_map(|w| outside(w)).collect();
    let names = some(names.iter().map(String::as_str).collect());
    let fonts = d.prepared.missing_fonts.iter().map(|f| f.file.as_str());
    let fonts = some(
        fonts
            .filter(|f| f.to_ascii_lowercase().ends_with(".shx"))
            .collect(),
    );
    lost.map(|l| tf!("未显示：{kinds}", kinds = l))
        .into_iter()
        .chain(names.map(|n| tf!("未加载外部参照：{files}", files = n)))
        .chain(partial::of_drawing(&others))
        .chain((s.spectrum().into_iter()).flat_map(|p| partial::of_spectrum(&p.warnings)))
        .chain(fonts.map(|f| tf!("缺少字体：{fonts}", fonts = f)))
        .collect()
}

/// 图纸里的对象叫什么；太少见的照原名。
fn entity(name: &str) -> &str {
    match name {
        "3DSOLID" | "BODY" => t!("三维实体"),
        "REGION" => t!("面域"),
        n if n.ends_with("SURFACE") => t!("曲面"),
        "MESH" => t!("网格"),
        "OLE2FRAME" | "OLEFRAME" => t!("嵌入对象"),
        "ACAD_PROXY_ENTITY" => t!("第三方对象"),
        "IMAGE" => t!("外部图片"),
        "WIPEOUT" => t!("遮罩"),
        "PDFUNDERLAY" | "DWFUNDERLAY" | "DGNUNDERLAY" => t!("参考底图"),
        "ACAD_TABLE" => t!("未显示的内容", "表格"),
        "RTEXT" | "ARCALIGNEDTEXT" => t!("特殊文字"),
        "POINTCLOUD" | "POINTCLOUDEX" => t!("未显示的内容", "点云"),
        "DIMENSION" => t!("尺寸标注"),
        "MLINE" => t!("多线"),
        "SHAREDCELL" => t!("共享单元"),
        "POINTSTRING" => t!("点串"),
        "TAG" => t!("未显示的内容", "标签"),
        "RASTER" => t!("光栅图像"),
        "DAMAGED" => t!("已损坏的图元"),
        n => n,
    }
}

/// 一页一页翻的。图标的几个尺寸、照片的图层、贴图的各级不算，它们是同一幅画。
pub fn is_paged(s: &dyn Session) -> bool {
    s.page_count() > 1
        && !matches!(
            s.info().format,
            Format::Ico
                | Format::Icns
                | Format::Psd
                | Format::Psp
                | Format::Xcf
                | Format::Ora
                | Format::Kra
                | Format::Avif
                | Format::Heic
                | Format::Jpeg
                | Format::Exr
                | Format::Dds
                | Format::Ktx
                | Format::Ktx2
                | Format::Pvr
                | Format::Vtf
                | Format::Blp
                | Format::Astc
                | Format::Basis
        )
}

/// 纸有多大，点；不是纸的返回 `None`。
pub fn paper(s: &dyn Session) -> Option<(f32, f32)> {
    // 电子书这类按 288 dpi 画。
    const DPI: f32 = 288.0;
    s.page_points().or_else(|| {
        let i = s.info();
        matches!(
            i.format,
            Format::Epub
                | Format::Mobi
                | Format::Fb2
                | Format::Markdown
                | Format::Rtf
                | Format::Notebook
        )
        .then(|| (i.width as f32 * 72.0 / DPI, i.height as f32 * 72.0 / DPI))
    })
}

/// 像素不是方的时，高度要乘多少。
pub fn stretch(s: &dyn Session) -> f32 {
    let shape = f64::from(s.pixel_shape());
    // 转了直角显示的，宽和高已经对调。
    let shape = match s.info().orientation.swaps_axes() {
        true => 1.0 / shape,
        false => shape,
    };
    let k = s
        .medical()
        .and_then(|m| m.pixel_spacing)
        .map_or(shape, |(row, column)| row / column);
    if k.is_finite() && k > 0.05 && k < 20.0 {
        k as f32
    } else {
        1.0
    }
}

/// 仿真结果按电压、电流分页时，一页叫什么；信号自己的名字照原样。
fn quantity(name: &str) -> String {
    match name {
        "Voltage" | "Current" => spectra::axis(name),
        _ => name.to_owned(),
    }
}

/// 页的名字，写在页码旁边；没有名字、只有页码的返回 `None`。
pub fn page_name(l: &PageLabel) -> Option<String> {
    let named = |s: &Arc<str>| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
    match l {
        PageLabel::Sheet { name, model } => {
            named(name).map(|n| match n.as_str() {
                "Model" | "model" if *model => t!("模型空间").into(),
                // KiCad 的顶层原理图没有名字。
                "/" => t!("图纸", "主图").into(),
                n => circuit::page(n).unwrap_or(n).to_owned(),
            })
        }
        PageLabel::Generated(g) => Some(made(g)),
        PageLabel::BoardStep { step, view } => {
            Some(ariadne_lang::row(&[step.to_string(), made(view)], " · "))
        }
        PageLabel::Slide(s) => Some(match s {
            SlideImage::Main => t!("玻片", "切片").into(),
            SlideImage::Label => t!("玻片", "标签").into(),
            SlideImage::Macro => t!("全玻片图像").into(),
            SlideImage::Thumbnail => t!("缩略图").into(),
            SlideImage::Other(n) => n.to_string(),
        }),
        PageLabel::Thermal { visible } => Some(
            if *visible {
                t!("可见光照片")
            } else {
                t!("热像")
            }
            .into(),
        ),
        PageLabel::Stereo { right } => Some(if *right { t!("右眼") } else { t!("左眼") }.into()),
        // 仿真结果和网络参数：一页幅度、一页相位。
        PageLabel::Map { name } if let Some(n) = name.strip_suffix(" (phase)") => {
            Some(tf!("{name}（相位）", name = quantity(n)))
        }
        PageLabel::Map { name } if matches!(&**name, "Voltage" | "Current") => Some(quantity(name)),
        PageLabel::Map { name } if &**name == "All" => Some(t!("全部曲线").into()),
        PageLabel::Object { name, .. } | PageLabel::Map { name } | PageLabel::Face { name } => {
            named(name)
        }
        PageLabel::Chapter { title } => named(title),
        _ => None,
    }
}

/// 文件里没有名字、Specular 自己起的名字。
pub fn made(g: &Generated) -> String {
    match *g {
        Generated::Pen(n) => tf!("笔 {n}", n),
        Generated::Page(n) => tf!("第 {n} 页", n),
        Generated::Layer(n) => tf!("图层 {n}", n),
        Generated::Map => t!("地图").into(),
        Generated::BoardLayers => t!("图层叠加").into(),
        Generated::BoardTop => t!("正面").into(),
        Generated::BoardBottom => t!("背面").into(),
        Generated::ChartFrame => t!("边框").into(),
        Generated::Trace(n) => tf!("曲线 {n}", n),
        Generated::Contours { negative } => if negative {
            t!("负等高线")
        } else {
            t!("正等高线")
        }
        .into(),
        Generated::Model3d => t!("三维模型").into(),
    }
}

/// 自己写的原因前面的记号，[`why`] 照原样给用户看，不当成解码器的英文去认。
const OWN: char = '\u{1}';

/// 打不开的原因，已经是给用户看的话。
pub(crate) fn told(why: impl std::fmt::Display) -> DecodeError {
    DecodeError::Unsupported(format!("{OWN}{why}"))
}

/// 失败的原因，和它该怎么说。
enum Why {
    /// 接在“无法打开：”后面。
    Open(String),
    /// 接在“无法播放：”后面。
    Play(String),
    /// 自己就是一整句。
    Whole(String),
}

/// 给用户看的失败原因。
pub fn explain(e: &DecodeError) -> String {
    whole(why(e))
}

/// 解码器说的“不支持什么”换成给用户看的话；太专门的说法照原样。
pub fn reason(what: &str) -> String {
    whole(unsupported(what))
}

fn whole(w: Why) -> String {
    match w {
        Why::Open(why) => tf!("无法打开：{why}", why),
        Why::Play(why) => tf!("无法播放：{why}", why),
        Why::Whole(s) => s,
    }
}

/// 同 [`explain`]，只有原因，用来接在别的话后面。
pub fn cause(e: &DecodeError) -> String {
    let (Why::Open(s) | Why::Play(s) | Why::Whole(s)) = why(e);
    s
}

fn why(e: &DecodeError) -> Why {
    use Why::{Open, Whole};
    match e {
        _ if keys::is_locked(e) => Open(t!("文件受密码保护").into()),
        DecodeError::UnsupportedFormat => Open(t!("不支持此文件格式").into()),
        DecodeError::Unsupported(what) => unsupported(what),
        DecodeError::Truncated(_) => Open(t!("文件不完整").into()),
        DecodeError::Malformed(_) => Open(t!("文件已损坏，或内容与扩展名不符").into()),
        DecodeError::NotOneOf { ext, formats } => Open(tf!(
            "扩展名为 .{ext}，但内容不属于已知格式（{formats}）",
            ext,
            formats = ariadne_lang::list(formats)
        )),
        DecodeError::Ambiguous(a) => {
            let list: Vec<&str> = a.candidates.iter().map(|c| c.format.name()).collect();
            Whole(tf!(
                "无法确定此 .{ext} 文件的格式，可能是：{formats}",
                ext = a.ext,
                formats = ariadne_lang::list(&list)
            ))
        }
        DecodeError::TooLarge => Open(t!("图像尺寸过大").into()),
        DecodeError::NeedsMemory(m) => {
            let gb = |n: u64| {
                let n = format!("{:.1}", n as f64 / f64::from(1 << 30));
                let unit = ariadne_lang::unit("GB");
                format!("{} {unit}", ariadne_lang::decimal(n))
            };
            Open(tf!(
                "内存不足，需要 {needed}，当前可用 {free}",
                needed = gb(m.needed),
                free = gb(m.free)
            ))
        }
        DecodeError::NeedsDecoder(id) => Open(tf!(
            "需要安装 {company} 的免费解码器 {decoder}",
            company = id.vendor(),
            decoder = id.decoder_name()
        )),
        DecodeError::Cancelled => Whole(t!("已取消").into()),
        DecodeError::Io(e) => Whole(match e.kind() {
            std::io::ErrorKind::NotFound => t!("找不到此文件").into(),
            _ if e.kind() == std::io::ErrorKind::PermissionDenied || in_use(e) => {
                t!("无法读取文件：没有访问权限，或文件正被其他程序占用").into()
            }
            _ => t!("无法读取文件：磁盘或网络错误").into(),
        }),
        DecodeError::Internal(_) => Open(t!("Ariadne 内部错误").into()),
    }
}

/// 别的程序占着文件不让读。标准库没有把 Windows 的这两个错误单独归类。
pub fn in_use(e: &std::io::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    cfg!(windows) && matches!(e.raw_os_error(), Some(SHARING_VIOLATION | LOCK_VIOLATION))
}

fn unsupported(what: &str) -> Why {
    use Why::{Open, Play, Whole};
    let what = what.strip_prefix("unsupported: ").unwrap_or(what);
    if let Some(own) = what.strip_prefix(OWN) {
        return Open(own.to_owned());
    }
    let low = what.to_ascii_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    if has(&["not an epub"]) {
        Open(t!("文件已损坏，或内容与扩展名不符").into())
    } else if has(&["encrypted for certificates"]) {
        Open(
            t!("文件使用证书加密，Windows 证书存储中没有对应的证书，或其私钥需要输入 PIN 才能使用")
                .into(),
        )
    } else if has(&["encrypted", "copy-protected", "drm"]) {
        Open(t!("文件受版权保护").into())
    } else if has(&["ffmpeg process cannot"]) {
        Play(t!("无法启动 FFmpeg 解码进程，可能被安全软件阻止").into())
    } else if has(&["ffmpeg process"]) {
        Play(t!("FFmpeg 解码进程意外停止，文件可能已损坏").into())
    } else if has(&["no video or sound"]) {
        Play(t!("文件不包含视频或音频").into())
    } else if has(&["no hardware video decoder"]) {
        Play(t!("当前显卡不支持解码此视频").into())
    } else if what == "unknown video" {
        Play(t!("不支持此视频编码").into())
    } else if let Some(codec) = what.strip_suffix(" video") {
        Play(tf!("不支持 {codec} 视频编码", codec))
    } else if let Some(name) = what.strip_suffix(" compression") {
        Open(tf!("不支持 {name} 压缩方式", name))
    } else if has(&["is missing", " beside "]) {
        match what.split([' ', '"', '“', '”']).find(|w| is_file_name(w)) {
            Some(file) => Open(tf!("缺少配套文件 {file}", file)),
            None => Open(t!("缺少配套的数据文件").into()),
        }
    } else if has(&["without triangles"]) {
        Open(t!("模型不包含可显示的面，可能仅有灯光、骨架或外部引用").into())
    } else if low.starts_with("every object in this") {
        Open(t!("文件中的对象均已设为隐藏").into())
    } else if has(&["headerless volume"]) {
        Open(t!("原始数据缺少描述尺寸和类型的头文件").into())
    } else if has(&["no geometry column"]) {
        Open(t!("数据表不包含地图图形").into())
    } else if has(&["python objects"]) {
        Open(t!("文件存储的是 Python 对象，需要 Python 环境才能读取").into())
    } else if has(&["no published", "no public"]) {
        Open(t!("厂商未公开此版本的格式").into())
    } else if has(&["on its own", "open the document itself"]) {
        Open(t!("此文件仅为文档的一部分，请打开主文件").into())
    } else if has(&["correction file"]) {
        Open(t!("此文件为无损补充数据，请打开同名的 .wv 文件").into())
    } else if has(&["on a server", "remote "]) {
        Open(t!("内容位于网络，Ariadne 不访问网络").into())
    } else if has(&["scanner data", "sinogram"]) {
        Open(t!("扫描仪原始数据尚未重建为图像").into())
    } else if low.starts_with("no ")
        || has(&[
            "holds no ",
            "has no ",
            "without a",
            "without points",
            "without frames",
            "there is no ",
            "holds binary data",
            "model is empty",
        ])
    {
        Open(t!("文件不包含可显示的内容").into())
    } else {
        let reason = kind_of(&low);
        Whole(tf!("{reason}（技术信息：{what}）", reason, what))
    }
}

/// 解码器的话太专门，没有一句句换成给用户看的：先说是哪一类，原话放在后面。
fn kind_of(low: &str) -> &'static str {
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    if has(&["version", " release", "newer", "older"]) {
        t!("不支持此文件所用的格式版本")
    } else if has(&[
        "files over",
        "more than",
        "too many",
        "larger than",
        "too large",
        "too big",
        "too long",
    ]) {
        t!("文件内容超出可以处理的范围")
    } else if has(&[
        "external",
        "another file",
        "several files",
        "separate files",
    ]) {
        t!("文件的部分数据保存在其他文件中，无法读取")
    } else if has(&[" channel", "channels"]) {
        t!("不支持此文件的通道数量或排列方式")
    } else if has(&[
        "compress", "codec", "packed", "packing", "encoding", "coding",
    ]) {
        t!("不支持此文件的压缩或编码方式")
    } else if has(&["colour", "color", "palette"]) {
        t!("不支持此文件的色彩模式")
    } else if has(&[
        "-bit",
        "bits per",
        "bit depth",
        " bits",
        "data type",
        "sample",
        "pixel type",
        "pixel format",
    ]) {
        t!("不支持此文件的数据类型或位深")
    } else {
        t!("文件使用了暂不支持的格式特性")
    }
}

/// 像 `a.dat` 这样的词。
fn is_file_name(w: &str) -> bool {
    w.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && (1..=5).contains(&ext.len())
            && ext.bytes().all(|c| c.is_ascii_alphanumeric())
            && !ext.bytes().all(|c| c.is_ascii_digit())
    })
}

/// 文字内容，自动认编码（国内的老文件多半是 GBK）；不是文字的返回 `None`。
pub fn text_of(bytes: Vec<u8>) -> Option<String> {
    Some(
        plain::text_file(Arc::new(bytes), false)
            .ok()?
            .head_text(usize::MAX),
    )
}

/// 是不是认识的代码文件（换文件时要不要停下来）。
pub fn is_code(path: &Path) -> bool {
    code::known(path)
}

pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use specular_core::CancelToken;
    use specular_decode::DecodeRequest;

    use super::*;

    fn refused(name: &str, b: &[u8]) -> String {
        match open(Arc::new(Source::from_vec(name, b.to_vec()))) {
            Ok(_) => panic!("{name} 不该打开"),
            Err(e) => explain(&e),
        }
    }

    /// 伸到画面外几十亿像素的图形：画面里的照样画，不出错。
    #[test]
    fn drawings_that_reach_very_far() {
        let ends = ["-4294967295", "4294967295", "-99999999999", "1e20", "-3e38"];
        for (x, y) in ends.iter().flat_map(|x| ends.iter().map(move |y| (x, y))) {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='181' height='181'>\
                 <g fill='none' stroke='blue' stroke-linecap='round' stroke-linejoin='round'>\
                 <path d='M146 70L{x} 90L20 150M9 9Q{x} {y} 50 50M9 99L99 {y}' stroke-width='3'/>\
                 <path d='M146 70L{x} 90L20 150M99 99C1 {y} {x} 5 150 50' stroke-width='.4'/>\
                 </g><rect width='9' height='9' fill='red'/></svg>"
            );
            let s = open(Arc::new(Source::from_vec("a.svg", svg.into_bytes()))).unwrap();
            let r = s
                .decode(&DecodeRequest::full(1), &CancelToken::new())
                .unwrap();
            let p = pixels::to_rgba(r, s.info().orientation).unwrap();
            assert_eq!(&p.data[..3], [255, 0, 0], "{x} {y}");
        }
    }

    /// 伸到极远处的曲线和虚线不能把内存占满，也不能一直画不完。
    #[test]
    fn curves_and_dashes_that_reach_very_far() {
        let drawn = |name: &str, b: Vec<u8>| {
            let s = open(Arc::new(Source::from_vec(name, b))).unwrap();
            let r = s
                .decode(&DecodeRequest::full(1), &CancelToken::new())
                .unwrap();
            pixels::to_rgba(r, s.info().orientation).unwrap()
        };
        for far in [
            "10000000000",
            "100000000000000000000",
            "1000000000000000000000000000000",
        ] {
            let draw = format!(
                "[3] 0 d 10 10 m {far} 100 l S 10 10 m {far} 50 {far} 90 100 190 c S \
                 [] 0 d 10 10 m {far} 50 -{far} 90 100 190 c S 1 0 0 rg 0 0 20 20 re f"
            );
            let mut b = b"%PDF-1.4\n".to_vec();
            let parts = [
                "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
                "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R>>".into(),
                format!("<</Length {}>>stream\n{draw}\nendstream", draw.len()),
            ];
            let mut places = String::from("xref\n0 5\n0000000000 65535 f \n");
            for (i, p) in parts.iter().enumerate() {
                places.push_str(&format!("{:010} 00000 n \n", b.len()));
                b.extend(format!("{} 0 obj\n{p}\nendobj\n", i + 1).bytes());
            }
            let at = b.len();
            b.extend(places.bytes());
            b.extend(format!("trailer<</Size 5/Root 1 0 R>>\nstartxref\n{at}\n%%EOF").bytes());
            let p = drawn("a.pdf", b);
            let at = (p.h as usize - 9) * p.w as usize * 4 + 36;
            assert_eq!(&p.data[at..at + 3], [255, 0, 0], "{far}");

            let shape = |x: &str| {
                format!(
                    r#"{{"ty":"sh","ks":{{"a":0,"k":{{"i":[[0,0],[0,-{x}],[0,0]],"o":[[0,0],[0,0],[0,0]],"v":[[0,0],[150,0],[0,150]],"c":true}}}}}}"#
                )
            };
            let anim = format!(
                r#"{{"v":"5.5.0","fr":30,"ip":0,"op":10,"w":200,"h":200,"layers":[{{"ty":4,"ip":0,"op":10,"st":0,
"ks":{{"p":{{"a":1,"k":[{{"t":0,"s":[0,0],"e":[{far},9],"to":[50,0],"ti":[0,50],"i":{{"x":0.8,"y":0.8}},"o":{{"x":0.2,"y":0.2}}}},{{"t":9}}]}}}},
"shapes":[{},{},{{"ty":"mm","mm":2}},{{"ty":"fl","c":{{"a":0,"k":[1,0,0,1]}},"o":{{"a":0,"k":100}}}}]}}]}}"#,
                shape("0"),
                shape(far)
            );
            let p = drawn("a.json", anim.into_bytes());
            let at = (p.w as usize * 9 + 9) * 4;
            assert_eq!(&p.data[at..at + 3], [255, 0, 0], "{far}");
        }
    }

    /// 坏了的图片马上说坏了；只是开头像、其实是别的，还要给别的读法试。
    #[test]
    fn pictures_we_know_are_ours() {
        let still = |b: &[u8]| is_still(&Source::from_vec("x", b.to_vec()));
        assert!(still(b"\x89PNG\r\n\x1a\n") && still(b"\xFF\xD8\xFF\xE0"));
        assert!(still(b"RIFF\x10\0\0\0WEBPVP8 ") && !still(b"RIFF\x10\0\0\0WAVEfmt "));
        assert!(still(b"\0\0\0\x18ftypheic") && !still(b"\0\0\0\x18ftypisom"));
        let mut bmp = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
        assert!(still(&bmp));
        bmp[14] = 0x99;
        assert!(!still(&bmp) && !still(b"BMW 3 series\nprice list"));
    }

    /// 只有扩展名像的，按内容来。
    #[test]
    fn names_are_not_all() {
        let code = |name: &str, b: &[u8]| {
            let s = open(Arc::new(Source::from_vec(name, b.to_vec()))).unwrap();
            shape(&*s) == Shape::Text
        };
        assert!(code("a.xml", b"<svg><rect id=\"1\"/></svg>\n"));
        let own = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>";
        assert!(!code("a.xml", own));
        // 翻译用的模板，不是演示文稿的模板。
        let own = b"# x\nmsgid \"\"\nmsgstr \"\"\n\nmsgid \"Open\"\nmsgstr \"\"\n";
        let own = open(Arc::new(Source::from_vec("a.pot", own.to_vec()))).unwrap();
        assert!(shape(&*own) == Shape::Table);
    }

    /// 做不到的要说清楚缺什么，不能拿别的东西顶替。
    #[test]
    fn refusals_name_what_is_missing() {
        assert!(refused("a.eps", b"%!PS-Adobe-3.0 EPSF-3.0\nfoo\n").starts_with("无法打开"));
        assert!(explain(&DecodeError::Unsupported("encrypted MXF".into())).contains("版权保护"));
        assert!(!explain(&DecodeError::TooLarge).is_ascii());
        assert_eq!(
            reason("this is not an EPUB book"),
            "无法打开：文件已损坏，或内容与扩展名不符"
        );
        assert!(reason("Kindle KFX books can't be opened").contains("KFX"));
        // 说得清楚的，不带英文原话。
        for what in [
            "this Rhino model is empty",
            "every object in this Rhino model is hidden",
            "a model without triangles",
        ] {
            assert!(!reason(what).contains("技术信息"), "{what}");
        }
        assert_eq!(
            reason("DjVu document part \"shared_anno.iff\" is missing"),
            "无法打开：缺少配套文件 shared_anno.iff"
        );
        assert!(reason("no image dataset in the HDF5 file").contains("不包含可显示"));
        assert!(!reason("PAR/REC version 3: only versions 4 to 4.2 are read").contains("不包含"));
        let old = reason("PAR/REC version 3: only versions 4 to 4.2 are read");
        assert!(old.starts_with("不支持此文件所用的格式版本（技术信息：PAR/REC"));
        assert!(reason("12-bit samples").starts_with("不支持此文件的数据类型或位深"));
        assert!(reason("G4 masks").starts_with("文件使用了暂不支持的格式特性"));
        // 自己写的整句不再套一层。
        assert_eq!(reason(&told("表格为空").to_string()), "无法打开：表格为空");
        let gone = "the FFmpeg process cannot be started: access is denied";
        assert!(reason(gone).starts_with("无法播放：无法启动 FFmpeg"));
        let gone = "the FFmpeg process keeps failing: the pipe is closed";
        assert!(reason(gone).starts_with("无法播放：FFmpeg 解码进程意外停止"));
    }

    /// 老字体外面的包装：解开以后还是同一个字体。
    #[test]
    fn wrapped_fonts_open() {
        let font = specular_font::open(
            &specular_font::type1_fixture::tiny_font(true),
            specular_font::Limits::default(),
        )
        .unwrap()
        .faces[0]
            .sfnt()
            .to_vec();
        let mut eot = vec![0u8; 82];
        eot[..4].copy_from_slice(&(82 + font.len() as u32).to_le_bytes());
        eot[4..8].copy_from_slice(&(font.len() as u32).to_le_bytes());
        eot[12..16].copy_from_slice(&0x1000_0000u32.to_le_bytes());
        eot[34..36].copy_from_slice(b"LP");
        eot.extend(font.iter().map(|c| c ^ 0x50));

        let long = |v: usize| (v as u32).to_be_bytes();
        let mut mac = [
            long(16),
            long(20 + font.len()),
            long(4 + font.len()),
            long(50),
        ]
        .concat();
        mac.extend(long(font.len()));
        mac.extend(&font);
        mac.extend([0; 24]);
        // 类型表紧跟在这两个数后面；只有一种类型、一个资源。
        mac.extend([0, 28, 0, 50, 0, 0]);
        mac.extend(b"sfnt\0\0\0\x0A");
        mac.extend([0, 128, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0]);

        for (name, b) in [("a.eot", eot), ("a.dfont", mac)] {
            let s = open(Arc::new(Source::from_vec(name, b)));
            assert_eq!(shape(&*s.unwrap()), Shape::Font, "{name}");
        }
    }

    #[test]
    fn game_sounds_that_need_a_key_are_known() {
        let hca = |kind: u8, mask: u8| {
            let mut b = b"HCA\0\x02\0\0\x60fmt\0\x01\0\xAC\x44\0\0\0\x10\0\0\0\0ciph\0".to_vec();
            b.push(kind);
            b.resize(0x60, 0);
            for at in [0, 8, 24] {
                b[at..at + 3].iter_mut().for_each(|c| *c |= mask);
            }
            b
        };
        assert!(needs_key(&hca(56, 0)) && needs_key(&hca(56, 0x80)));
        assert!(!needs_key(&hca(1, 0x80)) && !needs_key(b"HCA\0"));
        let adx = |flags: u8| {
            let mut b = vec![
                0x80, 0, 0, 0x24, 3, 18, 4, 2, 0, 0, 0xAC, 0x44, 0, 0, 0, 0, 1, 0xF4, 4,
            ];
            b.push(flags);
            b.resize(0x22, 0);
            b.extend(b"(c)CRI");
            b.resize(64, 0);
            b
        };
        assert!(needs_key(&adx(8)) && !needs_key(&adx(0)));
    }

    #[test]
    fn odd_text_still_opens() {
        assert!(
            open(Arc::new(Source::from_vec(
                "a.unknown",
                b"hello\nworld\n".to_vec()
            )))
            .is_ok()
        );
    }
}
