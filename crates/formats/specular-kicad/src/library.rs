//! Libraries, a page per part: KiCad's symbols (`.kicad_sym`, and `.lib` of KiCad 5 and
//! before) and EAGLE's (`.lbr`). A KiCad footprint (`.kicad_mod`) is read as the board it
//! would be alone on.

use std::borrow::Cow;
use std::collections::HashMap;

use specular_vector::{SheetKind, VectorScene};

use crate::sexpr::{self, Node};
use crate::{Error, Limits, head_version, legacy, legacy_kind, sch, skip_ws, starts_with_token};

/// Whether `head` is a KiCad symbol library.
pub fn is_symbols(head: &[u8]) -> bool {
    starts_with_token(skip_ws(head), b"(kicad_symbol_lib")
        || legacy_kind(head).is_some_and(|k| k.ends_with("symbol library"))
}

/// Whether `head` is a KiCad footprint.
pub fn is_footprint(head: &[u8]) -> bool {
    let s = skip_ws(head);
    starts_with_token(s, b"(footprint") || starts_with_token(s, b"(module")
}

/// The text of a board with the footprint `text` alone on it.
pub(crate) fn board(text: &str) -> String {
    let version = head_version(text.as_bytes());
    let old = skip_ws(text.as_bytes()).starts_with(b"(module");
    let version = version.unwrap_or(if old { 20_171_130 } else { 20_211_014 });
    let text = text.trim_start_matches('\u{FEFF}');
    format!("(kicad_pcb (version {version}) {text}\n)")
}

/// Some room around parts that have no sheet of paper, so that their texts do not touch
/// the edge.
pub(crate) fn roomy(mut s: VectorScene) -> VectorScene {
    for sheet in &mut s.sheets {
        sheet.kind = SheetKind::Layout;
        if let Some(e) = &mut sheet.extents {
            let room = e.width().max(e.height()) * 0.04;
            *e = e.inflate(room, room);
        }
    }
    s
}

/// Reads a symbol library.
pub fn symbols(bytes: &[u8], limits: &Limits) -> Result<VectorScene, Error> {
    if !is_symbols(bytes) {
        return Err(Error::NotThisFormat);
    }
    let mut text = crate::text_of(bytes);
    if legacy_kind(bytes).is_some() {
        text = Cow::Owned(legacy::library(&text));
    }
    let root = sexpr::parse_with_depth(&text, limits.depth)?;
    let all: Vec<&Node<'_>> = root.children("symbol").collect();
    if all.is_empty() {
        return Err(Error::Malformed("The library holds no symbols".into()));
    }
    let names: HashMap<&str, &Node<'_>> =
        all.iter().filter_map(|s| Some((s.arg(0)?, *s))).collect();
    Ok(sch::library(&root, &all, &names, limits))
}

#[cfg(test)]
mod tests {
    use specular_vector::{Item, Shape};

    use super::*;

    const LIB: &str = r#"(kicad_symbol_lib (version 20231120) (generator "kicad_symbol_editor")
  (symbol "LM358" (pin_names (offset 0.5))
    (property "Reference" "U" (at 0 5.08 0) (effects (font (size 1.27 1.27))))
    (property "Value" "LM358" (at 0 -5.08 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "hidden" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (symbol "LM358_1_1"
      (polyline (pts (xy -5 5) (xy 5 0) (xy -5 -5) (xy -5 5)) (stroke (width 0.254) (type default)) (fill (type background)))
      (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "1")))
    (symbol "LM358_2_1"
      (polyline (pts (xy -5 5) (xy 5 0) (xy -5 -5) (xy -5 5)) (stroke (width 0.254) (type default)) (fill (type background)))
      (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "7"))))
  (symbol "LM2904" (extends "LM358")
    (property "Reference" "U" (at 0 5.08 0) (effects (font (size 1.27 1.27))))
    (property "Value" "LM2904" (at 0 -5.08 0) (effects (font (size 1.27 1.27))))))"#;

    fn words(items: &[Item]) -> Vec<String> {
        let own = items.iter().filter_map(|i| match &i.shape {
            Shape::Text(t) => Some(t.plain()),
            _ => None,
        });
        own.collect()
    }

    #[test]
    fn a_page_per_symbol() {
        assert!(is_symbols(LIB.as_bytes()));
        let s = symbols(LIB.as_bytes(), &Limits::default()).unwrap();
        let names: Vec<_> = s.sheets.iter().map(|s| &*s.name).collect();
        assert_eq!(names, ["LM358", "LM2904"]);
        let shown = words(&s.sheets[1].items);
        assert_eq!(shown, ["1", "UA", "LM2904", "7", "UB", "LM2904"]);
        // The second unit stands beside the first.
        let e = s.sheets[0].extents.unwrap();
        assert!(e.width() > 26.0 && e.width() < 40.0, "{e:?}");
        assert_eq!(s.pcb.unwrap().components, 2);
    }

    #[test]
    fn symbols_of_kicad_5() {
        let lib = "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n# R\n#\nDEF R R 0 0 N Y 1 F N\n\
                   F0 \"R\" 80 0 50 V V C CNN\nF1 \"R\" 0 0 50 V V C CNN\nF2 \"\" -70 0 50 V I C CNN\n\
                   ALIAS Rx\nDRAW\nS -40 -100 40 100 0 1 10 N\nX ~ 1 0 150 50 D 50 50 1 1 P\nENDDRAW\nENDDEF\n#End Library\n";
        let s = symbols(lib.as_bytes(), &Limits::default()).unwrap();
        let names: Vec<_> = s.sheets.iter().map(|s| &*s.name).collect();
        assert_eq!(names, ["R", "Rx"]);
        assert_eq!(words(&s.sheets[1].items), ["R", "Rx"]);
    }

    #[test]
    fn one_footprint() {
        let own = r#"(footprint "R_0603" (version 20240108) (generator "pcbnew") (layer "F.Cu")
            (fp_text reference "REF**" (at 0 -1.4) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
            (pad "1" smd roundrect (at -0.8 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25))
            (pad "2" smd roundrect (at 0.8 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)))"#;
        assert!(is_footprint(own.as_bytes()));
        let s = crate::pcb::scene(own.as_bytes(), &Limits::default()).unwrap();
        let info = s.pcb.unwrap();
        assert_eq!((info.components, s.counts.len() > 1), (1, true));
        assert_eq!(s.release.as_deref(), Some("KiCad 8"));
        let old = "(module R_0603 (layer F.Cu) (tedit 5B301BBD) (pad 1 smd rect (at 0 0) (size 1 1) (layers F.Cu)))";
        let s = crate::pcb::scene(old.as_bytes(), &Limits::default()).unwrap();
        assert_eq!(s.release.as_deref(), Some("KiCad 5"));
    }
}
