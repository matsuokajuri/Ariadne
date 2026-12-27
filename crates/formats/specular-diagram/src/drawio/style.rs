//! Style strings: `name;key=value;…`, over the default styles of draw.io.

use std::collections::HashMap;

use specular_drawpage::Rgba;

use crate::colour;

/// What the names in a style string stand for (draw.io's own style sheet).
fn named(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "text" => &[
            ("fillColor", "none"),
            ("gradientColor", "none"),
            ("strokeColor", "none"),
            ("align", "left"),
            ("verticalAlign", "top"),
        ],
        "edgeLabel" => &[
            ("fillColor", "none"),
            ("gradientColor", "none"),
            ("strokeColor", "none"),
            ("align", "left"),
            ("verticalAlign", "top"),
            ("labelBackgroundColor", "default"),
            ("fontSize", "11"),
        ],
        "label" => &[
            ("fontStyle", "1"),
            ("align", "left"),
            ("verticalAlign", "middle"),
            ("spacing", "2"),
            ("spacingLeft", "52"),
            ("imageWidth", "42"),
            ("imageHeight", "42"),
            ("rounded", "1"),
        ],
        "icon" => &[
            ("align", "center"),
            ("imageAlign", "center"),
            ("verticalLabelPosition", "bottom"),
            ("verticalAlign", "top"),
            ("spacingTop", "6"),
            ("labelBackgroundColor", "default"),
            ("spacing", "0"),
            ("spacingLeft", "0"),
            ("fontStyle", "0"),
            ("imageWidth", "48"),
            ("imageHeight", "48"),
            ("rounded", "1"),
        ],
        "swimlane" => &[
            ("shape", "swimlane"),
            ("fontSize", "12"),
            ("fontStyle", "1"),
            ("startSize", "23"),
        ],
        "group" => &[
            ("verticalAlign", "top"),
            ("fillColor", "none"),
            ("strokeColor", "none"),
            ("gradientColor", "none"),
        ],
        "ellipse" => &[("shape", "ellipse"), ("perimeter", "ellipsePerimeter")],
        "rhombus" => &[("shape", "rhombus"), ("perimeter", "rhombusPerimeter")],
        "triangle" => &[("shape", "triangle"), ("perimeter", "trianglePerimeter")],
        "line" => &[
            ("shape", "line"),
            ("strokeWidth", "4"),
            ("labelBackgroundColor", "default"),
            ("verticalAlign", "top"),
            ("spacingTop", "8"),
        ],
        "image" | "roundImage" | "rhombusImage" => &[
            ("shape", "image"),
            ("labelBackgroundColor", "default"),
            ("verticalAlign", "top"),
            ("verticalLabelPosition", "bottom"),
        ],
        "arrow" => &[
            ("shape", "arrow"),
            ("edgeStyle", "none"),
            ("fillColor", "default"),
        ],
        "gray" | "plain-gray" => &[
            ("gradientColor", "#B3B3B3"),
            ("fillColor", "#F5F5F5"),
            ("strokeColor", "#666666"),
        ],
        "blue" | "plain-blue" => &[
            ("gradientColor", "#7EA6E0"),
            ("fillColor", "#DAE8FC"),
            ("strokeColor", "#6C8EBF"),
        ],
        "green" | "plain-green" => &[
            ("gradientColor", "#97D077"),
            ("fillColor", "#D5E8D4"),
            ("strokeColor", "#82B366"),
        ],
        "turquoise" | "plain-turquoise" => &[
            ("gradientColor", "#67AB9F"),
            ("fillColor", "#D5E8D4"),
            ("strokeColor", "#6A9153"),
        ],
        "yellow" | "plain-yellow" => &[
            ("gradientColor", "#FFD966"),
            ("fillColor", "#FFF2CC"),
            ("strokeColor", "#D6B656"),
        ],
        "orange" | "plain-orange" => &[
            ("gradientColor", "#FFA500"),
            ("fillColor", "#FFCD28"),
            ("strokeColor", "#D79B00"),
        ],
        "red" | "plain-red" => &[
            ("gradientColor", "#EA6B66"),
            ("fillColor", "#F8CECC"),
            ("strokeColor", "#B85450"),
        ],
        "pink" | "plain-pink" => &[
            ("gradientColor", "#B5739D"),
            ("fillColor", "#E6D0DE"),
            ("strokeColor", "#996185"),
        ],
        "purple" | "plain-purple" => &[
            ("gradientColor", "#8C6C9C"),
            ("fillColor", "#E1D5E7"),
            ("strokeColor", "#9673A6"),
        ],
        _ => &[],
    }
}

/// A style string's keys, the later ones over the earlier.
pub(super) struct Style<'a> {
    map: HashMap<&'a str, &'a str>,
}

impl<'a> Style<'a> {
    pub(super) fn parse(s: &'a str, edge: bool) -> Style<'a> {
        let mut map: HashMap<&'a str, &'a str> = HashMap::new();
        if edge {
            map.extend([
                ("shape", "connector"),
                ("labelBackgroundColor", "default"),
                ("endArrow", "classic"),
                ("fontSize", "11"),
                ("rounded", "1"),
            ]);
        }
        for part in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            match part.split_once('=') {
                Some((k, v)) => {
                    map.insert(k, v);
                }
                None => map.extend(named(part).iter().copied()),
            }
        }
        Style { map }
    }

    pub(super) fn get(&self, k: &str) -> Option<&'a str> {
        self.map.get(k).copied().filter(|v| !v.is_empty())
    }

    pub(super) fn num(&self, k: &str, default: f64) -> f64 {
        self.get(k)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }

    /// Set to 1.
    pub(super) fn flag(&self, k: &str) -> bool {
        self.get(k) == Some("1")
    }

    /// Set to 0.
    pub(super) fn off(&self, k: &str) -> bool {
        self.get(k) == Some("0")
    }

    pub(super) fn shape(&self) -> &'a str {
        self.get("shape").unwrap_or("label")
    }

    /// A colour key: `None` for none, `default` when unset, "default" or not readable.
    pub(super) fn colour(&self, k: &str, default: Option<Rgba>) -> Option<Rgba> {
        match self.get(k) {
            None | Some("default") => default,
            Some("none" | "transparent") => None,
            Some(v) => colour(v).or(default),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_keys() {
        let s = Style::parse("ellipse;whiteSpace=wrap;fillColor=none;", false);
        assert_eq!(s.shape(), "ellipse");
        let one = Some([1, 1, 1, 255]);
        assert_eq!(s.colour("fillColor", one), None);
        assert_eq!(s.colour("strokeColor", one), one);
        // Names count where they stand: what follows them wins.
        let s = Style::parse("fontSize=9;swimlane;startSize=40;", false);
        assert_eq!(
            (s.num("fontSize", 0.0), s.num("startSize", 0.0)),
            (12.0, 40.0)
        );
        // Unknown names change nothing.
        assert_eq!(Style::parse("rounded;html=1", false).shape(), "label");
        assert_eq!(Style::parse("", true).get("endArrow"), Some("classic"));
    }
}
