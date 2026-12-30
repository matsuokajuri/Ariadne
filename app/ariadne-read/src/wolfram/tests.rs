use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;

use base64::Engine as _;
use specular_core::{CancelToken, Source};

use super::expr::{Ex, option, parse};
use super::*;

#[test]
fn expressions() {
    let p = |s: &str| parse(s).unwrap_or_else(|| panic!("{s}"));
    assert_eq!(
        p("{1, -2.5`, 3*^-2, \"a\\[Alpha]\\:4e2d\"}"),
        Ex::List(vec![
            Ex::Int(1),
            Ex::Real(-2.5),
            Ex::Real(0.03),
            Ex::Str("aα中".into()),
        ])
    );
    let e = p("f[x, a -> {1}, \"b\" :> (g[#2]& )](* 注 (* 释 *) *)");
    assert_eq!(option(e.args(), "a").unwrap().args().len(), 1);
    assert!(option(e.args(), "b").unwrap().is("Function"));
    assert_eq!(p("1/4").num(), Some(0.25));
    assert_eq!(
        p("GoldenRatio^(-1)").num().unwrap(),
        1.0 / 1.618_033_988_749_895
    );
    assert_eq!(p("2 Pi - 1").num(), Some(std::f64::consts::TAU - 1.0));
    assert_eq!(p("<|\"a\" -> 1, \"b\" -> 2|>").args().len(), 2);
    // 折开的长字符串，和照原样的换行。
    assert_eq!(p("\"ab\\\n  cd\"").str(), Some("abcd"));
    assert_eq!(p("\"\\<\\\nab\n  cd\\\n\\>\"").str(), Some("ab\n  cd"));
    // 老写法的盒子。
    let line = |s: &str| linear(&p(s), &CODE);
    assert_eq!(
        line("BoxData[\\(f[x_] := x\\^2 + 1\\)]"),
        "f[x_] := x^2 + 1"
    );
    assert_eq!(line("\\(\\(a + b\\)\\/2\\)"), "(a + b)/2");
    assert_eq!(
        line("\\(\\[Integral]\\_0\\%1 x \\[DifferentialD]x\\)"),
        "Subsuperscript[∫, 0, 1] x ⅆx"
    );
    assert_eq!(line("\\(\\@x\\)"), "Sqrt[x]");
    // 字符串里夹着的。
    assert_eq!(
        p(r#""v \!\(\*SubscriptBox[\"x\", \(a + 1\)]\) \!\(\*StyleBox[\"m\",FontSlant->\"Italic\"]\)!""#).str(),
        Some("v x_(a + 1) m!")
    );
    assert!(parse("f[1, {2").is_none());
    assert!(parse(&"{".repeat(100_000)).is_none());
}

#[test]
fn characters() {
    for (name, c) in [
        ("Alpha", "α"),
        ("EAcute", "é"),
        ("CapitalNTilde", "Ñ"),
        ("DoubleStruckCapitalR", "ℝ"),
        ("ScriptCapitalA", "𝒜"),
        ("ScriptE", "ℯ"),
        ("GothicCapitalB", "𝔅"),
        ("FormalX", "x"),
        ("Rule", "→"),
        ("LeftDoubleBracket", "⟦"),
        ("InvisibleTimes", ""),
        ("DoubleStruckOne", "𝟙"),
    ] {
        assert_eq!(chars::named(name).as_deref(), Some(c), "{name}");
    }
    assert_eq!(chars::named("Nonsense"), None);
    assert_eq!(chars::plain("a\u{f522}b\u{f74e}\u{f7bb}"), "a→bⅈ𝕏");
}

fn book(cells: &str) -> Arc<dyn Session> {
    let text = format!(
        "(* Content-type: application/vnd.wolfram.mathematica *)\n\n(*** Wolfram Notebook File ***)\n\
         (* Beginning of Notebook Content *)\nNotebook[{{\n{cells}\n}},\nWindowSize->{{808, 755}},\n\
         FrontEndVersion->\"13.0\"\n]\n(* End of Notebook Content *)\n"
    );
    let source = Arc::new(Source::from_vec("甲.nb", text.into_bytes()));
    crate::open(source).unwrap()
}

fn text(s: &dyn Session) -> String {
    let page = s.page_text(&CancelToken::new()).unwrap().unwrap();
    page.chars.iter().collect()
}

#[test]
fn words_code_and_results() {
    let s = book(
        r##"Cell[CellGroupData[{
Cell["\:5fae\:79ef\:5206", "Title"],
Cell[TextData[{"\[CapitalDelta] \:548c ", StyleBox["\:7c97", FontWeight->"Bold"], ", ",
  ButtonBox["\:7f51\:9875", BaseStyle->"Hyperlink", ButtonData->{URL["https://example.com/"], None}]}], "Text"],
Cell["\:7b2c\:4e00\:9879", "ItemNumbered"],
Cell[CellGroupData[{
Cell[BoxData[RowBox[{
  RowBox[{"f", "[", "x_", "]"}], ":=", RowBox[{"Module", "[",
   RowBox[{RowBox[{"{", "y", "}"}], ",", "\[IndentingNewLine]", RowBox[{"x", "+", "1"}]}], "]"}]}]], "Input",
 CellLabel->"In[3]:="],
Cell[BoxData[RowBox[{"{", RowBox[{"1", ",", "\"\<two\>\""}], "}"}]], "Output", CellLabel->"Out[3]="],
Cell[BoxData[TemplateBox[{"Power", "infy", "\"Infinite expression\"", 2, 3, 4, "x"}, "MessageTemplate"]], "Message"]
}, Open  ]]
}, Open  ]]"##,
    );
    let t = text(&*s);
    for w in [
        "微积分",
        "Δ 和 粗, 网页",
        "第一项",
        "In [3]:",
        "f[x_] := Module[{y},",
        "\n  x + 1]",
        "Out [3]:",
        "{1, two}",
        "Power::infy: Infinite expression",
    ] {
        assert!(t.contains(w), "{w}：{t}");
    }
    assert_eq!(&*s.contents().unwrap()[0].title, "微积分");
    let links = s
        .page_text(&CancelToken::new())
        .unwrap()
        .unwrap()
        .links
        .clone();
    assert_eq!(links.len(), 1);
    assert!(crate::missing(&*s, false).is_empty());
}

#[test]
fn formulas_become_mathml() {
    let e = parse(r#"RowBox[{SubsuperscriptBox["\[Integral]", "0", "1"], FractionBox["1", SqrtBox["x"]], RowBox[{"\[DifferentialD]", "x"}]}]"#).unwrap();
    let m = boxes::formula(&e, false);
    assert!(m.contains("<msubsup><mrow><mo>∫</mo></mrow><mrow><mn>0</mn></mrow><mrow><mn>1</mn></mrow></msubsup>"), "{m}");
    assert!(
        m.contains("<mfrac><mrow><mn>1</mn></mrow><mrow><msqrt>"),
        "{m}"
    );
    let e = parse(r#"TemplateBox[{"a", GridBox[{{"1", "2"}, {"3", "4"}}]}, "X", DisplayFunction->(RowBox[{"(", #2, ")", SuperscriptBox["", #]}]&)]"#).unwrap();
    let m = boxes::formula(&e, false);
    assert!(
        m.contains("<mtr><mtd><mn>3</mn></mtd><mtd><mn>4</mn></mtd></mtr>"),
        "{m}"
    );
    assert_eq!(linear(&e, &TEXT), "(1\t2\n3\t4)^a");
}

/// 照 `Compress` 的写法压一份。
fn packed(b: &[u8]) -> String {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(b"!boR").unwrap();
    z.write_all(b).unwrap();
    let s = base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap());
    let lines: Vec<&str> = s
        .as_bytes()
        .chunks(60)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    format!("CompressedData[\"\n1:{}\n\"]", lines.join("\\\n"))
}

fn sized(tag: u8, sizes: &[i32]) -> Vec<u8> {
    let mut b = vec![tag];
    b.extend((sizes.len() as i32).to_le_bytes());
    sizes.iter().for_each(|s| b.extend(s.to_le_bytes()));
    b
}

#[test]
fn plots_are_drawn() {
    let mut line = sized(b'e', &[50, 2]);
    for i in 0..50 {
        let x = f64::from(i) * 0.2;
        line.extend(x.to_le_bytes());
        line.extend(x.sin().to_le_bytes());
    }
    let plot = format!(
        "GraphicsBox[{{{{}}, {{}}, TagBox[{{RGBColor[0.368417, 0.506779, 0.709798], AbsoluteThickness[1.6], \
         LineBox[{}]}}, Annotation[#, \"x\"]& ]}}, AspectRatio->NCache[GoldenRatio^(-1), 0.618], \
         Axes->{{True, True}}, AxesLabel->{{None, FormBox[\"y\", TraditionalForm]}}, AxesOrigin->{{0, 0}}, \
         PlotRange->{{{{0, 10}}, {{-1, 1}}}}, PlotRangePadding->{{{{Scaled[0.02], Scaled[0.02]}}, {{Scaled[0.05], Scaled[0.05]}}}}, \
         ImageSize->400]",
        packed(&line)
    );
    let mut lost = 0;
    let svg = boxes::picture(&parse(&plot).unwrap(), &mut lost).unwrap();
    assert_eq!(lost, 0);
    assert!(
        svg.contains("stroke=\"#5e81b5\" stroke-width=\"1.60\""),
        "{svg}"
    );
    assert_eq!(svg.matches('L').count(), 49);
    for w in [">2<", ">10<", ">0.5<", ">-1.0<", ">y<"] {
        assert!(svg.contains(w), "{w}: {svg}");
    }
    // 点阵：字节的数组，记号不认识也读得出来。
    let mut image = sized(b'?', &[2, 3, 3]);
    image.extend([255, 0, 0, 0, 255, 0, 0, 0, 255].repeat(2));
    let raster = format!(
        "GraphicsBox[TagBox[RasterBox[{}, {{{{0, 2.}}, {{3., 0}}}}, {{0, 255}}, ColorFunction->RGBColor], \
         BoxForm`ImageTag[\"Byte\"]], ImageSize->{{3., 2.}}, PlotRange->{{{{0, 3.}}, {{0, 2.}}}}]",
        packed(&image)
    );
    let svg = boxes::picture(&parse(&raster).unwrap(), &mut lost).unwrap();
    assert!(svg.contains("data:image/png;base64,") && lost == 0, "{svg}");

    // 立体的。
    let mut pts = String::new();
    let mut faces = String::new();
    for i in 0..10 {
        for j in 0..10 {
            let (x, y) = (f64::from(i), f64::from(j));
            let _ = write!(pts, "{{{x}, {y}, {}}},", (x * 0.7).sin() * (y * 0.7).cos());
            if i < 9 && j < 9 {
                let k = i * 10 + j + 1;
                let _ = write!(faces, "{{{k}, {}, {}, {}}},", k + 1, k + 11, k + 10);
            }
        }
    }
    let solid = format!(
        "Graphics3DBox[GraphicsComplex3DBox[{{{}}}, {{RGBColor[1, 0.5, 0], EdgeForm[None], Polygon3DBox[{{{}}}]}}], \
         Axes->True, BoxRatios->{{1, 1, 0.4}}, ViewPoint->{{1.3, -2.4, 2.}}]",
        pts.trim_end_matches(','),
        faces.trim_end_matches(',')
    );
    let e = parse(&solid).unwrap();
    let svg = boxes::picture(&e, &mut lost).unwrap();
    assert!(svg.contains(">4<") && lost == 0);
    let s = book(&format!(
        "Cell[BoxData[{plot}], \"Output\"],\nCell[BoxData[{solid}], \"Output\"],\nCell[BoxData[{raster}], \"Output\"]"
    ));
    assert!(crate::missing(&*s, false).is_empty());
}

#[test]
fn what_needs_running_is_said() {
    let s = book(
        "Cell[BoxData[TagBox[StyleBox[DynamicModuleBox[{x = 1}, DynamicBox[Manipulate`ManipulateBoxes[1, x]]], \"Manipulate\"], Manipulate`InterpretManipulate[1]]], \"Output\"]",
    );
    assert_eq!(crate::missing(&*s, false).len(), 1);
    assert!(text(&*s).contains("Dynamic"));
    assert!(
        crate::open(Arc::new(Source::from_vec(
            "坏.nb",
            b"Notebook[{Cell[\"a\"".to_vec()
        )))
        .is_err()
    );
}
