//! After a wake or on another network, a connection can be dead without anybody knowing: ssh would
//! notice it only much later. So each one is tested.
//!
//! One failed test proves nothing, because the network itself can still be on its way back. Only
//! after a second one is the connection closed, and then it comes back like after any other drop.
//!
//! With one exception: where somebody had to type something for the login, it would not come back
//! without them. If the network only needs longer, the connection is still good then, so it is left
//! alone, and ssh itself ends it when the server says nothing for about a minute.

use std::thread;
use std::time::{Duration, Instant, SystemTime};

use super::hosts::always_ends;
use super::link::Report;
use super::{Daemon, log};
use crate::proto::HostId;
use crate::proto::state::{DropCause, WhoCanConnect};

/// From the start of the first test to the second one.
const SECOND_TEST: Duration = Duration::from_secs(10);

/// Less is a clock that was corrected a little, or a very busy machine.
const JUMP: Duration = Duration::from_secs(5);

/// Notices that the machine was asleep. [`Instant`] stands still meanwhile, on Linux and on macOS,
/// and [`SystemTime`] does not. A clock that somebody sets looks the same, so this is only ever a
/// reason to test something.
pub struct Clocks {
    still: Instant,
    real: SystemTime,
}

impl Clocks {
    pub fn new(real: SystemTime) -> Self {
        Self {
            still: Instant::now(),
            real,
        }
    }

    /// Whether it slept since the last call.
    pub fn have_jumped(&mut self, real: SystemTime) -> bool {
        let before = std::mem::replace(self, Self::new(real));
        let passed = self.still - before.still;
        // An error is a clock that was set back.
        let on_the_clock = real.duration_since(before.real).unwrap_or_default();
        is_jump(passed, on_the_clock)
    }
}

fn is_jump(passed: Duration, on_the_clock: Duration) -> bool {
    on_the_clock > passed + JUMP
}

/// Of one connection, until it has answered.
pub struct Test {
    /// Tells it from the ones of an earlier check.
    number: u64,
    started: Instant,
    /// The first one has failed, and this is when the second one starts.
    again: Option<Instant>,
    is_second: bool,
}

impl Daemon {
    /// The machine woke up or has another network, or somebody thinks so.
    pub fn check_connections(&mut self, cause: DropCause) {
        log(match cause {
            DropCause::NetworkChanged => "the network has changed: testing every connection",
            _ => "the machine was asleep: testing every connection",
        });
        self.last_check = Some((Instant::now(), cause));
        self.start_pauses_again(cause);
        self.forget_reach();
        let connected = self.links.iter().filter(|(_, link)| link.is_connected());
        let connected: Vec<_> = connected.map(|(id, _)| id.clone()).collect();
        for id in &connected {
            self.doubt_exposed(id);
            self.test(id, false);
        }
        if self.exposes_something() {
            self.scan_this_machine(None);
        }
        self.look_up_hosts();
    }

    /// Until a scan that starts from now on has answered. A port that is confirmed to be open on
    /// the server only cannot have changed that.
    fn doubt_exposed(&mut self, id: &HostId) {
        for tunnel in self.state.tunnels.iter_mut().filter(|t| t.host_id == *id) {
            let watch = self.runs.get_mut(&tunnel.id);
            let Some(watch) = watch.and_then(|run| run.watch.as_mut()) else {
                continue;
            };
            watch.doubt();
            if super::expose::who(tunnel) == Some(WhoCanConnect::Anyone) {
                super::expose::set_who(tunnel, WhoCanConnect::NotConfirmed);
            }
        }
    }

    fn test(&mut self, id: &HostId, is_second: bool) {
        self.last_number += 1;
        let number = self.last_number;
        let Some(reporter) = self.reporter(id) else {
            return;
        };
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        link.test = Some(Test {
            number,
            started: Instant::now(),
            again: None,
            is_second,
        });
        let master = link.master.clone();
        let panics = self.panics("check");
        let test = move || {
            // ssh still notices by itself, only later.
            let answers = always_ends(panics, || master.answers(), true);
            reporter.send(Report::Tested { number, answers });
        };
        if let Err(e) = thread::Builder::new().spawn(test) {
            // ssh still notices by itself, only later.
            log(&format!("cannot test a connection: {e}"));
            link.test = None;
        }
    }

    pub fn tested(&mut self, id: &HostId, number: u64, answers: bool) {
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        let Some(test) = link.test.as_mut().filter(|test| test.number == number) else {
            return;
        };
        if answers {
            link.test = None;
            self.is_reached(id);
            return self.scan_host(id, None);
        }
        if !test.is_second {
            log("a connection does not answer: testing it once more");
            test.again = Some(test.started + SECOND_TEST);
            return;
        }
        if link.needs_somebody {
            log("a connection does not answer: left to ssh, because a new one needs a login");
            link.test = None;
            return;
        }
        log("a connection does not answer: closing it");
        link.master.begin_close();
        self.dropped(id);
    }

    /// The second tests that are due.
    pub fn test_again(&mut self) {
        let now = Instant::now();
        let is_due = |test: &Test| test.again.is_some_and(|again| again <= now);
        let due = (self.links.iter()).filter(|(_, link)| link.test.as_ref().is_some_and(is_due));
        let due: Vec<_> = due.map(|(id, _)| id.clone()).collect();
        due.iter().for_each(|id| self.test(id, true));
    }

    pub fn next_test_due(&self) -> Option<Instant> {
        let tests = self.links.values().filter_map(|link| link.test.as_ref());
        tests.filter_map(|test| test.again).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clock_that_ran_ahead_is_a_jump() {
        let seconds = Duration::from_secs;
        assert!(!is_jump(seconds(2), seconds(2)));
        assert!(!is_jump(seconds(2), seconds(6)));
        assert!(is_jump(seconds(2), seconds(8)));
        // A machine that is so busy that the check itself was late.
        assert!(!is_jump(seconds(40), seconds(41)));
        assert!(!is_jump(seconds(2), Duration::ZERO));

        let now = SystemTime::now();
        let mut clocks = Clocks::new(now);
        assert!(!clocks.have_jumped(now));
        assert!(clocks.have_jumped(now + seconds(3600)));
        // It counts once, and setting the clock back is nothing.
        assert!(!clocks.have_jumped(now + seconds(3601)));
        assert!(!clocks.have_jumped(now));
        assert!(clocks.have_jumped(now + seconds(10)));
    }
}
