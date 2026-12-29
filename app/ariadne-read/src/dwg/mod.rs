//! DWG 图纸：读进来，在内存里换成 DXF，再交给同一个图纸查看器。

mod proxy;

use std::collections::BTreeSet;
use std::io::Cursor;
use std::sync::Arc;

use acadrust::entities::{EntityType, ExtendedEntityData, Line, Polyline3D};
use acadrust::io::dwg::{DwgReadOptions, DwgReader};
use acadrust::types::DxfVersion;
use acadrust::types::Vector3;
use acadrust::{CadDocument, DxfReader, DxfWriter};
use specular_cad::Outside;
use specular_core::Source;
use specular_decode::drawing::specular_vector::VectorScene;
use specular_decode::{DecodeError, Format, Result, Session};

/// 文件开头写着的版本，换成人们叫它的名字。
fn version(b: &[u8]) -> Option<&'static str> {
    Some(match b.get(..6)? {
        b"AC1032" => "2018",
        b"AC1027" => "2013",
        b"AC1024" => "2010",
        b"AC1021" => "2007",
        b"AC1018" => "2004",
        b"AC1015" => "2000",
        b"AC1014" => "R14",
        b"AC1012" => "R13",
        b"AC1009" => "R12",
        b"AC1006" => "R10",
        b"AC1004" => "R9",
        b"AC1003" => "R2.6",
        b"AC1002" => "R2.5",
        _ => return None,
    })
}

pub fn is_dwg(b: &[u8]) -> bool {
    b.starts_with(b"AC10")
        && b.get(4..6)
            .is_some_and(|v| v.iter().all(u8::is_ascii_digit))
        && b.get(6).is_some_and(|c| *c < 32)
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let t = std::time::Instant::now();
    let scene = specular_decode::with_outside(source, |o| read(source.bytes(), o))?;
    specular_decode::drawing_session(
        Arc::clone(source),
        scene,
        Format::Dwg,
        t.elapsed().as_secs_f64() * 1e3,
    )
}

/// 别的图纸引用的图纸；普通的 DXF 不用管。
pub fn outside(b: &[u8], outside: &Outside<'_>) -> Option<VectorScene> {
    if is_dwg(b) {
        read(b, outside).ok()
    } else {
        read_dxf(b, outside)
    }
}

/// DXF 里有上游不画的对象（插件的、三维实体），也走这条路；没有就返回 `None`。
pub fn open_dxf(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let t = std::time::Instant::now();
    let scene = specular_decode::with_outside(source, |o| read_dxf(source.bytes(), o))?;
    Some(specular_decode::drawing_session(
        Arc::clone(source),
        scene,
        Format::Dxf,
        t.elapsed().as_secs_f64() * 1e3,
    ))
}

fn read_dxf(b: &[u8], outside: &Outside<'_>) -> Option<VectorScene> {
    let names: [&[u8]; 7] = [
        b"ACAD_PROXY_ENTITY",
        b"\nTCH_",
        b"\nAEC_",
        b"\nAECC_",
        b"\n3DSOLID",
        b"\nREGION",
        b"\nBODY",
    ];
    names
        .iter()
        .any(|n| memchr::memmem::find(b, n).is_some())
        .then_some(())?;
    let doc = DxfReader::from_reader(Cursor::new(b.to_vec()))
        .ok()?
        .read()
        .ok()?;
    let version = specular_cad::parse_header_only(b).ok()?.version;
    let mut scene = scene(doc, outside).ok()?;
    scene.release = specular_cad::release_name(&version).map(Into::into);
    scene.version = version;
    Some(scene)
}

fn read(b: &[u8], outside: &Outside<'_>) -> Result<VectorScene> {
    let name = version(b).ok_or_else(|| crate::told(t!("不支持此版本的 DWG")))?;
    let bad = |e: String| DecodeError::Malformed(format!("AutoCAD {name} DWG: {e}"));
    let options = DwgReadOptions::failsafe().without_roundtrip_data();
    let doc = DwgReader::from_stream_with_options(Cursor::new(b), options)
        .read()
        .map_err(|e| bad(e.to_string()))?;
    let damaged = damaged(&doc);
    let mut scene = scene(doc, outside).map_err(bad)?;
    scene.warnings.extend(damaged);
    scene.format = "DWG".into();
    scene.version = String::from_utf8_lossy(&b[..6]).into_owned();
    scene.release = specular_cad::release_name(&scene.version).map(Into::into);
    Ok(scene)
}

/// 读的时候跳过了坏掉的部分：写成图纸查看器那样的备注。
fn damaged(doc: &CadDocument) -> Option<String> {
    let said = doc.notifications.iter().map(|n| n.message.as_str());
    let said: Vec<&str> = said.collect();
    // 记录的总数写在最后一句里；整页坏了的不算在内。
    let records = said.iter().find_map(|m| {
        let (head, _) = m.split_once(" records skipped")?;
        head.rsplit(' ').next()?.parse::<usize>().ok()
    });
    let whole = |m: &&&str| m.contains("skipped corrupt") || m.contains("truncated AC15 section");
    let pages = said.iter().filter(whole).count();
    let n = records.unwrap_or(0) + pages;
    (n > 0).then(|| format!("{n} damaged records were skipped"))
}

/// 补上没有的，在内存里写成 DXF，再读成要画的东西。
fn scene(mut doc: CadDocument, outside: &Outside<'_>) -> std::result::Result<VectorScene, String> {
    // 老版本用别的名字称呼同样的代码页；找 SHX 大字体时要靠它。
    let same = match doc.header.code_page.to_ascii_uppercase().as_str() {
        "GB2312" => "ANSI_936",
        "BIG5" => "ANSI_950",
        "KOREAN" | "KSC5601" | "JOHAB" => "ANSI_949",
        "DOS932" => "ANSI_932",
        _ => "",
    };
    if !same.is_empty() {
        same.clone_into(&mut doc.header.code_page);
    }
    let lost = plain(&mut doc);
    // 新版本的 DXF 一律是 UTF-8，不用再管原来的代码页。
    let dxf = DxfWriter::new(&doc)
        .with_version(DxfVersion::AC1032)
        .write_to_vec()
        .map_err(|e| e.to_string())?;
    drop(doc);
    if let Some(p) = std::env::var_os("ARIADNE_DXF") {
        let _ = std::fs::write(p, &dxf);
    }
    let mut scene = specular_cad::parse_with(&dxf, &specular_cad::Limits::default(), outside)
        .map_err(|e| e.to_string())?;
    scene.warnings.extend(lost);
    Ok(scene)
}

/// 查看器不认识的对象换成普通的线和字。返回没法画的，写法和 DXF 查看器自己的一样。
fn plain(doc: &mut CadDocument) -> Vec<String> {
    let enc = specular_cad::codepage_encoding(&doc.header.code_page);
    // 汉字要用图纸里能写汉字的字体样式。
    let style = doc
        .text_styles
        .iter()
        .find(|s| !s.big_font_file.is_empty())
        .map_or_else(|| "Standard".to_owned(), |s| s.name.clone());
    let mut new = vec![];
    let mut gone = vec![];
    let mut lost = BTreeSet::new();
    for e in doc.entities() {
        let (parts, name) = match e {
            EntityType::Unknown(u) => {
                let look = u
                    .common
                    .graphic_data
                    .clone()
                    .or_else(|| saved(u.raw_dxf_codes.as_deref()?));
                (
                    proxy::parts(&u.common, look.as_deref(), &style, enc),
                    u.dxf_name.clone(),
                )
            }
            // 沿弧文字和 RTEXT，没存样子的由查看器照内容画。
            EntityType::Extended(x)
                if x.common.graphic_data.is_none()
                    && matches!(
                        x.data,
                        ExtendedEntityData::ArcAlignedText(_) | ExtendedEntityData::RemoteText(_)
                    ) =>
            {
                continue;
            }
            EntityType::Extended(x) => (
                proxy::parts(&x.common, x.common.graphic_data.as_deref(), &style, enc),
                e.as_entity().entity_type().to_owned(),
            ),
            EntityType::Solid3D(s) => (solid(e, s.acis_data.parse()), "3DSOLID".into()),
            EntityType::Region(s) => (solid(e, s.acis_data.parse()), "REGION".into()),
            EntityType::Body(s) => (solid(e, s.acis_data.parse()), "BODY".into()),
            EntityType::Surface(s) => (solid(e, s.acis_data.parse()), "SURFACE".into()),
            _ => continue,
        };
        if parts.is_empty() {
            lost.insert(name);
        } else {
            new.extend(parts);
        }
        gone.push(e.common().handle);
    }
    for h in gone {
        doc.remove_entity(h);
    }
    for e in new {
        let _ = doc.add_entity(e);
    }
    lost.into_iter().map(|n| n + crate::NOT_DRAWN).collect()
}

/// DXF 里存着的样子：代码 92 或 160 是长度，后面一行行十六进制。
fn saved(codes: &[(i32, String)]) -> Option<Vec<u8>> {
    let from = codes.iter().position(|c| matches!(c.0, 92 | 160))? + 1;
    let hex = codes[from..]
        .iter()
        .take_while(|c| c.0 == 310)
        .flat_map(|c| c.1.trim().as_bytes().chunks_exact(2));
    hex.map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
        .collect()
}

/// 实体的棱线。
fn solid(e: &EntityType, d: Option<acadrust::entities::acis::SatDocument>) -> Vec<EntityType> {
    let Some(d) = d else { return vec![] };
    let common = || acadrust::entities::EntityCommon {
        handle: acadrust::types::Handle::NULL,
        graphic_data: None,
        ..e.common().clone()
    };
    let line = |l: Vec<[f64; 3]>| {
        if let [a, b] = l[..] {
            return EntityType::Line(Line {
                common: common(),
                start: Vector3::new(a[0], a[1], a[2]),
                end: Vector3::new(b[0], b[1], b[2]),
                ..Default::default()
            });
        }
        // 高度也要：布局里可能有从侧面看的视口。
        let points = l.iter().map(|p| Vector3::new(p[0], p[1], p[2])).collect();
        EntityType::Polyline3D(Polyline3D {
            common: common(),
            ..Polyline3D::from_points(points)
        })
    };
    crate::solid::acis::edges(&d)
        .into_iter()
        .map(line)
        .collect()
}

#[cfg(test)]
mod tests {
    use acadrust::DwgWriter;
    use acadrust::entities::acis::primitives;
    use acadrust::entities::{Solid3D, Text};
    use specular_decode::drawing::specular_vector::Shape;

    use super::*;

    /// 不看旁边的文件。
    fn alone(b: &[u8]) -> VectorScene {
        let none = Outside {
            read: &|_| None,
            nested: false,
        };
        read(b, &none).unwrap()
    }

    /// 外部参照的图纸在另一个文件里，存的是别处的路径。
    #[test]
    fn drawings_referred_to_are_beside_it() {
        use acadrust::entities::Insert;
        use acadrust::tables::BlockRecord;
        let dir = std::env::temp_dir().join(format!("ariadne-xref-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let line = |to: f64| {
            EntityType::Line(Line {
                end: Vector3::new(to, to, 0.0),
                ..Default::default()
            })
        };
        let mut axes = CadDocument::new();
        axes.version = DxfVersion::AC1032;
        axes.add_entity(line(30.0)).unwrap();
        std::fs::write(
            dir.join("轴网.dwg"),
            DwgWriter::write_to_vec(&axes).unwrap(),
        )
        .unwrap();
        let mut plan = CadDocument::new();
        plan.version = DxfVersion::AC1032;
        let mut block = BlockRecord::new("轴网");
        block.flags.is_xref = true;
        block.xref_path = "..\\公共\\轴网.dwg".into();
        block.handle = plan.allocate_handle();
        block.block_entity_handle = plan.allocate_handle();
        block.block_end_handle = plan.allocate_handle();
        plan.block_records.add(block).unwrap();
        plan.add_entity(line(10.0)).unwrap();
        let at = Vector3::new(100.0, 0.0, 0.0);
        plan.add_entity(EntityType::Insert(Insert::new("轴网", at)))
            .unwrap();
        let path = dir.join("平面.dwg");
        std::fs::write(&path, DwgWriter::write_to_vec(&plan).unwrap()).unwrap();
        let session = crate::open(Arc::new(Source::open(&path).unwrap())).unwrap();
        let scene = &session.drawing().unwrap().prepared.scene;
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
        assert_eq!(scene.sheets[0].items.len(), 2);
        assert_eq!(scene.sheets[0].extents.unwrap().x1, 130.0);
    }

    /// 汉字、实体，各个版本写一遍再读回来。
    #[test]
    fn reads_every_release() {
        use DxfVersion::*;
        for v in [
            AC1012, AC1014, AC1015, AC1018, AC1021, AC1024, AC1027, AC1032,
        ] {
            let mut d = CadDocument::new();
            d.version = v;
            d.header.code_page = "ANSI_936".into();
            d.add_entity(EntityType::Text(
                Text::with_value("一层平面图", Vector3::new(1.0, 2.0, 0.0)).with_height(5.0),
            ))
            .unwrap();
            let mut s = Solid3D::new();
            s.set_sat_document(&primitives::build_cylinder([10.0, 0.0, 0.0], 4.0, 8.0));
            d.add_entity(EntityType::Solid3D(s)).unwrap();
            let b = DwgWriter::write_to_vec(&d).unwrap();
            assert!(is_dwg(&b), "{v:?}");
            let scene = alone(&b);
            let items = &scene.sheets[0].items;
            let text = items.iter().any(
                |i| matches!(&i.shape, Shape::Text(t) if format!("{t:?}").contains("一层平面图")),
            );
            assert!(text, "{v:?}：{:?}", scene.counts);
            assert!(
                items.len() >= 3,
                "{v:?}：{} 个，{:?}",
                items.len(),
                scene.warnings
            );
            // 这个库写 2007 版时不写代码页，读是读的。
            assert!(
                v == AC1021 || scene.codepage.as_deref() == Some("ANSI_936"),
                "{v:?}：{:?}",
                scene.codepage
            );
        }
    }

    /// 插在图纸里的图片，在另一个文件里。
    #[test]
    fn pictures_keep_their_file() {
        use acadrust::objects::{ImageDefinition, ObjectType};
        let mut d = CadDocument::new();
        d.version = DxfVersion::AC1032;
        let mut file = ImageDefinition::with_dimensions("D:\\图\\底图.png", 40, 20);
        file.handle = d.allocate_handle();
        let mut image = acadrust::entities::RasterImage::new(
            "D:\\图\\底图.png",
            Vector3::new(1.0, 2.0, 0.0),
            40.0,
            20.0,
        );
        image.definition_handle = Some(file.handle);
        d.objects
            .insert(file.handle, ObjectType::ImageDefinition(file));
        d.add_entity(EntityType::RasterImage(image)).unwrap();
        let scene = alone(&DwgWriter::write_to_vec(&d).unwrap());
        let name = scene.sheets[0].items.iter().find_map(|i| match &i.shape {
            Shape::Picture { picture, .. } => Some(picture.name.clone()),
            _ => None,
        });
        assert_eq!(
            name.as_deref(),
            Some("D:\\图\\底图.png"),
            "{:?}",
            scene.warnings
        );
    }

    /// 天正的墙：对象不认识，但文件里存了样子。
    #[test]
    fn custom_objects_show_their_saved_look() {
        let mut look: Vec<u8> = vec![0; 8];
        let points = [0.0, 0.0, 0.0, 300.0, 0.0, 0.0, 300.0, 24.0, 0.0f64];
        look.extend(84u32.to_le_bytes());
        look.extend(6u32.to_le_bytes());
        look.extend(3u32.to_le_bytes());
        look.extend(points.iter().flat_map(|v| v.to_le_bytes()));
        let hex: String = look.iter().map(|b| format!("{b:02X}")).collect();
        let dxf = format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1021\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nTCH_WALL\n5\n100\n330\n1F\n100\nAcDbEntity\n8\nWALL\n92\n{}\n310\n{hex}\n100\nTDbWall\n0\nLINE\n5\n101\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0.0\n20\n0.0\n11\n5.0\n21\n5.0\n0\nENDSEC\n0\nEOF\n",
            look.len()
        );
        let source = Arc::new(Source::from_vec("墙.dxf", dxf.into_bytes()));
        let s = open_dxf(&source).unwrap().unwrap();
        let scene = &s.drawing().unwrap().prepared.scene;
        assert_eq!(
            (scene.sheets[0].items.len(), scene.version.as_str()),
            (2, "AC1021"),
            "{:?} {:?}",
            scene.counts,
            scene.warnings
        );
        assert!(crate::missing(&*s, false).is_empty());
    }
}
