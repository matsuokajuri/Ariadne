//! The line-by-line playlists of three Windows players:
//!
//! - PotPlayer (`.dpl`): `DAUMPLAYLIST`, then `1*file*…`, `1*title*…`, `1*duration2*` (ms);
//! - MPC-HC and MPC-BE (`.mpcpl`): `MPCPLAYLIST`, then `1,filename,…`, `1,label,…`;
//! - AIMP 4 (`.aimppl4`): sections `#-----SUMMARY-----#` (`Name=…`) and `#-----CONTENT-----#`
//!   (`path|title|artist|…`).

use std::collections::BTreeMap;
use std::path::Path;

use crate::{Entry, Error, Kind, Playlist, locate};

pub(crate) fn read(text: &str, kind: Kind, base: &Path) -> Result<Playlist, Error> {
    let text = text.trim_start_matches('\u{feff}');
    if kind == Kind::Aimp {
        return aimp(text, base);
    }
    let (first, mark) = match kind {
        Kind::Potplayer => ("DAUMPLAYLIST", '*'),
        _ => ("MPCPLAYLIST", ','),
    };
    let mut lines = text.lines().map(str::trim);
    if !lines
        .by_ref()
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.eq_ignore_ascii_case(first))
    {
        return Err(Error::NotPlaylist);
    }
    #[derive(Default)]
    struct Row<'a> {
        file: Option<&'a str>,
        title: Option<&'a str>,
        length: Option<f64>,
    }
    let mut rows: BTreeMap<u32, Row<'_>> = BTreeMap::new();
    for l in lines {
        let mut parts = l.splitn(3, mark);
        let (Some(n), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(n), value) = (n.parse(), value.trim()) else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        let row = rows.entry(n).or_default();
        match key {
            // MPC writes one line for each file of an entry: the picture's first.
            "file" | "filename" => row.file = row.file.or(Some(value)),
            "title" | "label" => row.title = Some(value),
            "duration2" => row.length = value.parse::<f64>().ok().map(|ms| ms / 1000.0),
            _ => {}
        }
    }
    let entries = rows.into_values().filter_map(|r| {
        Some(Entry {
            location: locate(r.file?, base)?,
            title: r.title.map(str::to_owned),
            duration: r.length.filter(|l| l.is_finite() && *l > 0.0),
        })
    });
    Ok(Playlist {
        title: None,
        entries: entries.collect(),
    })
}

fn aimp(text: &str, base: &Path) -> Result<Playlist, Error> {
    let mut out = Playlist::default();
    let (mut found, mut section) = (false, "");
    for l in text.lines().map(str::trim) {
        if let Some(name) = l.strip_prefix("#-----") {
            section = name.trim_end_matches(['#', '-']);
            found = true;
            continue;
        }
        match section {
            "SUMMARY" => {
                if let Some(n) = l.strip_prefix("Name=").filter(|n| !n.is_empty()) {
                    out.title = Some(n.to_owned());
                }
            }
            // A line starting with `-` heads a group of tracks.
            "CONTENT" if !l.is_empty() && !l.starts_with('-') => {
                let mut parts = l.split('|');
                let Some(at) = parts.next().and_then(|p| locate(p, base)) else {
                    continue;
                };
                let mut next = || parts.next().map(str::trim).filter(|t| !t.is_empty());
                let (title, artist) = (next(), next());
                out.entries.push(Entry {
                    location: at,
                    title: title.map(|t| match artist {
                        Some(a) => format!("{a} - {t}"),
                        None => t.to_owned(),
                    }),
                    duration: None,
                });
            }
            _ => {}
        }
    }
    match found {
        true => Ok(out),
        false => Err(Error::NotPlaylist),
    }
}
