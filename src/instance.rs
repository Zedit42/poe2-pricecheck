//! Single instance guard.
//!
//! Two copies of the application would both try to register the same global
//! hotkey and both would answer the same key press. A second launch instead
//! brings the existing window forward (the message is shown by the caller).
//!
//! On Windows the guard is a named mutex, and elsewhere a socket bound to
//! localhost. Both disappear when the process dies, so a crash never leaves a
//! lock behind.
//!
//! Measured 2026-12-11: on Windows, several launches in a row all stayed alive.
//! The socket alone is not a reliable guard there: `TcpListener::bind` succeeds
//! unless the previous socket used `SO_EXCLUSIVEADDRUSE`, and Rust does not set
//! it. A named mutex cannot be worked around by socket options, so it is the
//! canonical mechanism on the platform this tool ships on.

use std::net::TcpListener;

/// Default port for the guard. Fixed so a second launch finds the first.
pub const DEFAULT_PORT: u16 = 37742;

pub struct Guard {
    /// The socket that used to be the whole guard. Kept because the caller
    /// reports its port, and because taking it as well costs nothing.
    listener: Option<TcpListener>,
    /// Kept open for the life of the process: the name is released when the
    /// last handle closes, which is what makes the guard disappear with the
    /// process. Never read, held for its lifetime.
    #[cfg(windows)]
    #[allow(dead_code)]
    mutex: windows_sys::Win32::Foundation::HANDLE,
}

/// Name of the mutex. Anything with this name means a copy is running.
#[cfg(windows)]
const MUTEX_NAME: &str = "Local\\poe2-pricecheck-single-instance";

impl Drop for Guard {
    /// Releases the mutex.
    ///
    /// Without this the handle leaked and the name stayed taken for the life of
    /// the process, so a guard that was dropped still refused the next acquire.
    /// Caught by CI on Windows: `second_acquire_fails_while_the_first_is_alive`
    /// failed on the "free again after the guard is dropped" line, a test that
    /// had passed for weeks because it was only testing a socket.
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.mutex.is_null() {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.mutex) };
        }
    }
}

impl Guard {
    /// The port this guard holds, so a caller can report it.
    pub fn port(&self) -> u16 {
        self.listener
            .as_ref()
            .and_then(|l| l.local_addr().ok())
            .map(|a| a.port())
            .unwrap_or_default()
    }
}

/// Returns a guard when this process is the only one. `None` means another
/// copy already holds the port.
pub fn acquire(port: u16) -> Option<Guard> {
    #[cfg(windows)]
    {
        // The mutex decides. The socket is taken as well, but a failure to bind
        // it is not a reason to refuse: on Windows the socket was the mechanism
        // that let several copies run, so the mutex is the one that counts.
        let mutex = acquire_mutex()?;
        // If something else holds the port, this copy is still the only one:
        // refusing here would make an unrelated program block the launch.
        let listener = TcpListener::bind(("127.0.0.1", port)).ok();
        Some(Guard { listener, mutex })
    }
    #[cfg(not(windows))]
    {
        TcpListener::bind(("127.0.0.1", port))
            .ok()
            .map(|listener| Guard {
                listener: Some(listener),
            })
    }
}

/// Creates the named mutex, or `None` when the name already exists.
#[cfg(windows)]
fn acquire_mutex() -> Option<windows_sys::Win32::Foundation::HANDLE> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // Another copy owns the name. The handle is not leaked: closing it here
        // would be wrong before the check, so it is closed now that the answer
        // is known.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        return None;
    }
    Some(handle)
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

    /// On Windows this exercises the mutex, not the port: the port is taken as
    /// a second line and a failure to bind it is not a refusal. The property
    /// under test is the same either way, which is why the test is not
    /// duplicated per platform.
    #[test]
    fn second_acquire_fails_while_the_first_is_alive() {
        let first = guard_that_holds_something();
        let port = first.port();
        assert!(acquire(port).is_none(), "the second must be refused");
        drop(first);
        // The port has to be free again, but "free" is not something this test
        // can observe without a race: the suite runs its tests in parallel, and
        // another test calling `free_port` can take exactly this port between
        // the drop and the retry. Measured 2026-12-12: one red run of the full
        // suite, green twelve times when the test ran alone. Retrying keeps the
        // property (a dropped guard releases the port) and drops the dependency
        // on scheduling.
        let mut freed = false;
        for _ in 0..8 {
            if let Some(g) = acquire(port) {
                drop(g);
                freed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            freed,
            "the port must be free again after the guard is dropped"
        );
    }
}
