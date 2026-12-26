//! Between ssh and the server of a rig: a test can hold a login there for as long as it wants.

use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use super::Rig;

pub struct Relay {
    pub port: u16,
    server: u16,
    holds: Arc<AtomicBool>,
    held: Receiver<TcpStream>,
}

impl Relay {
    /// Passes every connection on until [`Relay::hold`]. The host key of the rig counts for it,
    /// under the name `relayed`.
    pub fn before(rig: &Rig) -> Relay {
        let known = rig.dir.join("known_hosts");
        let key = std::fs::read_to_string(&known).unwrap();
        let (_, key) = key.split_once(' ').unwrap();
        std::fs::write(&known, format!("relayed {key}")).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (port, server) = (listener.local_addr().unwrap().port(), rig.port);
        let holds = Arc::new(AtomicBool::new(false));
        let (sender, held) = channel();
        let is_held = holds.clone();
        thread::spawn(move || {
            for near in listener.incoming().map_while(Result::ok) {
                match is_held.load(Ordering::SeqCst) {
                    false => pass_on(near, server),
                    true if sender.send(near).is_err() => return,
                    true => {}
                }
            }
        });
        Relay {
            port,
            server,
            holds,
            held,
        }
    }

    /// The block of the host with the relay in place of the server. Without the time limit that a
    /// held login would run into.
    pub fn in_config(&self, config: &str) -> String {
        config
            .replace("ConnectTimeout 5", "HostKeyAlias relayed")
            .replace(
                &format!("Port {}", self.server),
                &format!("Port {}", self.port),
            )
    }

    pub fn hold(&self, holds: bool) {
        self.holds.store(holds, Ordering::SeqCst);
    }

    /// The next login that is held. The server has not seen it yet.
    pub fn held(&self) -> TcpStream {
        let next = self.held.recv_timeout(Duration::from_secs(20));
        next.expect("no login came")
    }

    pub fn let_through(&self, near: TcpStream) {
        pass_on(near, self.server);
    }
}

fn pass_on(near: TcpStream, server: u16) {
    // The server can be gone at the end of a test.
    let Ok(far) = TcpStream::connect(("127.0.0.1", server)) else {
        return;
    };
    let pipe = |mut from: TcpStream, mut to: TcpStream| {
        thread::spawn(move || {
            let _ = io::copy(&mut from, &mut to);
            let _ = to.shutdown(Shutdown::Both);
        });
    };
    pipe(near.try_clone().unwrap(), far.try_clone().unwrap());
    pipe(far, near);
}
