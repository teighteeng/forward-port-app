//! What ends because nobody needs it any more: connections without a tunnel, and the daemon.

use std::time::{Duration, Instant};

use super::hosts::failed;
use super::{Daemon, log, set_by_a_test};
use crate::proto::ForeignText;
use crate::proto::reply::Error;

/// How long a connection stays that has no tunnel and that no client shows.
const HOST_LIMIT: Duration = Duration::from_secs(5 * 60);

/// How long the daemon stays with no client and nothing to do.
const DAEMON_LIMIT: Duration = Duration::from_secs(60);

impl Daemon {
    /// Disconnects every host that nobody has needed for a while.
    pub fn end_idle_links(&mut self) {
        let limit = set_by_a_test(&self.paths, "idle-host").unwrap_or(HOST_LIMIT);
        let watched = self.links.keys().filter(|id| self.is_watched(id));
        let watched: Vec<_> = watched.cloned().collect();
        let mut idle = Vec::new();
        for (id, link) in &mut self.links {
            if watched.contains(id) || link.is_waited_for() {
                link.used = Instant::now();
            } else if link.used.elapsed() >= limit {
                link.master.begin_close();
                idle.push(id.clone());
            }
        }
        for id in idle {
            log("nobody needs a connection any more: closing it");
            let outcome = failed(Error::Other, ForeignText::default());
            self.end_link(&id, self.at_rest(&id), &outcome);
        }
    }

    /// Whether the daemon has been without a use for long enough, given when it had the last one.
    pub fn may_end(&self, in_use: &mut Instant) -> bool {
        if !self.is_idle() {
            *in_use = Instant::now();
            return false;
        }
        let limit = || set_by_a_test(&self.paths, "idle-daemon").unwrap_or(DAEMON_LIMIT);
        in_use.elapsed() >= limit()
    }

    /// A tunnel that waits for its connection or for a login is still wanted, and one that was
    /// closed for a reason must not be gone before the user has seen why. A saved one that does not
    /// run is in `saved.json`, so nobody has to stay for it.
    fn is_idle(&self) -> bool {
        self.clients.is_empty()
            && self.links.is_empty()
            && self.runs.is_empty()
            && self.retries.is_empty()
            && self.leftovers_since.is_none()
            && !self.state.tunnels.iter().any(|tunnel| tunnel.needs_look)
    }
}
