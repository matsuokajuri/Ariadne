//! A clock that automated checks can stop and move on by hand, so that every frame of an
//! animation is pictured at a known moment, however long taking the picture itself takes.

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

thread_local! {
    static HELD: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// The time since the program started, or the moment the clock is stopped at.
pub fn now() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    HELD.get().unwrap_or_else(|| START.get_or_init(Instant::now).elapsed())
}

/// Stops the clock at `at`. Only forwards: timers and animations never see time run back.
pub fn hold(at: Duration) {
    HELD.set(Some(at.max(now())));
}
