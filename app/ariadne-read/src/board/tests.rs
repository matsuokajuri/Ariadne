use specular_core::CancelToken;

use super::*;
use crate::web;

const PGN: &str = r#"[Event "Club \"Tide\" match"]
[Site "Harbour"]
[Date "2023.04.05"]
[White "Ann"]
[Black "Bo"]
[WhiteElo "1800"]
[Result "1-0"]
[ECO "C41"]

1. e4 e5 2. Nf3 d6 3. d4 Bg4?! {[%clk 0:03:00] A <weak> move.} 4. dxe5 Bxf3 (4... dxe5
5. Qxd8+ Kxd8 6. Nxe5 $16) 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5
10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7
16. Qb8+ Nxb8 17. Rd8# 1-0

[White "?"]
[Black "?"]
[FEN "8/P6k/8/3pP3/8/8/8/K7 w - d6 0 41"]

41. exd6 Kg7 42. a8=Q *
"#;

#[test]
fn chess_games() {
    let all = chess::games(PGN).unwrap();
    assert_eq!(all.len(), 2);
    let g = &all[0];
    assert_eq!(g.title.as_deref(), Some("Ann (1800) \u{2013} Bo"));
    assert!(g.rows.iter().any(|r| r.1 == "Club \"Tide\" match"));
    assert!(!g.unread);
    assert!(g.body.contains("<b>17.Rd8#</b>"));
    assert!(
        g.body
            .contains("<i>(4\u{2026}dxe5 5.Qxd8+ Kxd8 6.Nxe5\u{B1})</i>")
    );
    assert!(g.body.contains("A &lt;weak&gt; move. <b>4.dxe5</b>"));
    // 每十六步一张，最后再来一张。
    assert_eq!(g.body.matches("<figure>").count(), 3);
    // 最后的样子：白方有王、车、象和七个兵。
    let last = g.body.rsplit("<figure>").next().unwrap();
    assert_eq!(last.matches("fill=\"#fff\"").count(), 10);
    let g = &all[1];
    assert!(!g.unread);
    assert_eq!(g.title, None);
    assert!(g.body.contains("41.exd6"));
    // 开头一张，最后一张：过路兵吃掉了，兵也升了后。
    let last = g.body.rsplit("<figure>").next().unwrap();
    assert!(last.contains('\u{2655}'));
    assert_eq!(last.matches('\u{265F}').count(), 1);
    // 被钉住的马不算；走不通的说出来。
    let all = chess::games("[FEN \"4k3/8/8/8/1b6/2N5/8/4K1N1 w - - 0 1\"]\n1. Ne2 *").unwrap();
    assert!(!all[0].unread && all[0].body.contains("1.Ne2"));
    let all = chess::games("1. e4 e5 2. Qh8 Nc6 3. Nf3 *").unwrap();
    assert!(all[0].unread);
}

const SGF: &str = "(;GM[1]FF[4]SZ[9]PB[Kuro]PW[Shiro]BR[3d]RE[B+R]KM[6.5]AB[cc][gg]\
C[Start: a \\] bracket];W[ee];B[ed]LB[dd:A][de:B](;W[dd];B[de];W[df];B[fe];W[ff];B[ef]\
C[Taken])(;W[fd]C[Another way];B[tt]))";

#[test]
fn go_games() {
    let all = go::games(SGF).unwrap();
    let g = &all[0];
    assert_eq!(
        g.title.as_deref(),
        Some("\u{25CF} Kuro (3d) \u{2013} \u{25CB} Shiro")
    );
    assert!(g.body.contains("Start: a ] bracket"));
    // 摆好的一张、主线一张、变化一张。
    assert_eq!(g.body.matches("<figure").count(), 3);
    assert!(g.body.contains("1\u{2013}8"));
    // 五子棋不提子；别的棋不认。
    assert!(go::games("(;GM[2]SZ[8];B[cc])").is_none());
    assert!(go::games("no game").is_none());
    let deep = "(;B[aa]".repeat(3000) + &")".repeat(3000);
    assert_eq!(go::games(&deep).unwrap().len(), 1);
}

const KIF: &str = "# KIF
\u{68CB}\u{6226}\u{FF1A}\u{6625}\u{306E}\u{5927}\u{4F1A}
\u{624B}\u{5408}\u{5272}\u{FF1A}\u{5E73}\u{624B}
\u{5148}\u{624B}\u{FF1A}A
\u{5F8C}\u{624B}\u{FF1A}B
\u{624B}\u{6570}----\u{6307}\u{624B}---------\u{6D88}\u{8CBB}\u{6642}\u{9593}--
   1 \u{FF17}\u{516D}\u{6B69}(77)   ( 0:16/00:00:16)
   2 \u{FF13}\u{56DB}\u{6B69}(33)
*A quiet start
   3 \u{FF12}\u{4E8C}\u{89D2}\u{6210}(88)
   4 \u{540C}\u{3000}\u{9280}(31)
   5 \u{FF15}\u{4E94}\u{89D2}\u{6253}
   6 \u{6295}\u{4E86}
\u{5909}\u{5316}\u{FF1A}3\u{624B}
   3 \u{FF12}\u{516D}\u{6B69}(27)
";

#[test]
fn shogi_games() {
    let g = shogi::kif(KIF).unwrap();
    assert_eq!(g.title.as_deref(), Some("A \u{2013} B"));
    assert!(!g.unread);
    assert_eq!(g.left, 1);
    assert!(g.body.contains("A quiet start"));
    assert!(
        g.body
            .contains("<b><s>5</s>\u{25B2}\u{FF15}\u{4E94}\u{89D2}\u{6253}</b>")
    );
    // 先手的角换来一个角又打了出去，后手手里还有一个。
    assert_eq!(g.body.matches("class=\"hand\"").count(), 1);
    assert_eq!(g.body.matches("<figure>").count(), 1);
    let all =
        shogi::csa("V2.2\nN+A\nN-B\nPI\n+\n+7776FU\n-3334FU\n+8822UM\n-3122GI\n+0055KA\n%TORYO\n");
    assert_eq!(all.len(), 1);
    let own = &all[0];
    assert!(!own.unread);
    let picture = |b: &str| b[b.find("<svg").unwrap()..b.find("</svg>").unwrap()].to_owned();
    assert_eq!(picture(&own.body), picture(&g.body));
    assert!(own.body.contains("\u{FF12}\u{4E8C}\u{89D2}\u{6210}"));
}

#[test]
fn games_are_laid_out() {
    if web::typesetter().is_none() {
        return;
    }
    for (name, text, pages) in [("a.pgn", PGN, 2), ("a.sgf", SGF, 1), ("a.kif", KIF, 1)] {
        let source = Arc::new(Source::from_vec(name, text.as_bytes().to_vec()));
        let s = crate::open(source).unwrap();
        assert_eq!(s.contents().map_or(1, |c| c.len()), pages, "{name}");
    }
}

/// 许多盘合成几份印的：每盘还是从自己的一页开始，纸多高照自己的，目录对得上。
#[test]
fn many_games_are_laid_out() {
    if web::typesetter().is_none() {
        return;
    }
    let (long, short) = PGN.split_once("[White \"?\"]").unwrap();
    let text: String = (0..20)
        .map(|i| match i % 3 {
            0 => format!("[White \"No{i}x\"]{short}\n"),
            _ => long.replace("\"Ann\"", &format!("\"No{i}x\"")),
        })
        .collect();
    let source = Arc::new(Source::from_vec("many.pgn", text.into_bytes()));
    let s = crate::open(source).unwrap();
    let all = s.contents().unwrap();
    assert_eq!(all.len(), 20);
    let mut tall = Vec::new();
    for (i, e) in all.iter().enumerate() {
        assert!(e.title.contains(&format!("No{i}x")), "{i} {}", e.title);
        assert_eq!(e.depth, 0);
        let page = s.open_page(e.page.unwrap()).unwrap();
        let words = page.page_text(&CancelToken::new()).unwrap().unwrap();
        let words: String = words.chars.iter().collect();
        assert!(words.contains(&format!("No{i}x")), "{i} {words}");
        tall.push(page.info().height);
    }
    assert!(tall[0] < tall[1] && tall[3] == tall[0], "{tall:?}");
    assert_eq!(all[19].page.map(|p| p + 1), Some(s.page_count()));
}

const XIANGQI: &str = include_str!("samples/xiangqi.pgn");

/// 中国象棋：两种加密的和不加密的、象棋桥的，读出来是同一盘。
#[test]
fn xiangqi_files() {
    let old = xiangqi::xqf(include_bytes!("samples/old.xqf")).unwrap();
    let new = xiangqi::xqf(include_bytes!("samples/new.xqf")).unwrap();
    let bridge = include_bytes!("samples/a.cbr");
    let other = xiangqi::bridge(bridge).unwrap();
    assert_eq!(old[0].body, new[0].body);
    assert_eq!(old[0].body, other[0].body);
    assert!(!old[0].unread);
    assert_eq!(old[0].rows.len(), new[0].rows.len());
    let body = &new[0].body;
    // 炮二平五 …… 马8进7 (1…炮8平5 顺炮 2.马二进三)
    assert!(body.contains("<b>1.\u{70AE}\u{4E8C}\u{5E73}\u{4E94}</b>"));
    assert!(body.contains("\u{9A6C}8\u{8FDB}7"));
    assert!(body.contains("(1\u{2026}\u{70AE}8\u{5E73}5 \u{987A}\u{70AE} 2.\u{9A6C}\u{4E8C}"));
    assert!(body.contains("<br>"));
    assert_eq!(body.matches("<figure>").count(), 1);
    // 缺一截的不出错，也说得出来。
    for n in (0..bridge.len()).step_by(11) {
        xiangqi::bridge(&bridge[..n]);
    }
    let whole = include_bytes!("samples/new.xqf");
    for n in 1024..whole.len() {
        xiangqi::xqf(&whole[..n]);
    }
    assert!(xiangqi::xqf(&whole[..whole.len() - 6]).unwrap()[0].unread);
    // 一步都还没有走的，摆出开头的局面。
    let none = &xiangqi::xqf(&whole[..1024]).unwrap()[0];
    assert_eq!(none.body.matches("<svg").count(), 1);
    assert!(!none.unread);
}

#[test]
fn xiangqi_texts() {
    assert!(xiangqi::is_pgn(XIANGQI));
    assert!(!xiangqi::is_pgn(PGN));
    let all = xiangqi::pgn(XIANGQI);
    assert_eq!(all.len(), 4);
    assert!(all.iter().all(|g| !g.unread && g.left == 0));
    // 三种写法说的是同样的几步。
    let first = |g: &Play| {
        let own = g.body.split("<figure>").next().unwrap();
        own.split("<b>").nth(1).unwrap().to_owned() + own.split("<b>").nth(3).unwrap()
    };
    assert_eq!(first(&all[2]), first(&all[3]));
    // 同一列上有两个的写前后。
    let end = &all[1].body;
    assert!(end.contains("1.\u{524D}\u{5175}\u{5E73}\u{516D}"), "{end}");
    assert_eq!(end.matches("<figure>").count(), 2);
    let bad = xiangqi::pgn("[Game \"Chinese Chess\"]\n\n1. \u{70AE}\u{4E8C}\u{8FDB}\u{4E5D} *\n");
    assert!(bad[0].unread);
    // 结果后面、分隔线后面的不是着法。
    let more = "[Game \"Chinese Chess\"]\n\n1. C2=5 =====\n *\n====\n\u{6B22}\u{8FCE}\n";
    assert!(!xiangqi::pgn(more)[0].unread);
}

#[test]
fn shogi_without_origins() {
    let picture = |b: &str| b[b.rfind("<svg").unwrap()..b.rfind("</svg>").unwrap()].to_owned();
    let own = shogi::kif(
        "# KI2\n\u{5148}\u{624B}\u{FF1A}A\n\u{5F8C}\u{624B}\u{FF1A}B\n\u{624B}\u{5408}\u{5272}\u{FF1A}\u{5E73}\u{624B}\n\n\u{25B2}\u{FF17}\u{516D}\u{6B69}    \u{25B3}\u{FF13}\u{56DB}\u{6B69}\n*A quiet start\n\u{25B2}\u{FF12}\u{4E8C}\u{89D2}\u{6210}  \u{25B3}\u{540C}\u{3000}\u{9280}    \u{25B2}\u{FF15}\u{4E94}\u{89D2}\u{6253}\n\u{307E}\u{3067}5\u{624B}\u{3067}\u{4E2D}\u{65AD}\n",
    )
    .unwrap();
    assert!(!own.unread, "{}", own.body);
    assert_eq!(own.title.as_deref(), Some("A \u{2013} B"));
    assert_eq!(picture(&own.body), picture(&shogi::kif(KIF).unwrap().body));
    // 两个金都走得到，写了右的是右边那个；后手的左右反过来。
    let both = [
        (
            "\u{25B2}\u{FF15}\u{516B}\u{91D1}\u{53F3} \u{25B3}\u{FF15}\u{4E8C}\u{91D1}\u{5DE6}",
            "49",
            "41",
        ),
        (
            "\u{25B2}\u{FF15}\u{516B}\u{91D1}\u{5DE6} \u{25B3}\u{FF15}\u{4E8C}\u{91D1}\u{53F3}",
            "69",
            "61",
        ),
    ];
    for (short, a, b) in both {
        let own = shogi::kif(&format!(
            "\u{25B2}\u{FF17}\u{516D}\u{6B69} \u{25B3}\u{FF13}\u{56DB}\u{6B69}\n{short}\n"
        ))
        .unwrap();
        let long = format!(
            "1 \u{FF17}\u{516D}\u{6B69}(77)\n2 \u{FF13}\u{56DB}\u{6B69}(33)\n3 \u{FF15}\u{516B}\u{91D1}({a})\n4 \u{FF15}\u{4E8C}\u{91D1}({b})\n"
        );
        assert!(!own.unread, "{short}");
        assert_eq!(
            picture(&own.body),
            picture(&shogi::kif(&long).unwrap().body)
        );
    }
    // 分不清是哪个的，说出来。
    assert!(shogi::kif("\u{25B2}\u{FF17}\u{516D}\u{6B69} \u{25B3}\u{FF13}\u{56DB}\u{6B69} \u{25B2}\u{FF15}\u{516B}\u{91D1}\n").unwrap().unread);
}

#[test]
fn chess_positions() {
    let two = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1\n\n\
8/P6k/8/3pP3/8/8/8/K7 w - - bm a8=Q; id \"x\";\n";
    let all = chess::positions(two).unwrap();
    assert_eq!(all[0].body.matches("<svg").count(), 2);
    assert!(all[0].body.contains("bm a8=Q; id &quot;x&quot;;"));
    assert!(chess::positions("a/b/c/d/e/f/g/h\nhello").is_none());
    assert!(chess::positions("").is_none());
}

#[test]
fn go_games_of_the_sites() {
    let gib = "\\HS\r\n\\[GAMEBLACKNAME=Kuro (3D)\\]\r\n\\[GAMEWHITENAME=Shiro (2D)\\]\r\n\
\\[GAMEINFOMAIN=GBKIND:3,GTIME:0-20-3,GRLT:3,ZIPSU:0,GONGJE:65\\]\r\n\\HE\r\n\\GS\r\n2 1 0\r\n\
119 0 &4\r\nINI 0 1 0 &4\r\nSTO 0 2 1 15 3\r\nSTO 0 3 2 3 15\r\nSKI 0 4\r\n\\GE\r\n";
    assert_eq!(
        sites::sgf("gib", gib).unwrap(),
        "(;GM[1]SZ[19]PB[Kuro]BR[3D]PW[Shiro]WR[2D]RE[B+R]KM[6.5];B[pd];W[dp];B[])"
    );
    let ngf = "Cup\n19\nShiro 2D*\nKuro 3D\nweb\n0\n0\n6\n20151001 [20:00]\n5\n\
White wins by 3.5\n2\nPMABBQEQE\nPMACWEQEQ\nPMADBAAAA\n";
    assert_eq!(
        sites::sgf("ngf", ngf).unwrap(),
        "(;GM[1]SZ[19]EV[Cup]PW[Shiro]WR[2D]PB[Kuro]BR[3D]PC[web]KM[6.5]RE[W+3.5]DT[2015-10-01]\
;B[pd];W[dp];B[])"
    );
    let ugi = "[Header]\nSize=19\nHdcp=2,0.5\nPlayerB=Kuro,3d,\nPlayerW=Shiro,2d,\n\
Date=2004/01/02,20:00\nWinner=B,C\nCoordinateType=IGS\n[Data]\nPD,B0,0,0\nDP,B0,0,0\n\
DD,W1,1,0\n.Text,1\nA ] note\n.EndText\nYA,B1,2,0\n";
    let sgf = sites::sgf("ugi", ugi).unwrap();
    assert_eq!(
        sgf,
        "(;GM[1]SZ[19]PB[Kuro]BR[3d]PW[Shiro]WR[2d]DT[2004-01-02]RE[B+R]KM[0.5]\
HA[2]AB[pd][dp];W[dd]C[A \\] note];B[])"
    );
    assert!(go::games(&sgf).unwrap()[0].body.contains("A ] note"));
    // 左下角是 AA 的。
    let low = ugi.replace("CoordinateType=IGS\n", "");
    assert!(sites::sgf("ugi", &low).unwrap().contains(";W[dp]"));
    // 让子照弈城的次序放。
    let given = gib.replace("INI 0 1 0", "INI 0 1 3");
    assert!(
        sites::sgf("gib", &given)
            .unwrap()
            .contains("HA[3]AB[pd][dp][dd]")
    );
    for ext in ["gib", "ngf", "ugi"] {
        assert!(sites::sgf(ext, "nothing\nhere\n").is_none(), "{ext}");
    }
}
