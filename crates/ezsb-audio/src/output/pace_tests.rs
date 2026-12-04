use std::time::{Duration, Instant};

use super::Pacer;

const PERIOD: Duration = Duration::from_millis(20);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn on_time_it_sleeps_the_period_less_the_render() {
    let t0 = Instant::now();
    let mut pace = Pacer::new(PERIOD, t0);
    assert_eq!(pace.rendered(t0 + ms(2)), ms(18));
    assert_eq!(pace.rendered(t0 + ms(21)), ms(19));
}

#[test]
fn a_late_wake_is_made_up_by_a_shorter_sleep() {
    let t0 = Instant::now();
    let mut pace = Pacer::new(PERIOD, t0);
    // Due at 20 ms, woke at 35: the next is still due at 40.
    assert_eq!(pace.rendered(t0 + ms(1)), ms(19));
    assert_eq!(pace.rendered(t0 + ms(36)), ms(4));
    // Woke at 70 for the buffer due at 40: the one due at 60 comes at once.
    assert_eq!(pace.rendered(t0 + ms(70)), Duration::ZERO);
    assert_eq!(pace.rendered(t0 + ms(71)), ms(9));
}

#[test]
fn a_machine_that_oversleeps_every_time_still_renders_in_real_time() {
    let t0 = Instant::now();
    let mut pace = Pacer::new(PERIOD, t0);
    let mut now = t0;
    let mut buffers = 0;
    while now < t0 + Duration::from_secs(10) {
        buffers += 1;
        // Every sleep wakes 7 ms late, as on a loaded machine.
        now += pace.rendered(now) + ms(7);
    }
    // 500 buffers of 20 ms in 10 s; sleeping a fixed period would give 370.
    assert!((499..=501).contains(&buffers), "{buffers} buffers");
}

#[test]
fn far_behind_it_gives_the_lost_time_up() {
    let t0 = Instant::now();
    let mut pace = Pacer::new(PERIOD, t0);
    // A two-second stall: no burst of a hundred buffers after it, the clock starts again.
    assert_eq!(pace.rendered(t0 + Duration::from_secs(2)), Duration::ZERO);
    assert_eq!(pace.rendered(t0 + Duration::from_secs(2) + ms(1)), ms(19));
}
