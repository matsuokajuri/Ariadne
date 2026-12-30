//! 信息面板里的字：文件本身、里面写着的作者和日期、这一类内容特有的数。
//!
//! 照片的拍摄信息和说明文字用 Specular 现成的报告，别的格式直接从会话里取。

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use ariadne_lang::grouped;
use specular_core::Source;
use specular_decode::{DocumentProperties, Session};
use specular_metadata::{
    FileFacts, HeaderFacts, Localizer, MedicalFacts, MetadataInput, MetadataReport, TagFacts,
    langid, strip_isolates,
};

/// 一组：标题和里面的每一条。
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub title: String,
    pub rows: Vec<(String, String)>,
}

/// 打开时就数好了的：换成 SVG 这样的内容以后，从会话里看不出来。
static OWN: Mutex<Vec<(Weak<Source>, Facts)>> = Mutex::new(Vec::new());

/// 记下 `source` 的一组。
pub(crate) fn put(source: &Arc<Source>, own: Facts) {
    let mut all = OWN.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(w, _)| w.strong_count() > 0);
    all.push((Arc::downgrade(source), own));
}

fn own(s: &dyn Session, out: &mut Vec<Facts>) {
    let at = Arc::as_ptr(s.source());
    let all = OWN.lock().unwrap_or_else(PoisonError::into_inner);
    let found = all.iter().filter(|(w, _)| w.as_ptr() == at);
    out.extend(found.map(|(_, f)| f.clone()));
}

/// 再长的一条也只显示这么多字。
const LONG: usize = 600;

/// 建一次要读整本词典，换了语言才重建；它不能同时在几个线程里用。
static WORDS: Mutex<Option<(&str, Localizer)>> = Mutex::new(None);

/// 界面语言的词典。
fn with_words<T>(f: impl FnOnce(&Localizer) -> T) -> T {
    let tag = ariadne_lang::current().tag;
    let mut kept = WORDS.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.as_ref().is_none_or(|(t, _)| *t != tag) {
        *kept = None;
    }
    let (_, words) = kept.get_or_insert_with(|| {
        (
            tag,
            Localizer::with_ascii_digits(tag.parse().unwrap_or(langid!("en"))),
        )
    });
    f(words)
}

/// 一组还没写完的。空的那几条不写。
struct Group(Facts);

impl Group {
    fn new(title: &str) -> Group {
        Group(Facts {
            title: title.into(),
            rows: Vec::new(),
        })
    }

    fn add(&mut self, label: &str, value: impl Into<String>) {
        let v = value.into();
        let v = v.trim();
        if !v.is_empty() {
            self.0.rows.push((label.into(), short(v)));
        }
    }

    fn maybe(&mut self, label: &str, value: Option<impl Into<String>>) {
        if let Some(v) = value {
            self.add(label, v);
        }
    }

    fn done(self, out: &mut Vec<Facts>) {
        if !self.0.rows.is_empty() {
            out.push(self.0);
        }
    }
}

fn short(s: &str) -> String {
    match s.char_indices().nth(LONG) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

/// `path` 是用户打开的那个文件；会话里的有时是换过样子的临时文件。
pub fn facts(path: &Path, s: &dyn Session) -> Vec<Facts> {
    let mut out = Vec::new();
    let r = report(path, s);
    file(path, &r, &size(path, s), &mut out);
    written(s, &mut out);
    own(s, &mut out);
    office(path, s, &mut out);
    book(s, &mut out);
    font(s, &mut out);
    video(s, &mut out);
    solid(s, &mut out);
    brain(s, &mut out);
    drawing(s, &mut out);
    map(s, &mut out);
    science(s, &mut out);
    range(s, &mut out);
    out.extend(r.summary.iter().filter(|g| g.key != "file").map(|g| {
        Facts {
            title: strip_isolates(&g.title),
            rows: g
                .items
                .iter()
                .map(|i| {
                    let v = strip_isolates(&i.value);
                    let more = i.detail.as_deref().map(strip_isolates).unwrap_or_default();
                    let v = if more.is_empty() {
                        v
                    } else {
                        format!("{v}\n{more}")
                    };
                    (strip_isolates(&i.label), short(&v))
                })
                .collect(),
        }
    }));
    for g in &r.all_fields {
        let rows: Vec<_> = g
            .fields
            .iter()
            .filter(|f| !f.empty)
            .map(|f| (f.tag.clone(), short(&strip_isolates(&f.display))))
            .collect();
        if !rows.is_empty() {
            out.push(Facts {
                title: strip_isolates(&g.title),
                rows,
            });
        }
    }
    if r.gps.as_ref().is_some_and(|g| g.place.is_some())
        && let place = with_words(|w| strip_isolates(&w.text("group-location")))
        && let Some(g) = out.iter_mut().find(|g| g.title == place)
    {
        // 地名库要求注明出处。
        g.rows
            .push((t!("地名来自").into(), "GeoNames（CC BY 4.0）".into()));
    }
    out.retain(|g| !g.rows.is_empty());
    out
}

fn report(path: &Path, s: &dyn Session) -> MetadataReport {
    let info = s.info();
    let source = s.source();
    let disk = std::fs::metadata(path).ok();
    let mut file = FileFacts {
        path: Some(path.to_path_buf()),
        file_size: disk.as_ref().map(|m| m.len()).or(Some(source.len() as u64)),
        modified: disk.and_then(|m| m.modified().ok()),
        drawn: info.format.is_drawn() || s.page_points().is_some() || s.video().is_some(),
        ..FileFacts::default()
    };
    if !file.drawn {
        let own = crate::optics::name(path).unwrap_or(info.format.name());
        file.format_name = Some(own.to_owned());
        (file.width, file.height) = (Some(info.width), Some(info.height));
        file.bit_depth = Some(info.bit_depth);
        file.progressive = info.progressive.then_some(true);
        file.colour_model = s.colour_model().map(str::to_owned);
        file.chroma_subsampling = s.chroma_subsampling().map(str::to_owned);
        file.alpha = s.alpha().map(|a| a.key().to_owned());
    }
    let header = s.header().map(|h| HeaderFacts {
        format: info.format.name().to_owned(),
        summary: h.summary.clone(),
        fields: h.fields.clone(),
    });
    let medical = s.medical().map(|m| MedicalFacts {
        modality: m.modality.clone(),
        body_part: m.body_part.clone(),
        study_description: m.study_description.clone(),
        series_description: m.series_description.clone(),
        slice_thickness: m.slice_thickness,
        pixel_spacing: m.pixel_spacing,
        imager_pixel_spacing: m.imager_pixel_spacing,
        frames: Some(m.frames),
        lossy: m.lossy,
        ..MedicalFacts::default()
    });
    let read = |input: &MetadataInput| {
        with_words(|words| {
            let mut r = specular_metadata::read(input, words);
            specular_metadata::attach_place(&mut r, words);
            r
        })
    };
    let bytes = source.bytes();
    // DICOM 的开头随便写什么都行，不当照片认。
    if medical.is_none()
        && !file.drawn
        && let Ok(j) = specular_metadata::jpeg::scan(bytes)
    {
        return read(&j.input(file));
    }
    let picture = !file.drawn && medical.is_none();
    let exif = picture
        .then(|| {
            specular_decode::exif_tiff(bytes)
                .or_else(|| s.embedded_exif().map(Into::into))
                .or_else(|| s.camera()?.exif_tiff().map(Into::into))
        })
        .flatten();
    let within = specular_decode::embedded_metadata(if picture { bytes } else { &[] });
    let own = within.xmp.is_none().then(|| s.embedded_xmp()).flatten();
    let movie = s.video().filter(|v| v.sound.is_none());
    let tags = picture
        .then(|| specular_decode::text_tags(bytes))
        .into_iter()
        .flatten()
        .chain(movie.and_then(|v| v.tags.clone()))
        .map(|t| TagFacts {
            kind: t.kind.to_owned(),
            props: t
                .props
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
            fields: t.fields,
        })
        .collect();
    read(&MetadataInput {
        exif_tiff: exif.as_deref(),
        xmp: within
            .xmp
            .as_deref()
            .or(own.as_deref())
            .or_else(|| movie.and_then(|v| v.xmp.as_deref())),
        icc: within
            .icc
            .as_deref()
            .or_else(|| s.embedded_icc().filter(|_| picture)),
        iptc: within.iptc.as_deref(),
        file,
        medical,
        header,
        tags,
        ..MetadataInput::default()
    })
}

fn file(path: &Path, r: &MetadataReport, size: &str, out: &mut Vec<Facts>) {
    let mut g = Group::new(t!("文件"));
    let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned());
    g.maybe(t!("名称"), name(path.file_name()));
    g.maybe(t!("文件夹"), name(path.parent().map(|p| p.as_os_str())));
    for i in r.summary.iter().filter(|g| g.key == "file") {
        for i in &i.items {
            // 名字和文件夹上面已经写了。
            if !matches!(i.key, "name" | "folder" | "path") {
                // 大小按资源管理器的算法写，和标题栏里的一样。
                let value = match i.key {
                    "size" => size.to_owned(),
                    _ => strip_isolates(&i.value),
                };
                g.add(&strip_isolates(&i.label), value);
            }
        }
    }
    g.done(out);
}

/// 文字按什么编码读的，接在文件的后面。
fn written(s: &dyn Session, out: &mut [Facts]) {
    let Some(c) = crate::coding(s).filter(|c| !c.name.is_empty()) else {
        return;
    };
    let name = match c.picked {
        Some(_) => ariadne_lang::aside(&c.name, t!("手动指定")),
        None => c.name,
    };
    if let Some(g) = out.first_mut() {
        g.rows.push((t!("文字编码").into(), name));
    }
}

/// 文件有多大。网页这样先换个样子再显示的，说的也是原来的文件。
pub fn size(path: &Path, s: &dyn Session) -> String {
    let own = s.source().len() as u64;
    // 从影碟的目录文件打开的，说的是影片。
    let index = |m: &std::fs::Metadata| {
        m.len() < own && s.source().bytes().starts_with(specular_decode::DISC_MAGIC)
    };
    let disk = std::fs::metadata(path).ok();
    let disk = disk.filter(|m| m.is_file() && !index(m));
    bytes(disk.map_or(own, |m| m.len()))
}

/// 三位有效数字。
pub fn bytes(n: u64) -> String {
    let mut v = n as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1000.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    let digits = match v {
        _ if unit == "B" => 0,
        v if v < 9.995 => 2,
        v if v < 99.95 => 1,
        _ => 0,
    };
    let unit = ariadne_lang::unit(unit);
    ariadne_lang::decimal(format!("{v:.digits$} {unit}"))
}

/// 文档的属性。排过版的会话里没有，回到文件里读。
fn office(path: &Path, s: &dyn Session, out: &mut Vec<Facts>) {
    let own = s.document().map(|d| d.props.clone());
    let p: DocumentProperties = match own {
        Some(p) => p,
        None => {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
            let hint = ext.as_deref().and_then(specular_office::app_of_extension);
            if hint.is_none() {
                return;
            }
            let Ok(source) = specular_core::Source::open(path) else {
                return;
            };
            match specular_office::open(source.bytes(), hint) {
                Ok(d) => d.props,
                Err(_) => return,
            }
        }
    };
    let mut g = Group::new(t!("文档"));
    g.maybe(t!("标题"), p.title);
    g.maybe(t!("文档", "主题"), p.subject);
    g.maybe(t!("作者"), p.author);
    g.maybe(t!("文档", "单位"), p.company);
    g.maybe(t!("关键词"), p.keywords);
    g.maybe(t!("类别"), p.category);
    g.maybe(t!("说明"), p.description);
    g.maybe(t!("创建时间"), p.created.map(moment));
    g.maybe(t!("最后保存时间"), p.modified.map(moment));
    g.maybe(t!("最后保存者"), p.last_modified_by);
    g.maybe(t!("修订次数"), p.revision);
    g.maybe(
        t!("编辑时长"),
        p.edit_minutes.filter(|m| *m > 0).map(minutes),
    );
    let mut count = |label, n: Option<u64>| {
        g.maybe(label, n.filter(|n| *n > 0).map(grouped));
    };
    count(t!("页数"), p.pages);
    count(t!("字数"), p.words);
    count(t!("字符数"), p.characters);
    count(t!("段落"), p.paragraphs);
    count(t!("数量", "幻灯片"), p.slides);
    count(t!("隐藏的幻灯片"), p.hidden_slides);
    g.maybe(t!("创建工具"), p.application);
    g.maybe(t!("模板"), p.template);
    g.done(out);
}

fn book(s: &dyn Session, out: &mut Vec<Facts>) {
    // 笔记只是借了书的排法。
    let note = matches!(
        s.info().format,
        specular_decode::Format::Markdown | specular_decode::Format::Notebook
    );
    let Some(b) = s.book().filter(|_| !note) else {
        return;
    };
    let mut g = Group::new(t!("书"));
    g.maybe(t!("书名"), b.title.clone());
    g.add(t!("作者"), ariadne_lang::list(&b.authors));
    g.maybe(t!("出版社"), b.publisher.clone());
    g.maybe(t!("日期"), b.date.clone().map(moment));
    g.maybe(t!("语言"), b.language.clone());
    g.add(t!("文档", "主题"), ariadne_lang::list(&b.subjects));
    g.maybe(t!("编号"), b.identifier.clone());
    g.maybe(t!("版权"), b.rights.clone());
    g.maybe(t!("EPUB 版本"), b.version.clone());
    if b.contents > 0 {
        g.add(t!("目录"), tf!("{n} 条", n = b.contents));
    }
    if b.right_to_left {
        g.add(t!("翻页方向"), t!("从右往左"));
    }
    g.done(out);
}

fn font(s: &dyn Session, out: &mut Vec<Facts>) {
    let Some(m) = s.font() else { return };
    let f = m.face();
    let n = &f.names;
    let mut g = Group::new(t!("字体"));
    let pick = |a: &str, b: &str| if a.is_empty() { b } else { a }.to_owned();
    g.add(t!("字族"), pick(&n.typographic_family, &n.family));
    g.add(t!("样式"), pick(&n.typographic_subfamily, &n.subfamily));
    g.add(t!("全名"), n.full_name.as_str());
    g.add(t!("PostScript 名"), n.postscript.as_str());
    g.add(t!("版本"), n.version.as_str());
    g.add(t!("字形"), grouped(f.glyph_count.into()));
    g.add(t!("粗细"), f.weight.to_string());
    if f.monospaced {
        g.add(t!("等宽"), t!("是"));
    }
    g.add(
        t!("可变"),
        f.axes
            .iter()
            .map(|a| format!("{} {}–{}", String::from_utf8_lossy(&a.tag), a.min, a.max))
            .collect::<Vec<_>>()
            .join(t!("列举", "、")),
    );
    if m.file.faces.len() > 1 {
        g.add(t!("文件包含"), tf!("{n} 个字体", n = m.file.faces.len()));
    }
    g.add(t!("设计"), n.designer.as_str());
    g.add(t!("厂商"), n.manufacturer.as_str());
    g.add(t!("说明"), n.description.as_str());
    g.add(t!("版权"), n.copyright.as_str());
    g.add(t!("许可"), n.licence.as_str());
    g.add(t!("许可网址"), n.licence_url.as_str());
    g.add(t!("厂商网址"), n.vendor_url.as_str());
    g.done(out);
}

fn video(s: &dyn Session, out: &mut Vec<Facts>) {
    let Some(v) = s.video() else { return };
    let mut g = Group::new(if v.sound.is_some() {
        t!("音频")
    } else {
        t!("视频")
    });
    if v.sound.is_none() {
        let i = s.info();
        let (w, h) = i.display_size();
        let deep = v.pixel_aspect.filter(|(a, b)| a != b && *b > 0);
        g.add(
            t!("画面"),
            match deep {
                Some((a, b)) => tf!(
                    "{size}，显示为 {shown}",
                    size = format!("{w} × {h}"),
                    shown = format!(
                        "{} × {h}",
                        (f64::from(w) * f64::from(a) / f64::from(b)).round()
                    ),
                ),
                None => format!("{w} × {h}"),
            },
        );
        // 没有封装的裸流，后面跟着一句按多少帧显示。
        let (codec, bare) = v.codec.split_once(", raw stream").unwrap_or((&v.codec, ""));
        g.add(t!("编码"), codec);
        g.maybe(t!("规格"), v.profile.clone());
        g.maybe(
            t!("帧率"),
            v.frame_rate.map(|r| {
                if bare.contains("without timing") {
                    tf!("文件未记录帧率，按 {n} 帧/秒播放", n = trim(r, 3))
                } else {
                    tf!("{n} 帧/秒", n = trim(r, 3))
                }
            }),
        );
        let dolby = v.dolby.map(|(p, _)| tf!("杜比视界（配置文件 {n}）", n = p));
        let kinds: Vec<String> = v.hdr.map(str::to_owned).into_iter().chain(dolby).collect();
        g.maybe(
            "HDR",
            (!kinds.is_empty()).then(|| ariadne_lang::some(&kinds)),
        );
        if v.interlaced {
            g.add(t!("扫描方式"), t!("隔行（播放时已反交错）"));
        }
    }
    let long = v.duration_us.map(|d| (d as f64 / 1e6).round() as u64);
    g.maybe(
        t!("时长"),
        long.filter(|d| *d > 0).map(|d| {
            let (h, m, s) = (d / 3600, d / 60 % 60, d % 60);
            if h > 0 {
                format!("{h}:{m:02}:{s:02}")
            } else {
                format!("{m}:{s:02}")
            }
        }),
    );
    let coded = v.sound.is_none() && !v.codec.is_empty();
    if let Some(us) = v.duration_us.filter(|d| *d > 0 && coded) {
        let k = s.source().len() as f64 * 8.0 / (us as f64 / 1e6) / 1e6;
        g.add(t!("平均码率"), format!("{} Mbps", trim(k, 1)));
    }
    // 纯音频的这一组已经叫“音频”了。
    let name = if v.sound.is_some() {
        t!("编码")
    } else {
        t!("音频")
    };
    g.maybe(name, v.audio.as_deref().map(channels));
    if let Some(a) = &v.sound {
        g.maybe(t!("码率"), a.kbps.map(|k| format!("{k} kbps")));
        g.maybe(t!("位深"), a.bits.map(|b| tf!("{n} 位", n = b)));
        g.maybe(t!("封面"), a.cover.clone());
    }
    g.maybe(t!("拍摄时间"), v.date.clone().map(moment));
    let made = [v.make.as_deref(), v.model.as_deref()];
    g.add(
        t!("设备"),
        made.into_iter().flatten().collect::<Vec<_>>().join(" "),
    );
    g.done(out);

    let Some(a) = &v.sound else { return };
    let mut g = Group::new(t!("标签"));
    for (k, t) in &a.fields {
        g.add(tag_name(k), t.as_str());
    }
    g.done(out);
}

fn tag_name(k: &str) -> &str {
    match k {
        "title" => t!("歌名"),
        "artist" => t!("歌手"),
        "album" => t!("专辑"),
        "album-artist" => t!("专辑歌手"),
        "composer" => t!("作曲"),
        "genre" => t!("风格"),
        "date" => t!("日期"),
        "track" => t!("曲目编号"),
        "disc" => t!("光盘编号"),
        "comment" => t!("备注"),
        "copyright" => t!("版权"),
        "encoder" => t!("编码器"),
        k => k,
    }
}

fn solid(s: &dyn Session, out: &mut Vec<Facts>) {
    let mut g = Group::new(t!("模型"));
    if let Some(m) = s.mesh() {
        let m = &m.mesh;
        g.maybe(t!("标题"), m.title.clone());
        // 点和线是用细条画的，不算进三角形和顶点里。
        let solid = m.indices.len() / 3 - m.thin.triangles;
        if solid > 0 || m.thin.segments + m.thin.points == 0 {
            g.add(t!("三角形"), grouped(solid as u64));
            let corners = m.positions.len() - m.thin.vertices;
            g.add(t!("顶点"), grouped(corners as u64));
        }
        for (name, n) in [(t!("线段"), m.thin.segments), (t!("点"), m.thin.points)] {
            g.maybe(name, (n > 0).then(|| grouped(n as u64)));
        }
        g.add(t!("零件"), grouped(m.parts.len() as u64));
        g.add(t!("材质"), grouped(m.materials.len() as u64));
        g.add(t!("贴图"), grouped(m.images.len() as u64));
        if !m.bounds.is_empty() {
            let d: Vec<_> = (0..3)
                .map(|i| trim(f64::from(m.bounds.max[i] - m.bounds.min[i]), 3))
                .collect();
            let unit = m.unit.symbol().unwrap_or_default();
            g.add(t!("大小"), format!("{} {unit}", d.join(" × ")));
        }
        g.maybe(t!("创建工具"), m.generator.clone());
    }
    if let Some(p) = s.points() {
        let result = p.loading.result().and_then(Result::ok);
        if let Some(c) = &result {
            let i = &c.info;
            g.add(t!("点"), grouped(i.total));
            g.maybe(t!("版本"), i.version.clone());
            g.maybe(t!("压缩"), i.coding.clone());
            g.maybe(t!("坐标系"), i.crs.clone());
            g.maybe(
                t!("范围"),
                i.extent.map(|e| {
                    let d: Vec<_> = (0..3).map(|k| trim(e[k + 3] - e[k], 2)).collect();
                    d.join(" × ")
                }),
            );
        }
    }
    if let Some(p) = s.splats() {
        g.add(t!("高斯点"), grouped(p.splats.in_file));
        g.add(t!("球谐阶数"), p.splats.sh_degree.to_string());
    }
    if let Some(m) = s.molecule() {
        let m = &m.molecule;
        g.maybe(t!("编号"), m.info.id.clone());
        g.maybe(t!("名称"), m.info.title.clone());
        g.maybe(t!("分类"), m.info.classification.clone());
        g.maybe(t!("化学式"), m.info.formula.clone());
        g.maybe(t!("实验方法"), m.info.method.clone());
        g.maybe(
            t!("分辨率"),
            m.info.resolution.map(|r| format!("{} Å", trim(r, 2))),
        );
        g.maybe(t!("空间群"), m.info.space_group.clone());
        g.add(t!("原子"), grouped(m.atoms.len() as u64));
        g.add(t!("残基"), grouped(m.residues.len() as u64));
        g.add(t!("链"), grouped(m.chains.len() as u64));
        g.maybe(t!("日期"), m.info.date.clone());
        g.add(t!("组成"), ariadne_lang::list(&m.info.entities));
        g.maybe(t!("文献"), m.info.citation.clone());
    }
    if let Some(t) = s.tracts() {
        g.add(t!("纤维"), grouped(t.tracts.streamlines() as u64));
        g.add(t!("点"), grouped(t.tracts.points.len() as u64));
    }
    g.0.rows.retain(|(_, v)| v != "0");
    g.done(out);
}

/// 脑表面、连接矩阵和纤维束的说明，和装在 DICOM 里的文档。
fn brain(s: &dyn Session, out: &mut Vec<Facts>) {
    if let Some(e) = s.encapsulated() {
        let mut g = Group::new(t!("封装的文档"));
        g.maybe(t!("标题"), e.title.clone());
        g.add(t!("类型"), e.kind);
        g.maybe(t!("检查类型"), e.summary.modality.clone());
        g.maybe(t!("检查说明"), e.summary.study_description.clone());
        g.maybe(t!("序列说明"), e.summary.series_description.clone());
        g.done(out);
    }
    let Some(n) = s.neuro() else {
        return;
    };
    let mut g = Group::new(t!("神经影像"));
    // 文件里写成 CORTEX_LEFT、CortexLeft 的名字照样写，只把下划线换掉。
    let words = |s: &String| s.replace('_', " ");
    if let Some(f) = &n.gifti {
        g.add(t!("版本"), format!("GIFTI {}", f.version));
        let kind = match f.role {
            "surface" => t!("脑表面"),
            "labels" => t!("分区标签"),
            _ => t!("表面上的数值"),
        };
        g.add(t!("类型"), kind);
        g.maybe(t!("脑结构"), f.structure.clone());
        g.maybe(t!("表面形态"), f.geometry.clone());
        g.maybe(t!("数据"), f.array.clone());
        g.maybe(t!("数据含义"), f.intent.clone());
        g.maybe(t!("数据类型"), f.data_type);
        g.add(t!("标签"), grouped(f.labels as u64));
        let space = f.transform.as_ref();
        g.maybe(t!("坐标空间"), space.map(|(a, b, _)| format!("{a} → {b}")));
        g.maybe(t!("所在的脑表面文件"), f.surface.clone());
    }
    if let Some(f) = &n.cifti {
        g.add(t!("版本"), format!("CIFTI {}", f.version));
        g.add(t!("数据含义"), f.intent);
        let [a, b] = f.shape;
        g.add(
            t!("大小"),
            format!("{} × {}", grouped(a as u64), grouped(b as u64)),
        );
        g.add(t!("图的数量"), grouped(f.maps as u64));
        g.maybe(
            t!("时间序列"),
            f.series.as_ref().map(|(start, step, unit)| {
                let unit = unit.to_lowercase();
                format!("{} + {} × n ({unit})", trim(*start, 3), trim(*step, 4))
            }),
        );
        g.maybe(t!("脑区"), f.parcels.map(|n| grouped(n as u64)));
        g.add(t!("体素"), grouped(f.voxels as u64));
        g.add(
            t!("脑结构"),
            ariadne_lang::list(&f.structures.iter().map(words).collect::<Vec<_>>()),
        );
        let found: Vec<String> = f.surfaces.iter().filter_map(|s| s.2.clone()).collect();
        g.add(t!("所在的脑表面文件"), ariadne_lang::list(&found));
    }
    if let Some(f) = &n.tracts {
        g.add(t!("版本"), f.format.clone());
        g.maybe(
            t!("平均长度"),
            f.mean_length.map(|l| format!("{} mm", trim(l, 1))),
        );
        g.maybe(t!("步长"), f.step.as_ref().map(|s| format!("{s} mm")));
        let size = f.voxel_size.map(|v| v.map(|v| trim(f64::from(v), 3)));
        g.maybe(
            t!("体素大小"),
            size.map(|v| format!("{} mm", v.join(" × "))),
        );
        g.add(t!("每点的数值"), ariadne_lang::list(&f.scalars));
        g.add(t!("每条的数值"), ariadne_lang::list(&f.properties));
        if f.shown_streamlines < f.streamlines {
            g.add(t!("显示的纤维"), grouped(f.shown_streamlines as u64));
        }
    }
    g.0.rows.retain(|(_, v)| v != "0");
    g.done(out);
}

/// 数值要画在脑表面上，而那个表面的文件没找到。
pub(crate) fn no_surface(s: &dyn Session) -> Option<String> {
    let f = s.neuro()?.cifti.as_ref()?;
    let lost = f.surfaces.iter().filter(|s| s.2.is_none());
    let lost: Vec<String> = lost.map(|s| s.0.replace('_', " ")).collect();
    (!lost.is_empty()).then(|| {
        let names = ariadne_lang::list(&lost);
        tf!(
            "未找到以下结构的脑表面文件，对应的数值未显示：{names}",
            names = names
        )
    })
}

fn drawing(s: &dyn Session, out: &mut Vec<Facts>) {
    let Some(d) = s.drawing().filter(|_| s.geo().is_none()) else {
        return;
    };
    let scene = &d.prepared.scene;
    let mut g = Group::new(t!("图纸"));
    if scene.sheets.len() > 1 {
        g.add(t!("张数"), scene.sheets.len().to_string());
    }
    if scene.layers.len() > 1 {
        g.add(t!("图层"), scene.layers.len().to_string());
    }
    if let Some(k) = s.drawing_scale() {
        let [a, b] = [k.ratio, k.paper_mm_per_px.unwrap_or(0.0)];
        g.add(t!("单位"), k.unit.symbol());
        if a > 0.0 && (a - 1.0).abs() > 1e-6 {
            g.add(
                t!("比例"),
                if a > 1.0 {
                    format!("1 : {}", trim(a, 2))
                } else {
                    format!("{} : 1", trim(1.0 / a, 2))
                },
            );
        }
        if b > 0.0 {
            let i = s.info();
            let side = |n: u32| trim(f64::from(n) * b, 0);
            g.add(
                t!("图面"),
                format!("{} × {} mm", side(i.width), side(i.height)),
            );
        }
    }
    g.done(out);
    if let Some(p) = s.spectrum() {
        let mut g = Group::new(t!("谱图"));
        g.maybe(t!("标题"), p.title.clone());
        g.add(t!("方法"), crate::spectra::method(&p.technique));
        g.maybe(t!("仪器"), p.instrument.clone());
        g.maybe(t!("来源"), p.origin.clone());
        g.maybe(t!("日期"), p.date.clone());
        g.maybe(t!("核"), p.nucleus.clone());
        g.maybe(
            t!("频率"),
            p.frequency_mhz.map(|f| format!("{} MHz", trim(f, 3))),
        );
        g.maybe(t!("溶剂"), p.solvent.clone());
        g.add(t!("点"), grouped(p.points));
        g.add(t!("说明"), crate::spectra::notes(&p.notes));
        g.done(out);
    }
}

fn map(s: &dyn Session, out: &mut Vec<Facts>) {
    use specular_decode::geo::GeoFacts;
    let Some(m) = s.geo() else { return };
    let mut g = Group::new(t!("地图"));
    if let Some(c) = &m.crs {
        g.add(t!("坐标系"), c.name.as_str());
        g.maybe(t!("编号"), c.epsg_label());
        let [x0, y0, x1, y1] = m.bounds;
        if let (Some(a), Some(b)) = (c.to_wgs84(x0, y0), c.to_wgs84(x1, y1)) {
            g.add(t!("左下角"), lonlat(a));
            g.add(t!("右上角"), lonlat(b));
        }
    } else {
        g.add(t!("坐标系"), t!("未注明"));
    }
    match &m.facts {
        GeoFacts::Vector(v) => {
            g.add(t!("要素"), grouped(v.features as u64));
            g.add(t!("顶点"), grouped(v.vertices as u64));
            g.maybe(t!("文字编码"), v.encoding.clone());
            for l in &v.layers {
                g.add(&l.name, tf!("{n} 个", n = grouped(l.features as u64)));
            }
        }
        GeoFacts::Tiles(t) => {
            g.add(t!("图块"), grouped(t.tiles as u64));
            g.add(t!("级别"), t.zoom.to_string());
        }
        GeoFacts::Raster(r) => {
            let i = s.info();
            let across = m.metres_per_pixel(f64::from(i.width) / 2.0, f64::from(i.height) / 2.0);
            g.maybe(
                t!("单元大小"),
                across.map(|a| tf!("{n} 米", n = trim(a, 3))),
            );
            g.maybe(t!("高程基准"), r.vertical.clone());
            for (k, v) in &r.keys {
                g.add(k, v.as_str());
            }
        }
    }
    g.done(out);
}

fn science(s: &dyn Session, out: &mut Vec<Facts>) {
    if let Some(v) = s.research_volume() {
        let mut g = Group::new(t!("体数据"));
        g.add(t!("格式"), v.format);
        g.add(
            t!("网格尺寸"),
            v.dims
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" × "),
        );
        let mm = v.spacing.map(|d| trim(d, 3)).join(" × ");
        g.add(t!("单元大小"), format!("{mm} mm"));
        g.add(t!("数据类型"), v.data_type);
        g.add(t!("方向"), v.orientation);
        g.maybe(t!("说明"), v.description.clone());
        g.done(out);
    }
    // 地图的数值层已经在“地图”里写过。
    let Some(c) = s.science().filter(|_| s.geo().is_none()) else {
        return;
    };
    let mut g = Group::new(t!("数据"));
    g.maybe(t!("标题"), c.title.clone());
    g.add(t!("网格尺寸"), format!("{} × {}", c.width, c.height));
    g.add(t!("数据类型"), c.sample.as_str());
    g.maybe(t!("数据集"), c.dataset.clone());
    g.maybe(t!("单位"), c.unit.clone());
    g.maybe(t!("天体"), c.object.clone());
    g.maybe(t!("望远镜"), c.telescope.clone());
    g.maybe(t!("仪器"), c.instrument.clone());
    g.maybe(t!("滤镜"), c.filter.clone());
    g.maybe(t!("观测日期"), c.date_obs.clone());
    g.maybe(
        t!("曝光"),
        c.exposure.map(|e| tf!("{n} 秒", n = trim(e, 3))),
    );
    g.maybe(
        t!("放大倍数"),
        c.magnification.map(|m| format!("{}×", trim(m, 0))),
    );
    g.maybe(t!("厂商"), c.vendor.clone());
    g.done(out);
    let mut g = Group::new(t!("文件头"));
    for (k, v, note) in c.keywords.iter() {
        let note = note.trim();
        g.add(
            k,
            if note.is_empty() {
                v.clone()
            } else {
                ariadne_lang::aside(v, note)
            },
        );
    }
    g.done(out);
}

/// 数值没有占满的（12 位的相机存成 16 位），原样画出来几乎全黑，所以拉开了再画；说一声是从多少到多少。
fn range(s: &dyn Session, out: &mut [Facts]) {
    let Some((lo, hi)) = s.shown_range(&specular_core::CancelToken::new()) else {
        return;
    };
    let data = t!("数据");
    let i = out.iter().position(|g| g.title == data).unwrap_or(0);
    if let Some(g) = out.get_mut(i) {
        let v = format!("{} – {}", trim(lo, 4), trim(hi, 4));
        g.rows
            .push((t!("显示范围").into(), ariadne_lang::aside(&v, t!("自动"))));
    }
}

/// `2024-05-01T08:30:00Z` 写成 `2024-05-01 08:30:00`。
fn moment(s: String) -> String {
    let b = s.as_bytes();
    if b.len() >= 11 && b[4] == b'-' && b[10] == b'T' {
        s.replacen('T', " ", 1).trim_end_matches('Z').to_owned()
    } else {
        s
    }
}

fn minutes(n: u64) -> String {
    if n >= 60 {
        tf!(
            "{hours} 小时 {minutes} 分",
            hours = n / 60,
            minutes = n % 60
        )
    } else {
        tf!("{n} 分钟", n)
    }
}

/// 东经北纬，五位小数大约是一米。
pub fn lonlat((lon, lat): (f64, f64)) -> String {
    let (y, x) = (format!("{:.5}°", lat.abs()), format!("{:.5}°", lon.abs()));
    let lat = match lat < 0.0 {
        true => tf!("南纬 {degrees}", degrees = y),
        false => tf!("北纬 {degrees}", degrees = y),
    };
    let lon = match lon < 0.0 {
        true => tf!("西经 {degrees}", degrees = x),
        false => tf!("东经 {degrees}", degrees = x),
    };
    format!("{lat}  {lon}")
}

/// 最多几位小数，末尾的零不写。
pub fn trim(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if s.contains('.') {
        ariadne_lang::decimal(s.trim_end_matches('0').trim_end_matches('.'))
    } else {
        s
    }
}

/// 解码库写的“AAC stereo 48 kHz”，声道换成界面的语言。
fn channels(sound: &str) -> String {
    // 44.1 这样的小数也要换小数点；编码的名字里没有小数。
    let number = |w: &str| match w.parse::<f64>() {
        Ok(_) => ariadne_lang::decimal(w),
        Err(_) => w.to_owned(),
    };
    let words: Vec<String> = sound.split(' ').map(number).collect();
    let at = |w: &str| words.iter().position(|x| *x == w).filter(|i| *i > 0);
    let (from, to, said) = if let Some(i) = at("mono") {
        (i, i + 1, t!("单声道").to_owned())
    } else if let Some(i) = at("stereo") {
        (i, i + 1, t!("立体声").to_owned())
    } else if let Some(i) = at("ch") {
        (i - 1, i + 1, tf!("{n} 声道", n = words[i - 1]))
    } else {
        return words.join(" ");
    };
    let all = [&words[..from], &[ariadne_lang::apart(said)], &words[to..]];
    all.concat().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_people_read() {
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1000), "0.98 KB");
        assert_eq!(bytes(20_030_345), "19.1 MB");
        assert_eq!(bytes(150_067_927), "143 MB");
        assert_eq!(bytes(5 << 30), "5.00 GB");
    }

    #[test]
    fn numbers_and_dates_people_read() {
        assert_eq!(trim(29.970, 3), "29.97");
        assert_eq!(trim(100.0, 0), "100");
        assert_eq!(moment("2024-05-01T08:30:00Z".into()), "2024-05-01 08:30:00");
        assert_eq!(moment("去年".into()), "去年");
        assert_eq!(channels("FLAC stereo 44.1 kHz"), "FLAC 立体声 44.1 kHz");
        assert_eq!(channels("DTS 7 ch 48 kHz"), "DTS 7 声道 48 kHz");
        assert_eq!(lonlat((-0.1278, 51.5074)), "北纬 51.50740°  西经 0.12780°");
    }

    #[test]
    fn a_plain_picture_says_what_it_is() {
        let dir = std::env::temp_dir().join(format!("ariadne-facts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("点.bmp");
        let mut b =
            b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        b.extend([0; 24]);
        b.extend([1, 2, 3, 0]);
        std::fs::write(&p, b).unwrap();
        let s = crate::open(std::sync::Arc::new(
            specular_core::Source::open(&p).unwrap(),
        ))
        .unwrap();
        let v = facts(&p, &*s);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(v[0].title, "文件");
        assert_eq!(v[0].rows[0], ("名称".into(), "点.bmp".into()));
        assert!(v.iter().any(|g| g.title == "图像"), "{v:?}");
    }
}
