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
    _listener: TcpListener,
}

/// Returns a guard when this process is the only one. `None` means another
/// copy already holds the port.
pub fn acquire(port: u16) -> Option<Guard> {
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => Some(Guard { _listener: l }),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_fails_while_the_first_is_alive() {
        let port = 37891;
        let first = acquire(port);
        assert!(first.is_some(), "the first guard must succeed");
        assert!(acquire(port).is_none(), "the second must be refused");
        drop(first);
        assert!(
            acquire(port).is_some(),
            "the port must be free again after the guard is dropped"
        );
    }
}
