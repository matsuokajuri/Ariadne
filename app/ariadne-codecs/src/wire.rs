//! 和解码进程说话的写法：一串数、字节和文字，按次序写，按次序读。

/// 要它做什么；一句话的第一个字节。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    /// 像哪种文件。
    Probe = 1,
    /// 打开送来的文件，说说里面有什么。
    Movie,
    /// 每路的头几包。
    Heads,
    /// 从头到尾拆一遍。
    Read,
    /// 打开画面的解码器。
    Pictures,
    /// 解一包画面。先送后取的：取最早送的那一包的。
    Picture,
    /// 先送一包，画面以后再取。
    Ahead,
    /// 打开声音的解码器，点名用哪个。
    Sounds,
    /// 打开声音的解码器，照拆包时记下的参数。
    AnySounds,
    /// 解一包声音。
    Sound,
    /// 声音到头了，把剩下的交出来。
    Flush,
    /// 忘掉前面的，从别处接着解。
    Reset,
    /// 由解码器排次序时，晚几包才出第一帧。
    Late,
    /// 都关掉，准备做别的。
    Close,
}

impl Op {
    const ALL: [Op; 14] = [
        Op::Probe,
        Op::Movie,
        Op::Heads,
        Op::Read,
        Op::Pictures,
        Op::Picture,
        Op::Ahead,
        Op::Sounds,
        Op::AnySounds,
        Op::Sound,
        Op::Flush,
        Op::Reset,
        Op::Late,
        Op::Close,
    ];

    pub fn of(b: u8) -> Option<Op> {
        Op::ALL.into_iter().find(|o| *o as u8 == b)
    }
}

/// 往后写。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out(pub Vec<u8>);

impl Out {
    pub fn ask(op: Op) -> Out {
        Out(vec![op as u8])
    }

    pub fn num(mut self, n: i64) -> Out {
        self.0.extend_from_slice(&n.to_le_bytes());
        self
    }

    /// 个数、长度、位置。
    pub fn size(self, n: usize) -> Out {
        self.num(i64::try_from(n).unwrap_or(i64::MAX))
    }

    pub fn bytes(self, b: &[u8]) -> Out {
        let mut o = self.size(b.len());
        o.0.extend_from_slice(b);
        o
    }

    pub fn text(self, s: &str) -> Out {
        self.bytes(s.as_bytes())
    }

    pub fn sizes(self, all: &[usize]) -> Out {
        let o = self.size(all.len());
        all.iter().fold(o, |o, n| o.size(*n))
    }
}

/// 照着次序读；写坏了、不够长的都是 `None`。
#[derive(Clone, Copy)]
pub struct In<'a>(pub &'a [u8]);

impl<'a> In<'a> {
    pub fn byte(&mut self) -> Option<u8> {
        let (b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*b)
    }

    pub fn num(&mut self) -> Option<i64> {
        let (b, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(i64::from_le_bytes(*b))
    }

    pub fn size(&mut self) -> Option<usize> {
        usize::try_from(self.num()?).ok()
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.size()?;
        let (b, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(b)
    }

    pub fn text(&mut self) -> Option<String> {
        Some(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    pub fn sizes(&mut self) -> Option<Vec<usize>> {
        let n = self.size()?;
        // 一个八字节，剩下的不够就是写坏了。
        if n > self.0.len() / 8 {
            return None;
        }
        (0..n).map(|_| self.size()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let o = Out::ask(Op::Heads)
            .num(-5)
            .bytes(b"\0\x01")
            .text("影片")
            .sizes(&[3, 0]);
        let mut i = In(&o.0);
        assert_eq!(i.byte().and_then(Op::of), Some(Op::Heads));
        assert_eq!(i.num(), Some(-5));
        assert_eq!(i.bytes(), Some(&b"\0\x01"[..]));
        assert_eq!(i.text().as_deref(), Some("影片"));
        assert_eq!(i.sizes(), Some(vec![3, 0]));
        assert!(i.0.is_empty() && i.num().is_none());
        for n in 0..o.0.len() {
            let mut i = In(&o.0[..n]);
            let all = (|| Some((i.byte()?, i.num()?, i.bytes()?, i.text()?, i.sizes()?)))();
            assert!(all.is_none(), "{n}");
        }
        // 说有很多，其实没有。
        assert!(In(&i64::MAX.to_le_bytes()).sizes().is_none());
        assert!(In(&(-1i64).to_le_bytes()).bytes().is_none());
        assert_eq!(Op::of(0), None);
        assert_eq!(Op::of(Op::Close as u8 + 1), None);
    }
}
