use super::*;

const NS: &str = r#"xmlns:uof="http://schemas.uof.org/cn/2003/uof" xmlns:表="http://schemas.uof.org/cn/2003/uof-spreadsheet" xmlns:演="http://schemas.uof.org/cn/2003/uof-slideshow" xmlns:字="http://schemas.uof.org/cn/2003/uof-wordproc" xmlns:图="http://schemas.uof.org/cn/2003/graph""#;
const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn whole(kind: &str, body: &str) -> String {
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?><uof:UOF {NS} uof:language="cn" uof:version="1.0" uof:mimetype="vnd.uof.{kind}">
<uof:链接集><uof:超级链接 uof:标识符="hl1" uof:链源="r2" uof:目标="https://example.com/a?b=1&amp;c=2" uof:提示="去看"/></uof:链接集>
<uof:对象集>
 <uof:其他对象 uof:标识符="pic1" uof:内嵌="true" uof:公共类型="png"><uof:数据>{DOT}</uof:数据></uof:其他对象>
 <图:图形 图:标识符="g1" 图:层次="1" 图:其他对象="pic1"/>
 <图:图形 图:标识符="g2" 图:层次="2"><图:预定义图形><图:类别>16</图:类别><图:名称>Rounded Rectangle</图:名称><图:属性><图:填充><图:渐变 图:起始色="#ff0000" 图:终止色="#0000ff" 图:种子类型="linear" 图:渐变方向="90"/></图:填充><图:线颜色>#00ff00</图:线颜色><图:线粗细>0.1</图:线粗细><图:线型>dash</图:线型><图:宽度>4</图:宽度><图:高度>2</图:高度><图:旋转角度>30</图:旋转角度></图:属性></图:预定义图形><图:文本内容 图:文本框="false" 图:左边距="0.2" 图:垂直对齐="middle"><字:段落><字:句><字:文本串>框里的字</字:文本串></字:句></字:段落></图:文本内容></图:图形>
 <图:图形 图:标识符="g3"><图:预定义图形><图:类别>62</图:类别><图:名称>Arrow</图:名称><图:属性><图:线颜色>#123456</图:线颜色><图:后端箭头 图:式样="stealth" 图:大小="9"/><图:宽度>3</图:宽度><图:高度>1</图:高度></图:属性></图:预定义图形><图:翻转 图:方向="y"/></图:图形>
 <图:图形 图:标识符="g4"><图:预定义图形><图:类别>999</图:类别><图:名称>Whatever</图:名称><图:属性><图:宽度>1</图:宽度><图:高度>1</图:高度><图:填充><图:颜色>#abcdef</图:颜色></图:填充></图:属性></图:预定义图形></图:图形>
 <图:图形 图:标识符="g5" 图:组合列表="g3,g4"/>
</uof:对象集>
<uof:式样集><uof:字体集><uof:默认字体 uof:ascii="f1" uof:fareast="f2"/><uof:字体声明 uof:标识符="f1" uof:名称="Arial"/><uof:字体声明 uof:标识符="f2" uof:名称="仿宋"/></uof:字体集>
<uof:自动编号集><字:自动编号 字:标识符="n1"><字:级别 字:级别值="1"><字:编号格式>chinese-counting</字:编号格式><字:编号格式表示>第%1条</字:编号格式表示><字:缩进><字:左><字:绝对 字:值="1"/></字:左><字:首行><字:绝对 字:值="-1"/></字:首行></字:缩进></字:级别><字:级别 字:级别值="2"><字:编号格式>decimal</字:编号格式><字:编号格式表示>%1.%2)</字:编号格式表示></字:级别></字:自动编号></uof:自动编号集>
<uof:句式样 字:标识符="s1" 字:名称="强调"><字:粗体 字:值="true"/></uof:句式样>
<uof:段落式样 字:标识符="p0" 字:名称="正文" 字:类型="default"><字:句属性><字:字体 字:字号="12"/></字:句属性></uof:段落式样>
<uof:段落式样 字:标识符="p1" 字:名称="标题 1" 字:类型="auto" 字:基式样引用="p0"><字:对齐 字:水平对齐="center"/><字:句属性><字:字体 字:字号="22"/></字:句属性></uof:段落式样>
<uof:单元格式样 表:标识符="c0" 表:名称="常规" 表:类型="default"><表:字体格式><字:字体 字:字号="11" 字:中文字体引用="f2"/></表:字体格式></uof:单元格式样>
<uof:单元格式样 表:标识符="c1" 表:名称="钱" 表:类型="auto"><表:字体格式><字:字体 字:字号="11" 字:颜色="#ff0000"/><字:粗体 字:值="true"/></表:字体格式><表:对齐格式><表:水平对齐方式>center</表:水平对齐方式><表:自动换行 表:值="true"/></表:对齐格式><表:数字格式 表:分类名称="currency" 表:格式码="￥#,##0.0"/><表:边框><uof:下 uof:类型="double" uof:宽度="0.05" uof:颜色="#0000ff"/></表:边框><表:填充><图:颜色>#ffff00</图:颜色></表:填充></uof:单元格式样>
</uof:式样集>{body}</uof:UOF>"##
    )
}

fn part(p: &Package, name: &str) -> String {
    p.text(name).unwrap_or_else(|| panic!("{name}"))
}

const WORDS: &str = r##"<uof:文字处理><字:公用处理规则><字:文档设置><字:度量单位>cm</字:度量单位></字:文档设置><字:用户集><字:用户 字:标识符="u1" 字:姓名="张三"/></字:用户集><字:修订信息集><字:修订信息 字:标识符="v1" 字:作者="u1" 字:日期="2011-02-03T04:05:06"/></字:修订信息集><字:批注集><字:批注 字:区域引用="cm1" 字:作者="u1" 字:日期="2011-02-03T04:05:06"><字:段落><字:句><字:文本串>批一句</字:文本串></字:句></字:段落></字:批注></字:批注集></字:公用处理规则>
<字:主体><字:分节 字:名称="节1"><字:节属性><字:页边距 uof:上="3" uof:下="2" uof:左="2.5" uof:右="2"/><字:纸张 uof:宽度="21" uof:高度="29.7"/><字:纸张方向>portrait</字:纸张方向><字:页眉位置 字:距边界="1"/><字:页眉><字:奇数页页眉><字:段落><字:句><字:文本串>眉批</字:文本串></字:句></字:段落></字:奇数页页眉></字:页眉><字:页脚><字:奇数页页脚><字:段落><字:域开始 字:类型="page"/><字:域代码><字:段落><字:句><字:文本串>PAGE</字:文本串></字:句></字:段落></字:域代码><字:句><字:文本串>7</字:文本串></字:句><字:域结束/></字:段落></字:奇数页页脚></字:页脚></字:节属性></字:分节>
<字:段落><字:段落属性 字:式样引用="p1"><字:大纲级别>1</字:大纲级别></字:段落属性><字:句><字:文本串>第一章</字:文本串></字:句></字:段落>
<字:段落><字:段落属性><字:缩进><字:首行><字:相对 字:值="2"/></字:首行></字:缩进><字:行距 字:类型="multi-lines" 字:值="1.5"/><字:段间距><字:段前距><字:绝对值 字:值="0.5"/></字:段前距></字:段间距></字:段落属性><字:句><字:句属性 字:式样引用="s1"><字:字体 字:字号="14" 字:颜色="#112233" 字:西文字体引用="f1" 字:中文字体引用="f2"/><字:斜体 字:值="true"/><字:下划线 字:类型="double" 字:颜色="#ff0000"/></字:句属性><字:文本串>重  点</字:文本串></字:句><字:句><字:区域开始 字:标识符="r2" 字:类型="hyperlink"/></字:句><字:句><字:文本串>链接</字:文本串></字:句><字:句><字:区域结束 字:标识符引用="r2"/><字:区域开始 字:标识符="cm1" 字:类型="annotation"/><字:文本串>有批注</字:文本串><字:区域结束 字:标识符引用="cm1"/><字:脚注><字:段落><字:句><字:文本串>脚下的话</字:文本串></字:句></字:段落></字:脚注></字:句><字:修订开始 字:标识符="x1" 字:类型="delete" 字:修订信息引用="v1"/><字:句><字:文本串>删掉的</字:文本串></字:句><字:修订结束 字:开始标识引用="x1"/><字:句><字:文本串>前页</字:文本串><字:分页符/><字:文本串>后页</字:文本串></字:句></字:段落>
<字:段落><字:段落属性><字:自动编号信息 字:编号引用="n1" 字:编号级别="1"/></字:段落属性><字:句><字:文本串>总则</字:文本串></字:句></字:段落>
<字:段落><字:段落属性><字:自动编号信息 字:编号引用="n1" 字:编号级别="2"/></字:段落属性><字:句><字:文本串>细则</字:文本串></字:句></字:段落>
<字:文字表 字:类型="table"><字:文字表属性><字:宽度 字:绝对宽度="9"/><字:对齐>center</字:对齐><字:边框><uof:左 uof:类型="single" uof:宽度="0.02" uof:颜色="#0000ff"/><uof:上 uof:类型="single" uof:宽度="0.02"/><uof:右 uof:类型="single" uof:宽度="0.02"/><uof:下 uof:类型="single" uof:宽度="0.02"/></字:边框><字:列宽集><字:列宽>3</字:列宽><字:列宽>3</字:列宽><字:列宽>3</字:列宽></字:列宽集></字:文字表属性>
<字:行><字:表行属性><字:高度 字:固定值="1"/><字:表头行 字:值="true"/></字:表行属性><字:单元格><字:单元格属性><字:跨行 字:值="2"/><字:填充><图:颜色>#cccccc</图:颜色></字:填充></字:单元格属性><字:段落><字:句><字:文本串>竖着</字:文本串></字:句></字:段落></字:单元格><字:单元格><字:单元格属性><字:跨列 字:值="2"/></字:单元格属性><字:段落><字:句><字:文本串>横着</字:文本串></字:句></字:段落></字:单元格></字:行>
<字:行><字:单元格><字:段落><字:句><字:文本串>乙</字:文本串></字:句></字:段落></字:单元格><字:单元格><字:段落><字:句><字:文本串>丙</字:文本串></字:句></字:段落></字:单元格></字:行></字:文字表>
<字:段落><字:句><字:锚点 字:标识符="a1" 字:类型="inline"><字:锚点属性><字:宽度>2</字:宽度><字:高度>1</字:高度></字:锚点属性><字:图形 字:图形引用="g1"/></字:锚点></字:句><字:句><字:锚点 字:标识符="a2" 字:类型="normal"><字:锚点属性><字:宽度>4</字:宽度><字:高度>2</字:高度><字:位置><字:水平 字:相对于="page"><字:绝对 字:值="5"/></字:水平><字:垂直 字:相对于="paragraph"><字:相对 字:参考点="top"/></字:垂直></字:位置><字:绕排 字:绕排方式="square" 字:环绕文字="both"/></字:锚点属性><字:图形 字:图形引用="g2"/></字:锚点></字:句></字:段落>
</字:主体></uof:文字处理>"##;

#[test]
fn a_document() {
    let x = whole("text", WORDS);
    assert!(sniff(x.as_bytes()) && !is_sheet(x.as_bytes()));
    let p = convert(x.as_bytes()).unwrap();
    assert!(p.lacks.is_empty(), "{:?}", p.lacks);
    let d = part(&p, "word/document.xml");
    // 标题居中、二十二号；重点又粗又斜。
    let run = |w: &str| {
        let at = d
            .find(&format!(">{w}<"))
            .unwrap_or_else(|| panic!("{w} {d}"));
        d[d[..at].rfind("<r>").unwrap()..at].to_owned()
    };
    let head = &d[..d.find(">第一章<").unwrap()];
    assert!(head.contains("<jc val=\"center\"/>"), "{head}");
    assert!(
        run("第一章").contains("<sz val=\"44\"/>"),
        "{}",
        run("第一章")
    );
    let r = run("重");
    for w in [
        "<b val=\"1\"/>",
        "<i val=\"1\"/>",
        "112233",
        "Arial",
        "仿宋",
        "<sz val=\"28\"/>",
        "double",
        "FF0000",
    ] {
        assert!(r.contains(w), "{w}：{r}");
    }
    assert!(d.contains("firstLine=\"480\""), "两个字，每个十二点：{d}");
    assert!(
        d.contains("https://example.com/a?b=1&amp;c=2")
            || p.names().any(|n| n.contains("document.xml.rels"))
    );
    assert!(part(&p, "word/footnotes.xml").contains("脚下的话"));
    let notes = part(&p, "word/comments.xml");
    assert!(
        notes.contains("批一句") && notes.contains("张三"),
        "{notes}"
    );
    assert!(d.contains("删掉的") && d.contains("<del "), "{d}");
    // 分页符以后另起一页。
    let after = &d[d.find("前页").unwrap()..d.find("后页").unwrap()];
    assert!(
        after.contains("pageBreakBefore") || after.contains("type=\"page\""),
        "{after}"
    );
    // 编号：第一条、1.1)。
    let list = part(&p, "word/numbering.xml");
    assert!(list.contains("第%1条") && list.contains("%1.%2)"), "{list}");
    assert!(list.contains("chineseCounting"), "{list}");
    assert_eq!(d.matches("<numPr>").count(), 2, "{d}");
    // 表格：第一格往下占两行，第二格往右占两列。
    assert!(
        d.contains("<gridSpan val=\"2\"/>") && d.contains("vMerge"),
        "{d}"
    );
    assert!(d.contains("CCCCCC") && d.contains("0000FF"), "{d}");
    // 图片跟着字走；圆角矩形转了三十度。
    assert!(
        d.contains("<inline>") && p.names().any(|n| n.contains("media/")),
        "{d}"
    );
    for w in [
        "prst=\"roundRect\"",
        "rot=\"1800000\"",
        "框里的字",
        "gradFill",
        "<positionH relativeFrom=\"page\"><posOffset>1800000<",
    ] {
        assert!(d.contains(w), "{w}：{d}");
    }
    // 版面：页眉离纸边一厘米，正文离纸边三厘米。
    assert!(
        d.contains(
            "<pgMar top=\"1701\" right=\"1134\" bottom=\"1134\" left=\"1417\" header=\"567\""
        ),
        "{d}"
    );
    let all: String = p
        .names()
        .filter(|n| n.contains("header") || n.contains("footer"))
        .filter_map(|n| p.text(n))
        .collect();
    assert!(
        all.contains("眉批") && all.contains("PAGE") && !all.contains(">7<"),
        "{all}"
    );
}

const SHOW: &str = r##"<uof:演示文稿><演:公用处理规则><演:度量单位>pt</演:度量单位><演:页面设置集><演:页面设置 演:标识符="ps1"><演:纸张 uof:宽度="960" uof:高度="540"/></演:页面设置></演:页面设置集></演:公用处理规则><演:主体>
<演:母版集><演:母版 演:标识符="m1" 演:类型="slide" 演:页面设置引用="ps1"><uof:锚点 uof:x坐标="10" uof:y坐标="20" uof:宽度="30" uof:高度="40" uof:图形引用="g1"/><uof:锚点 uof:x坐标="0" uof:y坐标="0" uof:宽度="100" uof:高度="40" uof:图形引用="g2" uof:占位符="title"/><演:背景><图:颜色>#ddeeff</图:颜色></演:背景></演:母版></演:母版集>
<演:幻灯片集><演:幻灯片 演:标识符="s1" 演:名称="封面" 演:母版引用="m1" 演:显示="true"><uof:锚点 uof:x坐标="100" uof:y坐标="100" uof:宽度="400" uof:高度="80" uof:图形引用="g2" uof:占位符="title"/><uof:锚点 uof:x坐标="500" uof:y坐标="300" uof:宽度="90" uof:高度="30" uof:图形引用="g5"/><演:幻灯片备注><uof:锚点 uof:图形引用="g2" uof:占位符="notes"/></演:幻灯片备注></演:幻灯片><演:幻灯片 演:标识符="s2" 演:母版引用="m1" 演:显示="false" 演:显示背景对象="false"><演:背景><图:颜色>#000000</图:颜色></演:背景></演:幻灯片></演:幻灯片集></演:主体></uof:演示文稿>"##;

#[test]
fn slides() {
    let p = convert(whole("presentation", SHOW).as_bytes()).unwrap();
    // 认不出来的形状要说。
    assert_eq!(p.lacks.len(), 1, "{:?}", p.lacks);
    let one = part(&p, "ppt/slides/slide1.xml");
    let two = part(&p, "ppt/slides/slide2.xml");
    assert!(one.contains("cx=\"12192000\" cy=\"6858000\""), "{one}");
    assert!(
        one.contains("DDEEFF") && one.contains("框里的字") && one.contains("<pic>"),
        "{one}"
    );
    assert_eq!(one.matches("框里的字").count(), 1, "母版的占位符不显示");
    // 组合：线和方块都在三十点高的框里，线从左下往右上。
    assert!(
        one.contains("prst=\"line\"")
            && one.contains("flipV=\"1\"")
            && one.contains("tailEnd type=\"stealth\""),
        "{one}"
    );
    assert!(
        two.contains("show=\"0\"") && two.contains("000000") && !two.contains("<pic>"),
        "{two}"
    );
    assert!(part(&p, "ppt/notesSlides/notesSlide1.xml").contains("框里的字"));
}

const CELLS: &str = r##"<uof:电子表格><表:公用处理规则><表:度量单位>cm</表:度量单位></表:公用处理规则><表:主体>
<表:工作表 表:标识符="t1" 表:名称="账 本" 表:隐藏="false"><表:工作表内容 表:缺省行高="0.5" 表:缺省列宽="2">
<表:列 表:列号="1" 表:列宽="4"/><表:列 表:列号="2" 表:列宽="70.5" 表:跨度="2" 表:隐藏="true"/>
<表:行 表:行号="1" 表:行高="28.35"><表:单元格 表:列号="1" 表:式样引用="c1" 表:合并列数="1"><表:数据 表:数据类型="text"><字:句><字:文本串>名</字:文本串></字:句><字:句><字:句属性><字:粗体 字:值="true"/></字:句属性><字:文本串>称</字:文本串></字:句></表:数据></表:单元格><表:单元格 表:列号="3"><表:数据 表:数据类型="text"><字:句><字:文本串>钱数</字:文本串></字:句></表:数据></表:单元格></表:行>
<表:行 表:行号="3"><表:单元格 表:列号="1" 表:超链接引用="hl1"><表:数据 表:数据类型="date" 表:数据数值="2024-02-29"/></表:单元格><表:单元格 表:列号="3" 表:式样引用="c1"><表:数据 表:数据类型="number" 表:数据数值="12.5"><字:句><字:文本串>￥12.5</字:文本串></字:句><表:公式>=SUM(A1:B2)*2</表:公式></表:数据></表:单元格><表:单元格><表:数据 表:数据类型="boolean" 表:数据数值="true"/></表:单元格></表:行>
<uof:锚点 uof:x坐标="1" uof:y坐标="2" uof:宽度="3" uof:高度="4" uof:图形引用="g1"/><uof:锚点 uof:x坐标="1" uof:y坐标="2" uof:宽度="3" uof:高度="4" uof:图形引用="g2"/>
<表:图表 表:类型="column" 表:子类型="column_stacked" 表:x坐标="5" 表:y坐标="1" 表:宽度="8" 表:高度="6"><表:图例 表:位置="bottom"/><表:数据源 表:数据区域="账 本!$A$1:$C$3" 表:系列产生="col"/><表:标题集><表:标题 表:名称="收支" 表:位置="chart"/></表:标题集></表:图表>
</表:工作表内容></表:工作表><表:工作表 表:名称="藏" 表:隐藏="true"><表:工作表内容/></表:工作表></表:主体></uof:电子表格>"##;

#[test]
fn cells_and_charts() {
    let x = whole("spreadsheet", CELLS);
    assert!(is_sheet(x.as_bytes()));
    assert!(is_sheet(
        x.replace("uof:mimetype", "uof:other")
            .replace("vnd.uof.", "")
            .as_bytes()
    ));
    let p = convert(x.as_bytes()).unwrap();
    assert!(p.lacks.is_empty(), "{:?}", p.lacks);
    let s = part(&p, "xl/worksheets/sheet0.xml");
    for w in [
        "<row r=\"1\" ht=\"28.35\">",
        "<mergeCell ref=\"A1:B1\"/>",
        "<v>45351</v>",
        "<f>SUM(A1:B2)*2</f><v>12.5</v>",
        "<c r=\"D3\" s=\"0\" t=\"b\">",
        "web=\"https://example.com/a?b=1&amp;c=2\"",
        "points=\"70.5\"",
        "max=\"3\" hidden=\"1\"",
        "<rPr>",
    ] {
        assert!(s.contains(w), "{w}：{s}");
    }
    let st = part(&p, "xl/styles.xml");
    for w in [
        "￥#,##0.0",
        "FFFFFF00",
        "style=\"double\"",
        "horizontal=\"center\"",
        "仿宋",
    ] {
        assert!(st.contains(w), "{w}：{st}");
    }
    let c = part(&p, "xl/charts/chart1.xml");
    assert!(
        c.contains("<f>'账 本'!$C$2:$C$3</f>") && c.contains("收支") && c.contains("stacked"),
        "{c}"
    );
    let d = part(&p, "xl/drawings/drawing0.xml");
    assert!(
        d.contains("roundRect")
            && d.contains("<pic>")
            && d.contains("<pos x=\"360000\" y=\"720000\"/>"),
        "{d}"
    );
    assert!(part(&p, "xl/workbook.xml").contains("name=\"藏\" state=\"hidden\""));
    // 表格那边读得进去。
    assert!(crate::office::xlsx::read(p).is_some());
}

#[test]
fn values_and_paths() {
    let f = |s: &str| cells::moment(s).map(|v| (v * 1e6).round() / 1e6);
    assert_eq!(f("2024-02-29T18:00:00"), Some(45351.75));
    assert_eq!(f("PT36H30M00S"), Some(1.520_833));
    assert_eq!(f("06:00"), Some(0.25));
    assert_eq!((f("2024-13-01"), f("x"), f("")), (None, None, None));
    assert_eq!(
        flat::text(" a  b c\t<"),
        "<text:s text:c=\"1\"/>a<text:s text:c=\"2\"/>b c<text:tab/>&lt;"
    );
    let (d, v) = flat::art::path_of("0,0 10,0 10,20").unwrap();
    assert_eq!(
        (d.as_str(), v),
        ("M0 0 L10 0 L10 20", (0.0, 0.0, 10.0, 20.0))
    );
    assert!(flat::art::path_of("").is_none() && flat::art::path_of("1 2").is_none());
}

#[test]
fn damage_and_the_second_edition() {
    let x = whole("text", WORDS);
    for n in (0..x.len()).step_by(997).filter(|n| x.is_char_boundary(*n)) {
        drop(convert(&x.as_bytes()[..n]));
    }
    // 互相引用的组合、式样不会没完没了。
    let y = whole("presentation", SHOW)
        .replace("图:组合列表=\"g3,g4\"", "图:组合列表=\"g5,g5\"")
        .replace("字:基式样引用=\"p0\"", "字:基式样引用=\"p1\"");
    assert!(convert(y.as_bytes()).is_ok());
    let z = second();
    assert!(sniff(&z) && !is_sheet(&z));
    assert!(convert(&z).is_err());
}

fn second() -> Vec<u8> {
    specular_office::fixture::zip(&[("uof.xml", b"<a/>"), ("content.xml", b"<b/>")])
}
