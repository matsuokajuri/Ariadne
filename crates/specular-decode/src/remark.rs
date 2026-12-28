//! What readers and reviewers left in a document besides its text: comments and their answers,
//! highlights, drawings, and tracked changes.

use std::sync::Arc;

use crate::page_text::Area;

/// What a remark is, or what it does to the words it stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A comment, or a note put somewhere on the page.
    Note,
    /// Words written straight onto the page.
    Text,
    Highlight,
    Underline,
    StrikeOut,
    /// Something is to be put in here.
    Insert,
    /// Something is to stand in place of these words.
    Replace,
    Drawing,
    Stamp,
    /// An attached file.
    File,
    /// Tracked changes: words that came in, went out, came from or went to another place, and
    /// looks that changed.
    Added,
    Removed,
    MovedHere,
    MovedAway,
    Restyled,
}

impl Mark {
    pub fn is_change(self) -> bool {
        matches!(
            self,
            Mark::Added | Mark::Removed | Mark::MovedHere | Mark::MovedAway | Mark::Restyled
        )
    }
}

/// What was decided about a remark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    Rejected,
    Cancelled,
    Completed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Remark {
    /// The page it is on (0-based); `None` when its place is not known.
    pub page: Option<u32>,
    /// Where on that page; empty for answers.
    pub areas: Vec<Area>,
    pub mark: Mark,
    /// Empty when the document doesn't say.
    pub author: Arc<str>,
    /// `2024-05-01 13:20`, or empty.
    pub date: Arc<str>,
    pub text: Arc<str>,
    /// The words of the document it is about, where the document tells.
    pub quote: Arc<str>,
    pub color: Option<[u8; 3]>,
    pub verdict: Option<Verdict>,
    /// 0 for a remark, 1 for an answer to it, 2 for an answer to that. Answers follow what they
    /// answer.
    pub depth: u32,
}

/// What a document has that its pages don't show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unshown {
    /// A file inside the document.
    Attachment(Arc<str>),
    /// The pages only stand in for a form that a program lays out (dynamic XFA).
    LiveForm,
    /// This many parts of the file are damaged and left out.
    Damaged(usize),
    /// Pages of a file that stops early: how many it had, where it says so, and how many of
    /// those there are miss some of what is on them.
    Pages { all: Option<usize>, lacking: usize },
    /// Sounds and videos.
    Media,
    /// Models that can be turned.
    Models,
    /// Some of the pictures on the pages drawn so far couldn't be decoded.
    Pictures,
    /// This many channels of an image: they can't be shown together with the others.
    Channels(usize),
    /// Only the first of several focal planes, times or other positions of an image is shown.
    Positions,
}
