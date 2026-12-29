use super::*;

const GUIDE: &[u8] = include_bytes!("samples/guide.hlp");
const OLD: &[u8] = include_bytes!("samples/old.hlp");

/// 换成的书：每一章的网页，和目录。
fn pages(path: &Path, b: &[u8]) -> (Vec<String>, String, Vec<String>) {
    let source = Source::from_vec(path, b.to_vec());
    let d = Desk::new(&source).unwrap();
    assert!(!d.torn);
    let (book, told, _) = d.bind(source.path()).unwrap();
    let zip = specular_archive::Archive::from_bytes(book, Default::default()).unwrap();
    let mut pages = Vec::new();
    let mut toc = String::new();
    for (i, e) in zip.entries().iter().enumerate() {
        let text = || String::from_utf8(zip.read(i).unwrap().to_vec()).unwrap();
        if e.name.ends_with(".xhtml") && e.name.contains("/s") {
            pages.push(text());
        } else if e.name.ends_with(".ncx") || e.name.contains("nav") {
            toc += &text();
        }
    }
    (pages, toc, told)
}

#[test]
fn topics_links_and_pictures() {
    let (p, _, told) = pages(Path::new("guide.hlp"), GUIDE);
    // 没有标题的小注解接在前一章后面。
    assert_eq!(p.len(), 3);
    assert!(p[0].contains("Tension: how hard the machine pulls the thread."));
    assert!(p[0].contains("Café © 1995—done."));
    // 接到下一块去的几条都是全的。
    assert_eq!(
        p[0].matches(" of the needle and thread machine topic: ")
            .count(),
        14
    );
    assert_eq!(p[0].matches(".</span></p>").count(), 16);
    // 普通链接、弹出注解、宏、相关主题；别的文件里的不能点。
    assert!(p[0].contains("<a href=\"s1.xhtml#t2\"><span class=\"f3\">tables and tabs</span></a>"));
    assert!(p[0].contains("<a href=\"s0.xhtml#t1\"><span class=\"f2\">thread tension</span></a>"));
    assert!(p[0].contains("<a href=\"s2.xhtml#t3\"><span class=\"f0\">pictures</span></a>"));
    assert!(p[0].contains(">another file</span><span"));
    assert!(p[0].contains("Related topics</span>: <a href=\"s0.xhtml#t0\">Welcome</a> · <a"));
    // 表格三行合成一张。
    assert_eq!(p[1].matches("<table").count(), 1);
    assert_eq!(p[1].matches("<tr").count(), 3);
    assert_eq!(p[1].matches("class=\"t\"").count(), 5);
    assert!(p[1].contains("IF x &gt; 1 THEN</span><br/>"));
    // 图上两处能点的。
    assert!(p[2].contains("<a href=\"s1.xhtml#t2\" style=\"left:6.67%;top:15.00%;"));
    assert!(p[2].contains("<a href=\"s0.xhtml#t1\" style=\"left:53.33%;"));
    assert!(p[2].contains("float:right"));
    assert_eq!(told, [tf!("{n} 个嵌入对象未显示", n = 1)]);
}

#[test]
fn contents_beside_the_file() {
    let dir = std::env::temp_dir().join(format!("ariadne-hlp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Guide.HLP");
    std::fs::write(&path, GUIDE).unwrap();
    std::fs::write(dir.join("guide.cnt"), include_bytes!("samples/guide.cnt")).unwrap();
    let (p, toc, _) = pages(&path, GUIDE);
    std::fs::remove_dir_all(&dir).unwrap();
    // 目录里有的各成一章，按目录的次序。
    assert_eq!(p.len(), 4);
    assert!(p[1].contains("Tension: how hard"));
    assert!(p[2].contains("Pictures"));
    let at = |s: &str| toc.find(s).unwrap_or_else(|| panic!("{s}\n{toc}"));
    assert!(at("Getting started") < at("Welcome"));
    assert!(at("Words=meaning") < at("Pictures first"));
    assert!(at("Pictures first") < at("Tables"));
    assert!(!toc.contains("Elsewhere"));
}

#[test]
fn files_of_windows_3_0() {
    let (p, toc, told) = pages(Path::new("old.hlp"), OLD);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].matches("the needle and thread machine").count(), 144);
    assert!(
        p[0].contains("<a href=\"s1.xhtml#t1\"><span class=\"f3\">the second topic</span></a>")
    );
    assert!(p[1].contains("<h2>Second topic</h2>"));
    assert!(p[1].contains("<img src=\"images/0.png\""));
    assert!(toc.contains("Old guide") && toc.contains("Second topic"));
    assert!(told.is_empty());
}

#[test]
fn a_broken_one_keeps_what_came() {
    let source = Source::from_vec("a.hlp", GUIDE[..GUIDE.len() / 2].to_vec());
    // 目录在文件末尾，断了就没有了。
    assert!(Desk::new(&source).is_none());
    // 随便改坏哪里都不能崩。
    let mut b = GUIDE.to_vec();
    for i in (0..b.len()).step_by(7) {
        let was = std::mem::replace(&mut b[i], 0xFF);
        let source = Source::from_vec("a.hlp", b.clone());
        if let Some(d) = Desk::new(&source) {
            let _ = d.bind(source.path());
        }
        b[i] = was;
    }
}

#[test]
fn macros_are_read() {
    let of = |s: &str| call(s).unwrap();
    assert_eq!(
        of("JI(`a.hlp>main',`b, c')"),
        ("ji".into(), vec!["a.hlp>main".into(), "b, c".into()])
    );
    assert_eq!(of("JumpId(\"x\")").1, ["x"]);
    assert_eq!(of("IfThen(IsMark(1), Next())").1, ["IsMark(1)", "Next()"]);
    assert_eq!(hash(b"Main"), hash(b"MAIN"));
}
