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
