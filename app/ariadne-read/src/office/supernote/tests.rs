use super::*;

#[test]
fn runs_join() {
    // 颜色 0x61 的 3 点；接着两对同色的合成一段：1 + 1 + (1 << 7)。
    let b = [0x61, 2, 0x62, 0x80, 0x62, 1, 0x61, 0x80, 0x65, 0];
    let own = runs(&b, 3 + 130 + 128 + 1, false, false).unwrap();
    assert_eq!(own[..3], [0; 3]);
    assert!(own[3..133].iter().all(|v| *v == CLEAR));
    assert!(own[133..261].iter().all(|v| *v == 0));
    assert_eq!(own[261], 0xFE);
    // 末尾的，取放得下的最长一段。
    let own = runs(&[0x61, 9, 0x62, 0x82], 30, true, false).unwrap();
    assert_eq!(own.iter().filter(|v| **v == CLEAR).count(), 20);
    assert!(runs(&[0x61, 1], 100, false, false).is_none());
}

/// 一个图层：从第 `skip` 点起黑 `n` 点。
fn layer(skip: usize, n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let left = 1404 * 1872 - skip - n;
    for (code, mut n) in [(0x62u8, skip), (0x61, n), (0x62, left)] {
        while n > 0 {
            let one = match n {
                0x4000.. => 0x4000,
                n => n.min(128),
            };
            out.extend([code, if one == 0x4000 { 0xFF } else { one as u8 - 1 }]);
            n -= one;
        }
    }
    out
}

fn note() -> Vec<u8> {
    let mut b = b"noteSN_FILE_VER_20210010".to_vec();
    let mut put = |own: &[u8]| {
        let at = b.len();
        b.extend((own.len() as u32).to_le_bytes());
        b.extend(own);
        at
    };
    let head = put(b"<APPLY_EQUIPMENT:N6><FILE_ID:x>");
    let layers = [layer(0, 10), layer(5, 10)].map(|l| {
        let at = put(&l);
        put(format!("<LAYERPROTOCOL:RATTA_RLE><LAYERBITMAP:{at}>").as_bytes())
    });
    let text = base64::engine::general_purpose::STANDARD
        .encode(r#"{"elements":[{"type":"Raw"},{"type":"Text","label":"hello"}]}"#);
    let text = put(text.as_bytes());
    let info = r##"[{"layerId"#1,"isVisible"#false},{"layerId"#0,"isBackgroundLayer"#false,"isVisible"#true}]"##;
    let mut page = |more: &str| {
        let own = format!(
            "<PAGESTYLE:none><LAYERSEQ:LAYER1,MAINLAYER>{more}<MAINLAYER:{}><LAYER1:{}><RECOGNTEXT:{text}>",
            layers[0], layers[1]
        );
        put(own.as_bytes())
    };
    let (one, two) = (
        page(""),
        page(&format!("<LAYERINFO:{info}><ORIENTATION:1090>")),
    );
    let foot = format!("<FILE_FEATURE:{head}><PAGE2:{two}><PAGE1:{one}>");
    let at = put(foot.as_bytes());
    b.extend((at as u32).to_le_bytes());
    b
}

#[test]
fn layers_stack() {
    let b = note();
    assert!(sniff(&b));
    let source = Arc::new(Source::from_vec("a.note", b.clone()));
    let book = load(&source).unwrap();
    assert_eq!((book.count(), book.raw(1).as_deref()), (2, Some("hello")));
    let dark = |n: u32| {
        let own = book.compose(n, &CancelToken::default()).unwrap().0;
        own.iter().filter(|v| **v < 128).count()
    };
    assert_eq!((dark(0), dark(1)), (15, 10));
    assert_eq!(book.size(1).0, 1872.0 * SCALE);
    assert_eq!(
        book.draw(0, &CancelToken::default()).unwrap().marks.len(),
        1
    );
    assert_eq!(open(&source).unwrap().page_count(), 2);
    // 断掉的、改坏的不能出事。
    for i in (0..b.len()).step_by(7) {
        let mut b = b.clone();
        b[i] ^= 0xFF;
        let _ = open(&Arc::new(Source::from_vec("a.note", b)));
    }
}
