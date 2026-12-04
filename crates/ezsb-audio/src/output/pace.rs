//! Keeps a thread that renders a buffer at a time (the null output) on the wall clock.

use std::time::{Duration, Instant};

/// How far behind the clock a [`Pacer`] may fall before it gives the lost time up instead of
/// rendering it in a burst: the mic tap's backlog holds a quarter of a second, no more.
const MAX_BEHIND: Duration = Duration::from_millis(250);

/// When the next buffer is due: a period after the last one was due, not after the last
/// render and sleep ended. A sleep that wakes late on a busy machine is made up by the next
/// buffers coming sooner, so the output keeps real time instead of falling behind for good
/// (and leaving gaps in the virtual mic, which PipeWire's clock drains at the real rate).
pub(crate) struct Pacer {
    period: Duration,
    due: Instant,
}

impl Pacer {
    /// A pacer for one buffer every `period`, the first rendered at `now`.
    pub(crate) fn new(period: Duration, now: Instant) -> Pacer {
        Pacer { period, due: now }
    }

    /// A buffer was rendered and it is `now`: how long to sleep until the next is due.
    pub(crate) fn rendered(&mut self, now: Instant) -> Duration {
        self.due += self.period;
        if now > self.due + MAX_BEHIND {
            self.due = now;
        }
        self.due.saturating_duration_since(now)
    }
}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
