//! Teletext subtitles (ETSI EN 300 706, carried in transport streams as EN 300 472 says): pages
//! of character rows, one of them (888, 801, …) holding the words spoken now.
//!
//! A page is a header row with its number and control bits, rows of 40 characters and
//! enhancement packets (letters with accents the 7-bit sets lack, the character set's region).
//! It stands until the page is sent again; sent empty, it clears.
//!
//! The character sets: Latin with every national option, Cyrillic, Greek and Hebrew (sent in
//! the order seen, turned into reading order here). Arabic pages, which are sent as ready
//! joined shapes, are not read.

use crate::{Body, Cue, Error, Result, Span, TextCue, Track};

/// How long the last page stands when nothing follows it.
const LAST_HOLD_US: i64 = 5_000_000;
/// A page nobody repeats or clears goes after this long.
const MAX_HOLD_US: i64 = 30_000_000;

type Line = [u8; 42];

#[derive(Clone, Default)]
struct Page {
    start_us: i64,
    /// By row, 1–24.
    rows: Vec<Option<[u8; 40]>>,
    /// Characters put over those of the rows: row, column, character.
    over: Vec<(usize, usize, String)>,
    /// The national option (C12 the highest bit).
    option: u8,
    /// The page's own character set designation (X/28).
    set: Option<u8>,
}

/// Decodes one page of a teletext stream.
pub struct Decoder {
    /// Magazine (1–8) and page (two hexadecimal digits, as sent).
    page: (u8, u8),
    /// The region of the national options when the stream does not say: by language.
    region: u8,
    /// The magazine's character set designation (M/29).
    set: Option<u8>,
    now: Option<Page>,
    /// The page as it was last sent, for updates that do not erase it.
    kept: Option<Page>,
    open: Option<Cue>,
    /// When the open cue's page was last sent.
    seen_us: i64,
    done: Vec<Cue>,
    /// Pages came in a script not read here.
    unread: bool,
}

impl Decoder {
    /// `private`: the magazine and page, and the language's three letters.
    pub fn new(private: &[u8]) -> Decoder {
        let at = |i: usize| private.get(i).copied().unwrap_or(0);
        Decoder {
            page: (at(0), at(1)),
            region: region_of(private.get(2..5).unwrap_or_default()),
            set: None,
            now: None,
            kept: None,
            open: None,
            seen_us: 0,
            done: Vec::new(),
            unread: false,
        }
    }

    /// One PES packet's payload.
    pub fn packet(&mut self, data: &[u8], pts_us: i64) {
        for l in lines(data) {
            self.line(&l, pts_us);
        }
    }

    fn line(&mut self, d: &Line, pts_us: i64) {
        let Some((magazine, row)) = address(d) else {
            return;
        };
        if row == 0 {
            self.header(magazine, d, pts_us);
            return;
        }
        if magazine != self.page.0 {
            return;
        }
        // Magazine-wide enhancement: the character set for all its pages.
        if row == 29 {
            self.set = designation(d).or(self.set);
        }
        let Some(p) = &mut self.now else { return };
        match row {
            1..=24 => {
                if p.rows.len() <= row {
                    p.rows.resize(row + 1, None);
                }
                // A character whose (odd) parity is wrong is lost.
                p.rows[row] = Some(std::array::from_fn(|i| match d[2 + i] {
                    b if b.count_ones() % 2 == 1 => b & 0x7F,
                    _ => b' ',
                }));
            }
            26 => overlays(d, &mut p.over),
            28 => p.set = designation(d).or(p.set),
            _ => {}
        }
    }

    fn header(&mut self, magazine: u8, d: &Line, pts_us: i64) {
        let n: [Option<u8>; 8] = std::array::from_fn(|i| ham84(d[2 + i]));
        let [Some(units), Some(tens), .., last] = n else {
            return;
        };
        let ours = (magazine, tens << 4 | units) == self.page;
        // C11: the magazines take turns, so any header ends the page before.
        let serial = last.is_some_and(|v| v & 1 != 0);
        if !ours && !serial && magazine != self.page.0 {
            return;
        }
        if let Some(p) = self.now.take() {
            self.show(&p);
            self.kept = Some(p);
        }
        if !ours {
            return;
        }
        // C4: the rows sent before go; else they stay and are written over.
        let erase = n[3].is_none_or(|v| v & 8 != 0);
        let old = self.kept.take().filter(|_| !erase);
        let c = last.unwrap_or(0);
        self.now = Some(Page {
            start_us: pts_us,
            // C12, C13, C14.
            option: (c >> 1 & 1) << 2 | (c >> 2 & 1) << 1 | c >> 3 & 1,
            ..old.unwrap_or_default()
        });
    }

    /// Puts a page that came in whole on the timeline.
    fn show(&mut self, p: &Page) {
        let code = p.set.or(self.set).unwrap_or(self.region << 3 | p.option);
        let Some(set) = Set::of(code) else {
            self.unread = true;
            return;
        };
        let body = words(p, set).map(Body::Text);
        if let (Some(open), Some(body)) = (&self.open, &body)
            && open.body == *body
            && p.start_us - self.seen_us <= MAX_HOLD_US
        {
            self.seen_us = p.start_us;
            return;
        }
        self.close(p.start_us);
        self.seen_us = p.start_us;
        self.open = body.map(|body| Cue {
            start_us: p.start_us,
            end_us: p.start_us,
            body,
        });
    }

    fn close(&mut self, at_us: i64) {
        if let Some(mut c) = self.open.take() {
            c.end_us = at_us.min(self.seen_us + MAX_HOLD_US);
            self.done.push(c);
        }
    }

    pub fn finish(mut self, end_us: Option<i64>) -> Result<Track> {
        if let Some(p) = self.now.take() {
            self.show(&p);
        }
        self.close(end_us.unwrap_or(self.seen_us + LAST_HOLD_US));
        if self.done.is_empty() && self.unread {
            return Err(Error::Unsupported("Arabic teletext".into()));
        }
        Ok(Track::new(self.done))
    }
}

/// The teletext lines of a PES payload, their bits put in order (the first sent lowest).
fn lines(data: &[u8]) -> impl Iterator<Item = Line> + '_ {
    // The data identifier (0x10–0x1F), then units.
    let mut d = match data {
        [0x10..=0x1F, rest @ ..] => rest,
        d => d,
    };
    std::iter::from_fn(move || {
        while let &[id, len, ref rest @ ..] = d {
            let body = &rest[..usize::from(len).min(rest.len())];
            d = &rest[body.len()..];
            // Teletext data, or subtitle data; the field and line, the framing code, the line.
            if matches!(id, 0x02 | 0x03)
                && let Some(l) = body.get(2..44)
            {
                return Some(std::array::from_fn(|i| l[i].reverse_bits()));
            }
        }
        None
    })
}

/// A line's magazine (1–8) and packet number.
fn address(d: &Line) -> Option<(u8, usize)> {
    let (a, b) = (ham84(d[0])?, ham84(d[1])?);
    let magazine = match a & 7 {
        0 => 8,
        m => m,
    };
    Some((magazine, usize::from(b << 1 | a >> 3)))
}

/// Hamming 8/4: four data bits, one wrong bit put right.
fn ham84(b: u8) -> Option<u8> {
    (0..16).find(|&v| (encode84(v) ^ b).count_ones() <= 1)
}

fn encode84(v: u8) -> u8 {
    let d = |i: u8| v >> i & 1;
    let p1 = 1 ^ d(0) ^ d(2) ^ d(3);
    let p2 = 1 ^ d(0) ^ d(1) ^ d(3);
    let p3 = 1 ^ d(0) ^ d(1) ^ d(2);
    let p4 = 1 ^ p1 ^ d(0) ^ p2 ^ d(1) ^ p3 ^ d(2) ^ d(3);
    p1 | d(0) << 1 | p2 << 2 | d(1) << 3 | p3 << 4 | d(2) << 5 | p4 << 6 | d(3) << 7
}

/// Hamming 24/18: eighteen data bits, one wrong bit put right.
fn ham2418(b: &[u8]) -> Option<u32> {
    let mut a = u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16;
    let sum = (1..24)
        .filter(|i| a >> (i - 1) & 1 != 0)
        .fold(0x1F, |s, i| s ^ i);
    match (sum, a.count_ones() % 2) {
        (0, _) => {}
        (1..24, 0) => a ^= 1 << (sum - 1),
        _ => return None,
    }
    Some(a >> 2 & 1 | a >> 3 & 0xE | a >> 4 & 0x7F0 | a >> 5 & 0x3F800)
}

/// The character set an X/28 or M/29 packet designates: region (upper four bits) and option.
fn designation(d: &Line) -> Option<u8> {
    if !matches!(ham84(d[2])?, 0 | 4) {
        return None;
    }
    let t = ham2418(&d[3..6])?;
    // A basic page, coded in 7 bits.
    (t & 0x7F == 0).then_some((t >> 7 & 0x7F) as u8)
}

/// An X/26 packet: characters put at places.
fn overlays(d: &Line, over: &mut Vec<(usize, usize, String)>) {
    let mut row = 0;
    for t in d[3..42].chunks_exact(3) {
        let Some(t) = ham2418(t) else { continue };
        let (at, mode, data) = ((t & 0x3F) as usize, t >> 6 & 0x1F, (t >> 11) as u8);
        if at >= 40 {
            match mode {
                0x04 => row = if at == 40 { 24 } else { at - 40 },
                // The end.
                0x11..=0x1F => return,
                _ => {}
            }
            continue;
        }
        let c = match mode {
            0x0F if data >= 0x20 => G2.chars().nth(usize::from(data - 0x20)).map(String::from),
            0x10 if data >= 0x20 => Some(char::from(if data == b'*' { b'@' } else { data }).into()),
            0x11..=0x1F if data >= 0x20 => Some(accented(char::from(data), mode as usize - 0x11)),
            _ => None,
        };
        if let Some(c) = c {
            over.push((row, at, c));
        }
    }
}

/// `base` with the `mark`-th accent of [`MARKS`].
fn accented(base: char, mark: usize) -> String {
    let (combining, pairs) = MARKS[mark];
    let mut p = pairs.chars();
    while let (Some(b), Some(c)) = (p.next(), p.next()) {
        if b == base {
            return c.into();
        }
    }
    [base, combining].iter().collect()
}

/// The words of a page, line by line.
fn words(p: &Page, set: Set) -> Option<TextCue> {
    let rows = || {
        p.rows
            .iter()
            .enumerate()
            .filter_map(|(y, r)| Some((y, (*r)?)))
    };
    // Subtitles stand in boxes; without any, the whole page is one.
    let boxes = rows().any(|(_, r)| r.contains(&0x0B));
    let (mut lines, mut top) = (Vec::new(), None);
    for (y, row) in rows() {
        let mut line: Vec<(char, u8)> = Vec::new();
        let mut marks = String::new();
        let (mut colour, mut inside, mut mosaic) = (7, !boxes, false);
        for (x, &c) in row.iter().enumerate() {
            let over = p.over.iter().rev().find(|o| (o.0, o.1) == (y, x));
            let shown = match (over, c) {
                (Some((.., s)), _) => {
                    let mut s = s.chars();
                    let c = s.next();
                    marks.extend(s);
                    c
                }
                (None, 0x00..=0x1F) => {
                    match c {
                        0x00..=0x07 => (colour, mosaic) = (c, false),
                        0x10..=0x17 => mosaic = true,
                        0x0A => inside = !boxes,
                        0x0B => inside = true,
                        _ => {}
                    }
                    Some(' ')
                }
                (None, 0x20..=0x3F | 0x60..=0x7F) if mosaic => Some(' '),
                (None, _) => set.letter(c),
            };
            if inside {
                line.push((shown.unwrap_or(' '), colour));
                line.extend(marks.drain(..).map(|m| (m, colour)));
            }
            marks.clear();
        }
        let from = line.iter().position(|(c, _)| *c != ' ');
        let Some(from) = from else { continue };
        let to = line.iter().rposition(|(c, _)| *c != ' ').unwrap_or(from);
        let mut line = line[from..=to].to_vec();
        if set == Set::Hebrew {
            reading_order(&mut line);
        }
        // One space between words set in different colours is enough.
        line.dedup_by(|a, b| a.0 == ' ' && b.0 == ' ');
        top = top.or(Some(y));
        let mut spans: Vec<Span> = Vec::new();
        for (c, n) in line {
            let colour = (n != 7).then(|| {
                let on = |bit: u8| if n & bit != 0 { 255 } else { 0 };
                [on(1), on(2), on(4), 255]
            });
            match spans.last_mut() {
                Some(s) if s.colour == colour || c == ' ' => s.text.push(c),
                _ => spans.push(Span {
                    colour,
                    ..Span::plain(c)
                }),
            }
        }
        lines.push(spans);
    }
    Some(TextCue {
        lines,
        align: if top? < 10 { 8 } else { 2 },
        pos: None,
        margin_v: None,
        flow: Default::default(),
    })
}

/// Turns a line sent in the order seen (Hebrew) into reading order: the whole of it, then the
/// numbers and Latin words in it back again.
fn reading_order(line: &mut [(char, u8)]) {
    if !line.iter().any(|(c, _)| ('א'..='ת').contains(c)) {
        return;
    }
    line.reverse();
    let ltr = |c: char| c.is_ascii_alphanumeric();
    let mut i = 0;
    while i < line.len() {
        if !ltr(line[i].0) {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        let mut j = i + 1;
        while j < line.len() && (ltr(line[j].0) || matches!(line[j].0, '.' | ',' | ':' | '/' | '-'))
        {
            if ltr(line[j].0) {
                end = j + 1;
            }
            j += 1;
        }
        line[i..end].reverse();
        i = end;
    }
}

/// The G0 set of a page: Latin with a national option, or another script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Set {
    Latin(&'static str),
    Cyrillic(&'static str),
    Greek,
    Hebrew,
}

/// The places of a Latin set that the national options fill.
const PLACES: &[u8; 13] = b"#$@[\\]^_`{|}~";

impl Set {
    /// By designation: the region in the upper four bits, the option (C12–C14) in the lower
    /// three (EN 300 706 table 32). `None`: Arabic.
    fn of(code: u8) -> Option<Set> {
        const ENGLISH: &str = "£$@←½→↑#―¼‖¾÷";
        const GERMAN: &str = "#$§ÄÖÜ^_°äöüß";
        const SWEDISH: &str = "#¤ÉÄÖÅÜ_éäöåü";
        const ITALIAN: &str = "£$é°ç→↑#ùàòèì";
        const FRENCH: &str = "éïàëêùî#èâôûç";
        const SPANISH: &str = "ç$¡áéíóú¿üñèà";
        const CZECH: &str = "#ůčťžýířéáěúš";
        const POLISH: &str = "#ńąŻŚŁćóężśłź";
        const TURKISH: &str = "₺ğİŞÖÇÜĞışöçü";
        const RUMANIAN: &str = "#¤ȚÂȘĂÎıțâșăî";
        const CROATIAN: &str = "#ËČĆŽĐŠëčćžđš";
        const ESTONIAN: &str = "#õŠÄÖŽÜÕšäöžü";
        const BALTIC: &str = "#$ŠėęŽčūšąųžį";
        const SERBIAN: &str = "ЧАБЦДЕФГХИЈКЛМНОПЌРСТУВЃЉЊЗЋЖЂШЏ";
        const RUSSIAN: &str = "ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЪЗШЭЩЧЫ";
        const UKRAINIAN: &str = "ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬІЗШЄЩЧЇ";
        Some(match (code >> 3, code & 7) {
            (1, 0) => Set::Latin(POLISH),
            (2 | 6, 6) => Set::Latin(TURKISH),
            (3, 5) => Set::Latin(CROATIAN),
            (3, 7) => Set::Latin(RUMANIAN),
            (4, 0) => Set::Cyrillic(SERBIAN),
            (4, 2) => Set::Latin(ESTONIAN),
            (4, 3) => Set::Latin(BALTIC),
            (4, 4) => Set::Cyrillic(RUSSIAN),
            (4, 5) => Set::Cyrillic(UKRAINIAN),
            (6, 7) => Set::Greek,
            (8 | 10, 7) => return None,
            (10, 5) => Set::Hebrew,
            (_, 1) => Set::Latin(GERMAN),
            (_, 2) => Set::Latin(SWEDISH),
            (_, 3) => Set::Latin(ITALIAN),
            (_, 4) => Set::Latin(FRENCH),
            (_, 5) => Set::Latin(SPANISH),
            (_, 6) => Set::Latin(CZECH),
            _ => Set::Latin(ENGLISH),
        })
    }

    fn letter(self, c: u8) -> Option<char> {
        let nth = |s: &str, i: u8| s.chars().nth(usize::from(i));
        let latin = |set: &str, c: u8| match PLACES.iter().position(|p| *p == c) {
            Some(i) => set.chars().nth(i),
            None if c == 0x7F => Some('■'),
            None => Some(char::from(c)),
        };
        match self {
            Set::Latin(set) => latin(set, c),
            Set::Cyrillic(set) => match c {
                0x26 if set.ends_with('Ы') => Some('ы'),
                0x26 if set.ends_with('Ї') => Some('ї'),
                0x40..=0x5F => nth(set, c - 0x40),
                0x7F => Some('■'),
                0x60..=0x7E => nth(set, c - 0x60).and_then(|c| c.to_lowercase().next()),
                _ => Some(char::from(c)),
            },
            Set::Greek => match c {
                b'<' => Some('«'),
                b'>' => Some('»'),
                0x40..=0x7E => nth(GREEK, c - 0x40),
                0x7F => Some('■'),
                _ => Some(char::from(c)),
            },
            Set::Hebrew => match c {
                0x60..=0x7A => nth("אבגדהוזחטיךכלםמןנסעףפץצקרשת", c - 0x60),
                0x7B => Some('₪'),
                c => latin("£$@←½→↑#―¼‖¾÷", c),
            },
        }
    }
}

const GREEK: &str = "ΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡʹΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ";

/// The supplementary Latin set (G2), from 0x20 on.
const G2: &str = " ¡¢£$¥#§¤‘“«←↑→↓°±²³×µ¶·÷’”»¼½¾¿ `´ˆ˜¯˘˙¨.˚¸_˝˛ˇ―¹®©™♪₠‰α   ⅛⅜⅝⅞ΩÆĐªĦ ĲĿŁØŒºÞŦŊŉĸæđðħıĳŀłøœßþŧŋ■";

/// The accents of X/26 (modes 0x11 to 0x1F): the combining mark, and the letters that have a
/// character of their own with it, in pairs.
const MARKS: [(char, &str); 15] = [
    ('\u{300}', "AÀEÈIÌNǸOÒUÙWẀYỲaàeèiìnǹoòuùwẁyỳ"),
    (
        '\u{301}',
        "AÁCĆEÉGǴIÍKḰLĹMḾNŃOÓPṔRŔSŚUÚWẂYÝZŹaácćeégǵiíkḱlĺmḿnńoópṕrŕsśuúwẃyýzź",
    ),
    (
        '\u{302}',
        "AÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶZẐaâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷzẑ",
    ),
    ('\u{303}', "AÃEẼIĨNÑOÕUŨVṼYỸaãeẽiĩnñoõuũvṽyỹ"),
    ('\u{304}', "AĀEĒGḠIĪOŌUŪYȲaāeēgḡiīoōuūyȳ"),
    ('\u{306}', "AĂEĔGĞIĬOŎUŬaăeĕgğiĭoŏuŭ"),
    (
        '\u{307}',
        "AȦBḂCĊDḊEĖFḞGĠHḢIİMṀNṄOȮPṖRṘSṠTṪWẆXẊYẎZŻaȧbḃcċdḋeėfḟgġhḣmṁnṅoȯpṗrṙsṡtṫwẇxẋyẏzż",
    ),
    ('\u{308}', "AÄEËHḦIÏOÖUÜWẄXẌYŸaäeëhḧiïoötẗuüwẅxẍyÿ"),
    (
        '\u{323}',
        "AẠBḄDḌEẸHḤIỊKḲLḶMṂNṆOỌRṚSṢTṬUỤVṾWẈYỴZẒaạbḅdḍeẹhḥiịkḳlḷmṃnṇoọrṛsṣtṭuụvṿwẉyỵzẓ",
    ),
    ('\u{30a}', "AÅUŮaåuůwẘyẙ"),
    ('\u{327}', "CÇDḐEȨGĢHḨKĶLĻNŅRŖSŞTŢcçdḑeȩgģhḩkķlļnņrŗsştţ"),
    ('\u{331}', "BḆDḎKḴLḺNṈRṞTṮZẔbḇdḏhẖkḵlḻnṉrṟtṯzẕ"),
    ('\u{30b}', "OŐUŰoőuű"),
    ('\u{328}', "AĄEĘIĮOǪUŲaąeęiįoǫuų"),
    (
        '\u{30c}',
        "AǍCČDĎEĚGǦHȞIǏKǨLĽNŇOǑRŘSŠTŤUǓZŽaǎcčdďeěgǧhȟiǐjǰkǩlľnňoǒrřsštťuǔzž",
    ),
];

/// By language, the region of the national options its broadcasters use.
fn region_of(lang: &[u8]) -> u8 {
    match lang {
        b"pol" => 1,
        b"tur" => 2,
        b"hrv" | b"scr" | b"slv" | b"bos" | b"ron" | b"rum" => 3,
        b"est" | b"lav" | b"lit" | b"rus" | b"bul" | b"ukr" | b"srp" | b"scc" | b"mkd" => 4,
        b"ell" | b"gre" => 6,
        b"ara" => 8,
        b"heb" => 10,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn odd(c: u8) -> u8 {
        if c.count_ones() % 2 == 1 { c } else { c | 0x80 }
    }

    /// Eighteen bits with their Hamming 24/18 protection.
    fn encode2418(v: u32) -> [u8; 3] {
        let mut a = (v & 1) << 2 | (v & 0xE) << 3 | (v & 0x7F0) << 4 | (v & 0x3F800) << 5;
        for p in [1, 2, 4, 8, 16] {
            let ones = (1..24)
                .filter(|i| i & p != 0 && a >> (i - 1) & 1 != 0)
                .count();
            a |= ((ones as u32 + 1) % 2) << (p - 1);
        }
        a |= ((a.count_ones() + 1) % 2) << 23;
        [a as u8, (a >> 8) as u8, (a >> 16) as u8]
    }

    fn line(magazine: u8, row: u8, body: &[u8]) -> Line {
        let mut l = [odd(b' '); 42];
        (l[0], l[1]) = (encode84(magazine & 7 | (row & 1) << 3), encode84(row >> 1));
        l[2..2 + body.len()].copy_from_slice(body);
        l
    }

    fn header(magazine: u8, page: u8, option: u8, erase: bool) -> Line {
        let c = |i: u8| option >> (2 - i) & 1;
        let n = [
            page & 15,
            page >> 4,
            0,
            u8::from(erase) << 3,
            0,
            8,
            0,
            1 | c(0) << 1 | c(1) << 2 | c(2) << 3,
        ];
        line(magazine, 0, &n.map(encode84))
    }

    /// A row with its words in a box.
    fn words(magazine: u8, row: u8, at: usize, s: &[u8]) -> Line {
        let mut b = vec![b' '; at];
        b.extend([0x0B, 0x0B]);
        b.extend(s);
        b.extend([0x0A, 0x0A]);
        let b: Vec<u8> = b.into_iter().map(odd).collect();
        line(magazine, row, &b)
    }

    fn packet(lines: &[Line]) -> Vec<u8> {
        let mut out = vec![0x10];
        for l in lines {
            out.extend([0x03, 44, 0xE7, 0xE4]);
            out.extend(l.map(u8::reverse_bits));
        }
        out
    }

    fn texts(t: &Track) -> Vec<(i64, i64, String)> {
        let c = t.cues.iter();
        c.map(|c| (c.start_us, c.end_us, c.text().unwrap().plain_text()))
            .collect()
    }

    #[test]
    fn pages_show_and_clear() {
        let mut d = Decoder::new(b"\x08\x88eng");
        let shown = [
            header(8, 0x88, 0, true),
            words(8, 20, 4, b"It costs #5 \x5C \x03now"),
            words(8, 22, 9, b"Second"),
        ];
        d.packet(&packet(&shown), 1_000_000);
        // Sent again, and other pages between: it goes on.
        d.packet(&packet(&[header(1, 0x00, 0, true)]), 1_500_000);
        d.packet(&packet(&shown), 2_000_000);
        d.packet(&packet(&[header(8, 0x88, 0, true)]), 3_000_000);
        d.packet(&packet(&[header(1, 0x00, 0, true)]), 3_100_000);
        let t = d.finish(None).unwrap();
        let want = "It costs £5 ½ now\nSecond".to_owned();
        assert_eq!(texts(&t), [(1_000_000, 3_000_000, want)]);
        let spans = &t.cues[0].text().unwrap().lines[0];
        assert_eq!(spans[1].text, "now");
        assert_eq!(spans[1].colour, Some([255, 255, 0, 255]));
    }

    #[test]
    fn national_letters_and_accents() {
        let read = |lang: &[u8; 3], option: u8, extra: &[Line], s: &[u8]| {
            let mut d = Decoder::new(&[&[1, 0x50][..], lang].concat());
            let mut page = vec![header(1, 0x50, option, true)];
            page.extend(extra);
            page.push(words(1, 21, 0, s));
            d.packet(&packet(&page), 0);
            texts(&d.finish(None).unwrap()).remove(0).2
        };
        assert_eq!(
            read(b"deu", 1, &[], b"M{dchen, \x5Bpfel, Stra~e"),
            "Mädchen, Äpfel, Straße"
        );
        assert_eq!(read(b"pol", 0, &[], b"za\x60\x5E\x7B\x7C"), "zaęćżś");
        assert_eq!(read(b"fra", 4, &[], b"@ la fen\x5Ctre"), "à la fenêtre");
        // An accent the 7-bit set lacks, put over the row by an X/26 packet.
        let mut x26 = vec![encode84(0)];
        x26.extend(encode2418((40 + 21) | (0x04 << 6)));
        x26.extend(encode2418(5 | 0x12 << 6 | u32::from(b'e') << 11));
        while x26.len() < 40 {
            x26.extend(encode2418(0x3F | 0x1F << 6));
        }
        assert_eq!(read(b"deu", 1, &[line(1, 26, &x26)], b"Caf ."), "Café.");
        // Cyrillic, by the page's own designation (region 4, option 4).
        let mut x28 = vec![encode84(0)];
        x28.extend(encode2418((4 << 3 | 4) << 7));
        assert_eq!(
            read(b"und", 0, &[line(1, 28, &x28)], b"Priwet, m\x26!"),
            "Привет, мы!"
        );
        // Hebrew comes in the order seen: right to left.
        assert_eq!(read(b"heb", 5, &[], b"!15 mely"), "שלום 15!");
    }

    #[test]
    fn protection_puts_single_bits_right() {
        for v in 0..16 {
            for bit in 0..8 {
                assert_eq!(ham84(encode84(v) ^ 1 << bit), Some(v));
            }
        }
        for v in [0, 1, 0x3FFFF, 0x2A5C3] {
            let b = encode2418(v);
            assert_eq!(ham2418(&b), Some(v));
            for bit in 0..23 {
                let mut c = b;
                c[bit / 8] ^= 1 << (bit % 8);
                assert_eq!(ham2418(&c), Some(v), "{bit}");
            }
        }
    }
}
