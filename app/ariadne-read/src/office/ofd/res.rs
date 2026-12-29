//! OFD 里共用的东西：字体、图片、画法、颜色空间，和套在一起的图形。

use std::collections::HashMap;

use super::super::pdf::nums;
use super::super::xml::{El, Package};
use super::draw::numbers;

/// 画法一层引用一层，最多多少层。
const DEEPEST: usize = 16;

#[derive(Default)]
pub struct Res {
    /// 第几份文件：几份的编号各编各的。
    pub file: usize,
    /// 字体的说明，和字体文件在哪儿。
    pub fonts: HashMap<String, (El, Option<String>)>,
    pub pictures: HashMap<String, String>,
    pub composites: HashMap<String, El>,
    params: HashMap<String, El>,
    spaces: HashMap<String, El>,
    /// 没写用哪种颜色空间时用的。
    pub usual: Option<String>,
}

impl Res {
    pub fn new(file: usize) -> Res {
        Res {
            file,
            ..Res::default()
        }
    }

    /// 整份文档共用的几个文件，写在 `common` 里。
    pub fn load_all(&mut self, pkg: &Package, from: &str, common: &El) {
        for name in ["PublicRes", "DocumentRes"] {
            for r in common.all(name) {
                self.load(pkg, &find(pkg, from, &r.words()));
            }
        }
    }

    pub fn load(&mut self, pkg: &Package, path: &str) {
        let Some(root) = pkg.xml(path) else { return };
        let mut folder = path.to_owned();
        if let Some(b) = root.at("BaseLoc").filter(|b| !b.trim().is_empty()) {
            folder = join(path, &format!("{}/", b.trim().trim_end_matches('/')));
        }
        // 有的软件没照 `BaseLoc` 放。
        let file = |f: &El| {
            let at = f.words();
            let usual = join(&folder, &at);
            if pkg.has(&usual) {
                usual
            } else {
                find(pkg, path, &at)
            }
        };
        for k in root.kids.iter().flat_map(|g| &g.kids) {
            let Some(id) = k.at("ID").map(str::to_owned) else {
                continue;
            };
            match &*k.name {
                "Font" => {
                    let at = k.kid("FontFile").map(file);
                    self.fonts.insert(id, (k.clone(), at));
                }
                "MultiMedia" => {
                    if let Some(f) = k.kid("MediaFile") {
                        self.pictures.insert(id, file(f));
                    }
                }
                "CompositeGraphicUnit" => {
                    self.composites.insert(id, k.clone());
                }
                "DrawParam" => {
                    self.params.insert(id, k.clone());
                }
                "ColorSpace" => {
                    self.spaces.insert(id, k.clone());
                }
                _ => {}
            }
        }
    }

    /// 引用的画法，和它又引用的。
    pub fn looks(&self, id: Option<&str>) -> Vec<El> {
        let mut out: Vec<El> = Vec::new();
        let mut next = id.and_then(|id| self.params.get(id));
        while let Some(p) = next.filter(|_| out.len() < DEEPEST) {
            out.push(p.clone());
            next = p.at("Relative").and_then(|id| self.params.get(id));
        }
        out
    }

    /// 颜色换成 PDF 的写法：一个数是灰，三个是红绿蓝，四个是青品黄黑。
    pub fn color(&self, e: &El) -> Option<String> {
        let id = e.at("ColorSpace").or(self.usual.as_deref());
        let space = id.and_then(|id| self.spaces.get(id));
        let listed = || {
            let n = e.num("Index")? as usize;
            let all = space?.kid("Palette")?;
            all.all("CV").nth(n).map(|v| v.words())
        };
        let kind = space.and_then(|s| s.at("Type"));
        let count = match kind {
            Some(k) if k.eq_ignore_ascii_case("GRAY") => 1,
            Some(k) if k.eq_ignore_ascii_case("CMYK") => 4,
            _ => 3,
        };
        let bits = space.and_then(|s| s.num("BitsPerComponent"));
        let most = f64::from((1u32 << bits.unwrap_or(8.0).clamp(1.0, 16.0) as u32) - 1);
        let Some(text) = e.at("Value").map(str::to_owned).or_else(listed) else {
            // 都没写，各项都是 0。
            return Some(nums(&vec![0.0; count]));
        };
        let part = |v: &str| match v.strip_prefix('#') {
            Some(h) => u32::from_str_radix(h, 16).ok().map(f64::from),
            None => v.parse().ok(),
        };
        let mut v: Vec<f64> = text
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter_map(part)
            .collect();
        if v.len() < numbers(&text).len() || !matches!(v.len(), 1 | 3 | 4) {
            return None;
        }
        for v in &mut v {
            *v = (*v / most).clamp(0.0, 1.0);
        }
        Some(nums(&v))
    }
}

/// `at` 写在 `from` 这个文件里：以 `/` 开头的从头算，不然从它所在的文件夹算。
fn join(from: &str, at: &str) -> String {
    let at = at.trim().replace('\\', "/");
    let folder = from.rsplit_once('/').map_or("", |f| f.0);
    let start = if at.starts_with('/') { "" } else { folder };
    let mut out: Vec<&str> = start.split('/').filter(|p| !p.is_empty()).collect();
    let folder = at.ends_with('/');
    for p in at.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    let mut out = out.join("/");
    if folder {
        out.push('/');
    }
    out
}

/// 同上；照规矩找不到的，再看看是不是从头算、或者从整份文档的文件夹算的。
pub fn find(pkg: &Package, from: &str, at: &str) -> String {
    let usual = join(from, at);
    if pkg.has(&usual) {
        return usual;
    }
    let top = from.split_once('/').map_or("", |f| f.0);
    let others = [join("", at), join(&format!("{top}/"), at)];
    others.into_iter().find(|p| pkg.has(p)).unwrap_or(usual)
}
