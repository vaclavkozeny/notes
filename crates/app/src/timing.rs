//! Measurements for `BENCHMARKS.md`, printed when `NOTES_TIMING` is set.

use std::sync::LazyLock;
use std::time::Instant;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static ENABLED: LazyLock<bool> = LazyLock::new(|| std::env::var_os("NOTES_TIMING").is_some());

/// Start of the program, provided that `main` calls this first.
pub fn start() -> Instant {
    *START
}

pub fn report(what: &str, since: Instant) {
    if *ENABLED {
        eprintln!("{what}: {:.1} ms", since.elapsed().as_secs_f64() * 1000.);
    }
}
