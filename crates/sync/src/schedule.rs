//! When to synchronize. Pure logic, the time comes from outside.

use std::time::{Duration, Instant};

const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_secs(15 * 60);

#[derive(Debug)]
pub struct Schedule {
    /// Quiet time after the last change.
    delay: Duration,
    /// Limit for uninterrupted work.
    max_delay: Duration,
    /// First and last change since the last commit.
    changes: Option<(Instant, Instant)>,
    retry: Option<Instant>,
    backoff: Duration,
}

impl Schedule {
    pub fn new(delay: Duration, max_delay: Duration) -> Self {
        Self {
            delay,
            max_delay: max_delay.max(delay),
            changes: None,
            retry: None,
            backoff: FIRST_RETRY,
        }
    }

    pub fn changed(&mut self, now: Instant) {
        let first = self.changes.map_or(now, |(first, _)| first);
        self.changes = Some((first, now));
    }

    pub fn has_changes(&self) -> bool {
        self.changes.is_some()
    }

    pub fn committed(&mut self) {
        self.changes = None;
    }

    pub fn failed(&mut self, now: Instant) {
        self.retry = Some(now + self.backoff);
        self.backoff = (self.backoff * 2).min(LAST_RETRY);
    }

    /// Also when there is no point in trying again by itself.
    pub fn settled(&mut self) {
        self.retry = None;
        self.backoff = FIRST_RETRY;
    }

    /// Whether the network should be left alone for now.
    pub fn is_waiting(&self, now: Instant) -> bool {
        self.retry.is_some_and(|retry| now < retry)
    }

    pub fn next(&self) -> Option<Instant> {
        let commit = self
            .changes
            .map(|(first, last)| (last + self.delay).min(first + self.max_delay));
        commit.into_iter().chain(self.retry).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn s(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn waits_for_quiet_but_not_forever() {
        let start = Instant::now();
        let mut schedule = Schedule::new(s(60), s(600));
        assert_eq!(schedule.next(), None);
        for second in (0..=590).step_by(10) {
            schedule.changed(start + s(second));
        }
        assert_eq!(schedule.next(), Some(start + s(600)));
        schedule.committed();
        schedule.changed(start + s(700));
        assert_eq!(schedule.next(), Some(start + s(760)));
    }

    #[test]
    fn retries_less_and_less_often() {
        let now = Instant::now();
        let mut schedule = Schedule::new(s(60), s(600));
        let mut waits = Vec::new();
        for _ in 0..7 {
            schedule.failed(now);
            waits.push((schedule.next().unwrap() - now).as_secs());
        }
        assert_eq!(waits, [30, 60, 120, 240, 480, 900, 900]);
        assert!(schedule.is_waiting(now));
        // A commit does not wait for the network.
        schedule.changed(now);
        assert_eq!(schedule.next(), Some(now + s(60)));
        schedule.settled();
        schedule.failed(now);
        assert!(!schedule.is_waiting(now + s(30)));
    }
}
