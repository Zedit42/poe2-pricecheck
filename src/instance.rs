//! Single instance guard.
//!
//! Two copies of the application would both try to register the same global
//! hotkey and both would answer the same key press. A second launch instead
//! brings the existing window forward (the message is shown by the caller).
//!
//! The guard is a socket bound to localhost. Unlike a lock file it disappears
//! when the process dies, so a crash never leaves a lock behind.

use std::net::TcpListener;

/// Default port for the guard. Fixed so a second launch finds the first.
pub const DEFAULT_PORT: u16 = 37742;

pub struct Guard {
    listener: TcpListener,
}

impl Guard {
    /// The port this guard holds, so a caller can report it.
    pub fn port(&self) -> u16 {
        self.listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or_default()
    }
}

/// Returns a guard when this process is the only one. `None` means another
/// copy already holds the port.
pub fn acquire(port: u16) -> Option<Guard> {
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => Some(Guard { listener: l }),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A free port for this test run.
    ///
    /// The test used to hard-code 37891. Nothing reserves that port for us, so
    /// when something else on the machine held it the *first* guard failed and
    /// the test went red for a reason that had nothing to do with the guard.
    /// Measured: one red run in eight. Asking the OS for a free port removes
    /// the dependency on machine state.
    fn free_port() -> u16 {
        let l = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
        let port = l.local_addr().expect("a local address").port();
        drop(l);
        port
    }

    /// A port no other thread in this test binary can steal between
    /// `free_port` letting go of it and the guard binding it.
    ///
    /// `free_port` closes the listener before returning, so there is a window
    /// in which anything else on the machine may take the port. Measured
    /// 2026-12-10: one red run of the full suite in three, always on the
    /// "first guard must succeed" line, while the same test passed six times
    /// out of six on its own. Retrying with a new port keeps the property
    /// under test ("the second acquire is refused") and removes the dependency
    /// on what else is running.
    fn guard_that_holds_something() -> Guard {
        for _ in 0..8 {
            let port = free_port();
            if let Some(g) = acquire(port) {
                return g;
            }
        }
        panic!("eight ports in a row were taken by something else");
    }

    #[test]
    fn second_acquire_fails_while_the_first_is_alive() {
        let first = guard_that_holds_something();
        let port = first.port();
        assert!(acquire(port).is_none(), "the second must be refused");
        drop(first);
        assert!(
            acquire(port).is_some(),
            "the port must be free again after the guard is dropped"
        );
    }
}
