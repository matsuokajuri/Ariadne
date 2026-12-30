//! Maya 的文本场景（`.ma`）：交给模型库读；什么也显示不出来的，说明原因。

use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::specular_mesh::{DirResolver, Error, Limits, is_maya, read_maya};
use specular_decode::{Format, Result, Session};

/// 不是 Maya 场景的（Mathematica 也用这个扩展名）返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if !is_maya(b) {
        return None;
    }
    let resolver = DirResolver::for_file(source.path());
    Some(match read_maya(b, &resolver, &Limits::default()) {
        Ok(mesh) => Ok(specular_decode::mesh_session(
            Arc::clone(source),
            Format::Fbx,
            mesh,
            None,
        )),
        Err(Error::Empty) => Err(crate::told(t!("场景不包含可显示的物体"))),
        Err(Error::Unsupported(_)) => Err(crate::told(t!(
            "场景仅保存了建模历史或对其他文件的引用，没有可显示的网格"
        ))),
        Err(e) => {
            specular_log::debug!(target: specular_log::DECODE, "Maya scene not shown: {e}");
            Err(crate::broken())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_opens_and_history_alone_is_told() {
        let head = "//Maya ASCII 2023 scene\ncreateNode transform -n \"a\";\n\
                    createNode mesh -n \"b\" -p \"a\";\n";
        let cube = format!("{head}createNode polyCube -n \"c\";\nconnectAttr \"c.out\" \"b.i\";\n");
        let of = |s: String| Arc::new(Source::from_vec("甲.ma", s.into_bytes()));
        let s = crate::open(of(cube)).unwrap();
        assert!(crate::missing(&*s, false).is_empty());
        let e = open(&of(head.to_owned())).unwrap().err().unwrap();
        assert!(e.to_string().contains("建模历史"), "{e}");
        assert!(open(&of("(* Mathematica *)".to_owned())).is_none());
    }
}
