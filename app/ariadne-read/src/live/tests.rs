use specular_core::CancelToken;

use super::*;

const PLAIN: &str = r##"%[text] # 温度
%[text] This is **bold** \[x\], see [there](internal:here) and $\\sin^2\_a${"altText": "sine"}.
%[text]{"align":"center"} $\\frac{1}{2}$
%[text] - one
%[text] - two \
%[text:table]
%[text] | a | b |
%[text] | --- | --- |
%[text] | 1 | 2 |
%[text:table]
%[text] ```matlabCodeExample
%[text] y = 2;
%[text] ```
%[text] ![pic](text:image:77aa)
%%
%[text:anchor:here] ## Part
C = 40; %[control:slider:67da]{"position":[5,7]}
for k = 1:2
    disp(k) %[output:0a0a]
end
x = [1 2] %[output:0b0b]
plot(x) %[output:0c0c]
error("a") %[output:0d0d] %[output:none]

%[appendix]{"version":"1.0"}
%---
%[metadata:view]
%   data: {"layout":"inline","rightPanelPercent":40}
%---
%[text:image:77aa]
%   data: {"height":1,"src":"data:image\/png;base64,iVBORw0KGgo=","width":1}
%---
%[control:slider:67da]
%   data: {"defaultValue":40,"label":"Slider"}
%---
%[output:0a0a]
%   data: {"dataType":"text","outputData":{"text":"1\n2\n","truncated":false}}
%---
%[output:0b0b]
%   data: {"dataType":"matrix","outputData":{"columns":2,"header":"1×2","name":"x","rows":1,"type":"double","value":[["1","2"]]}}
%---
%[output:0c0c]
%   data: {"dataType":"image","outputData":{"dataUri":"data:image\/png;base64,iVBORw0KGgo=","height":10,"width":10}}
%---
%[output:0d0d]
%   data: {"dataType":"error","outputData":{"errorType":"runtime","text":"a"}}
%---
"##;

#[test]
fn plain_text() {
    assert!(is_plain(PLAIN.as_bytes()));
    assert!(!is_plain(b"x = 1; % [text] no\n"));
    let c = plain::read(PLAIN);
    let kinds: Vec<&str> = c.iter().map(|c| c.kind.as_str()).collect();
    assert_eq!(kinds, ["markdown", "code", "code", "code", "code"]);
    let words = &c[0].source;
    for part in [
        "# 温度\n",
        "[there](#here) and $\\sin^2_a$.\n",
        "<div align=\"center\">\n\n$$\n\\frac{1}{2}\n$$\n\n</div>",
        "- one\n- two\n\n",
        "| 1 | 2 |\n",
        "```matlab\ny = 2;\n```\n",
        "![pic](attachment:77aa)",
        "\n***\n",
        "## <a id=\"here\"></a>Part\n",
    ] {
        assert!(words.contains(part), "{part}\n——\n{words}");
    }
    assert_eq!(c[0].outputs.len(), 1);
    // 循环里的结果在循环后面。
    assert_eq!(c[1].source, "C = 40;\nfor k = 1:2\n    disp(k)\nend");
    assert!(matches!(&c[1].outputs[..], [Output::Stream { text, .. }] if text == "1\n2\n"));
    assert_eq!(c[2].source, "x = [1 2]");
    let Output::Data { bundle, .. } = &c[2].outputs[0] else {
        panic!()
    };
    assert!(bundle[0].1.contains("x = 1×2") && bundle[0].1.contains("<td>1</td><td>2</td>"));
    assert!(matches!(&c[3].outputs[0], Output::Data { bundle, .. } if bundle[0].0 == "image/png"));
    assert!(matches!(&c[4].outputs[0], Output::Stream { name, .. } if name == "stderr"));
    assert!(matches!(&c[4].outputs[1], Output::Other(_)));
}

const DOC: &str = r##"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>
<w:p><w:pPr><w:pStyle w:val="title"/><w:jc w:val="center"/></w:pPr><w:r><w:t>标题 #1</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="text"/></w:pPr><w:r><w:t>a*b </w:t></w:r><w:r><w:rPr><w:b/><w:rFonts w:cs="monospace"/></w:rPr><w:t>code</w:t></w:r><w:customXml w:element="equation"><w:customXmlPr><w:attr w:name="displayStyle" w:val="false"/></w:customXmlPr><w:r><w:t><![CDATA[x<2]]></w:t></w:r></w:customXml><w:hyperlink r:id="rId2"><w:r><w:t>link</w:t></w:r></w:hyperlink><w:customXml w:element="image"><w:customXmlPr><w:attr w:name="relationshipId" w:val="rId1"/></w:customXmlPr></w:customXml></w:p>
<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>第一</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="code"/></w:pPr><w:r><w:t><![CDATA[x = 1
y = [1 2]]]></w:t></w:r></w:p>
<w:p><w:pPr><w:sectPr/></w:pPr></w:p>
<mc:AlternateContent><mc:Choice Requires="R2018b"><w:p><w:pPr><w:pStyle w:val="heading2"/></w:pPr><w:r><w:t>新</w:t></w:r></w:p></mc:Choice><mc:Fallback><w:p><w:r><w:t>旧</w:t></w:r></w:p></mc:Fallback></mc:AlternateContent>
<w:p><w:pPr><w:pStyle w:val="code"/></w:pPr><w:r><w:t>plot(x)</w:t></w:r></w:p>
</w:body></w:document>"##;

const OUT: &str = r##"<?xml version="1.0" encoding="UTF-8"?><embeddedOutputs><metaData/><outputArray type="array">
<element><type>variable</type><outputData><name>x</name><value>1</value><rows/><columns/></outputData><lineNumbers type="array"><element>0</element></lineNumbers></element>
<element><type>matrix</type><outputData><header/><name>y</name><varSize>1×2</varSize><rows>1</rows><columns>2</columns><varType/><value>     1     2
</value></outputData><lineNumbers type="array"><element>1</element></lineNumbers></element>
<element><type>figure</type><outputData><figureId>a</figureId><figureUri>data:image/png;base64,iVBORw0KGgo=</figureUri></outputData><lineNumbers type="array"><element>2</element></lineNumbers></element>
</outputArray><regionArray type="array"><element><region><regionNumber>0</regionNumber></region><startLine>0</startLine><endLine>1</endLine></element></regionArray></embeddedOutputs>"##;

fn mlx() -> Vec<u8> {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/a" TargetMode="External"/></Relationships>"#;
    specular_office::fixture::zip(&[
        ("matlab/document.xml", DOC.as_bytes()),
        ("matlab/output.xml", OUT.as_bytes()),
        ("matlab/_rels/document.xml.rels", rels.as_bytes()),
        ("media/image1.png", b"\x89PNG\r\n\x1a\n"),
    ])
}

#[test]
fn packed() {
    let c = opc::read(&mlx()).unwrap();
    let kinds: Vec<&str> = c.iter().map(|c| c.kind.as_str()).collect();
    assert_eq!(kinds, ["markdown", "code", "markdown", "code"]);
    let words = &c[0].source;
    for part in [
        "<div align=\"center\">\n\n# 标题 \\#1\n\n</div>",
        "a\\*b <b><code>code</code></b>$x<2$[link](<https://example.com/a>)![](attachment:p0)",
        "1. 第一\n",
    ] {
        assert!(words.contains(part), "{part}\n——\n{words}");
    }
    assert_eq!(c[0].outputs.len(), 1);
    assert_eq!(c[1].source, "x = 1\ny = [1 2]");
    let said = |o: &Output| match o {
        Output::Stream { text, .. } => text.clone(),
        _ => String::new(),
    };
    assert_eq!(said(&c[1].outputs[0]), "x = 1");
    assert_eq!(said(&c[1].outputs[1]), "y = 1×2\n     1     2");
    assert_eq!(c[2].source.trim(), "***\n\n\n### 新");
    assert!(matches!(&c[3].outputs[..], [Output::Data { .. }]));
}

#[test]
fn as_pages() {
    for (name, b) in [("a.mlx", mlx()), ("a.m", PLAIN.as_bytes().to_vec())] {
        let s = open(&Arc::new(Source::from_vec(name, b))).unwrap().unwrap();
        let text = s.page_text(&CancelToken::new()).unwrap().unwrap();
        let text: String = text.chars.iter().collect();
        assert!(text.contains("y = ") && !text.contains("In ["), "{text}");
    }
    assert!(
        open(&Arc::new(Source::from_vec("a.mlx", b"PK\x03\x04".to_vec())))
            .unwrap()
            .is_err()
    );
}
