//! 棋谱：国际象棋（`.pgn`、`.fen`、`.epd`）、中国象棋（`.pgn`、`.xqf`、`.cbr`、`.cbl`）、
//! 将棋（`.kif`、`.kifu`、`.ki2`、`.csa`）和围棋、五子棋（`.sgf`、`.gib`、`.ngf`、`.ugi`）。
//!
//! 照书上的样子排：着法和评注是文字，隔一段一张棋盘。每盘棋一页，在后台的 Edge 里排好。

mod chess;
mod go;
mod shogi;
mod sites;
mod xiangqi;

pub use xiangqi::is_bridge;

use std::fmt::Write;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Result, Session};

use crate::mail::{Page, plain_text, print, view};
use crate::office::xml::escape;

const STYLE: &str = include_str!("board.css");
/// 一份里最多排多少盘。
const MOST: usize = 300;

/// 一盘棋。
pub struct Play {
    title: Option<String>,
    rows: Vec<(&'static str, String)>,
    /// 着法和棋盘，已经是网页。
    body: String,
    /// 有着法走不通。
    unread: bool,
    /// 没画的变化有几处。
    left: usize,
}

/// 不是棋谱、或者没有 Edge 的，照原文显示。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    crate::web::ready()
        .then(|| read(source, ext))
        .flatten()
        .or_else(|| crate::as_text(source))
}

fn read(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let text = match ext {
        "xqf" | "cbr" | "cbl" => String::new(),
        _ => plain_text(b),
    };
    let (kind, mut all) = match ext {
        "xqf" => ("xiangqi", xiangqi::xqf(b)?),
        "cbr" | "cbl" => ("xiangqi", xiangqi::bridge(b)?),
        "pgn" if xiangqi::is_pgn(&text) => ("xiangqi", xiangqi::pgn(&text)),
        "pgn" => ("chess", chess::games(&text)?),
        "fen" | "epd" => ("chess", chess::positions(&text)?),
        "sgf" => ("go", go::games(&text)?),
        "gib" | "ngf" | "ugi" => ("go", go::games(&sites::sgf(ext, &text)?)?),
        "csa" => ("shogi", shogi::csa(&text)),
        _ => ("shogi", shogi::kif(&text).into_iter().collect()),
    };
    if all.is_empty() {
        return None;
    }
    let mut told = Vec::new();
    if all.len() > MOST {
        told.push(tf!(
            "仅显示前 {n} 局，共 {all} 局",
            n = MOST,
            all = all.len()
        ));
        all.truncate(MOST);
    }
    let bad = all.iter().filter(|p| p.unread).count();
    if bad > 0 {
        told.push(tf!(
            "{n} 局棋谱中有无法识别的着法，其后的棋盘未显示",
            n = bad
        ));
    }
    let left: usize = all.iter().map(|p| p.left).sum();
    if left > 0 {
        told.push(tf!("{n} 个变化未显示", n = left));
    }
    let pages: Vec<Page> = (all.into_iter().enumerate())
        .map(|(i, p)| page(kind, i, p))
        .collect();
    Some(print(source, &pages, told))
}

fn page(kind: &str, i: usize, p: Play) -> Page {
    let title = p.title.unwrap_or_else(|| tf!("第 {n} 局", n = i + 1));
    let mut head = format!("<header><h1 dir=\"auto\">{}</h1>", escape(&title));
    for (k, v) in &p.rows {
        view::row(&mut head, k, &view::linked(v));
    }
    head.push_str("</header>");
    let mut html = String::new();
    let _ = write!(
        html,
        "<!DOCTYPE html><html><head><style>{STYLE}</style></head><body>{}<main class=\"{kind}\">{}</main></body></html>",
        view::apart(&head, view::STYLE),
        p.body
    );
    Page {
        html,
        titles: vec![(title, 0)],
        files: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
