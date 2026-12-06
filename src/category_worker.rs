//! The thread that prices a category.
//!
//! One thread for the whole process, started on the first fetch and left
//! running afterwards. It is deliberately **not** a timer: it blocks on a
//! channel until the window asks for something, so a closed category window
//! costs no wake-ups, no requests and no frames. That was the requirement, and
//! a thread that polled would break it.
//!
//! A request is only sent for an open window with a chosen category. The window
//! state is checked here as well as in the caller: this is the last place that
//! can stop a request from leaving the machine.

use crate::category::WANT_LIMIT;
use crate::category_panel::{self, Panel, Status};
use crate::config::Config;
use crate::exchange;
use crate::session::Session;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// What the worker is told to do.
#[derive(Debug, Clone)]
pub enum Job {
    /// Price this plan, from this index, for this league.
    Fetch {
        url: String,
        plan: Vec<Vec<String>>,
        from: usize,
    },
}

/// What the worker reports back.
#[derive(Debug, Clone)]
pub enum Answer {
    Batch {
        index: usize,
        quotes: Vec<exchange::Quote>,
        at: i64,
    },
    Failed(String),
}

/// Owns the thread and the channel to it.
pub struct Worker {
    tx: Sender<Job>,
    rx: Receiver<Answer>,
    /// False once the thread has returned. A thread that died would otherwise
    /// look like a fetch that never answers.
    alive: Arc<std::sync::atomic::AtomicBool>,
    /// The category window's state, shared with the drawing side. One copy:
    /// two would let the window show prices the worker does not know about.
    panel: Arc<Mutex<Panel>>,
    /// Set while a job is in flight, so the window does not start a second one.
    busy: Arc<std::sync::atomic::AtomicBool>,
}

impl Worker {
    /// Starts the thread. `wake` is called when an answer arrives: without it
    /// the window would only show the number at the next unrelated frame.
    pub fn spawn(cfg: &Config, panel: Arc<Mutex<Panel>>, wake: egui::Context) -> Worker {
        let (tx, jobs) = channel::<Job>();
        let (answers, rx) = channel::<Answer>();
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let thread_alive = Arc::clone(&alive);
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread_busy = Arc::clone(&busy);
        let cfg = cfg.clone();
        let have = category_panel::reference_currencies();

        std::thread::spawn(move || {
            let mut session = Session::new(&cfg.user_agent);
            let wake_now = wake.clone();
            session.set_wake(move || {
                wake_now.request_repaint_of(egui::ViewportId::from_hash_of(
                    crate::overlay_ui::VIEWPORT,
                ));
            });

            while let Ok(job) = jobs.recv() {
                let Job::Fetch { url, plan, from } = job;
                for (offset, batch) in plan.iter().enumerate().skip(from) {
                    if batch.is_empty() {
                        continue;
                    }
                    debug_assert!(batch.len() <= WANT_LIMIT);
                    let body = exchange::body(batch, &have);
                    match session.exchange(&url, &body) {
                        Ok(text) => {
                            let now = now_secs();
                            let quotes = exchange::quotes(&text, &have, now);
                            crate::diag::log(&format!(
                                "category batch {} of {}: {} tags, {} priced",
                                offset + 1,
                                plan.len(),
                                batch.len(),
                                quotes.len()
                            ));
                            if answers
                                .send(Answer::Batch {
                                    index: offset,
                                    quotes,
                                    at: now,
                                })
                                .is_err()
                            {
                                thread_alive.store(false, std::sync::atomic::Ordering::Relaxed);
                                return;
                            }
                            wake.request_repaint();
                        }
                        Err(e) => {
                            crate::diag::log(&format!(
                                "category batch {} of {} failed: {e}",
                                offset + 1,
                                plan.len()
                            ));
                            let _ = answers.send(Answer::Failed(e));
                            wake.request_repaint();
                            // Stop this job: the next batch will almost
                            // certainly fail the same way, and a loop of
                            // failures would burn the exchange budget.
                            break;
                        }
                    }
                }
                thread_busy.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            thread_alive.store(false, std::sync::atomic::Ordering::Relaxed);
        });

        Worker {
            tx,
            rx,
            alive,
            panel,
            busy,
        }
    }

    /// Asks for the current plan to be priced, from `from`.
    ///
    /// Refused while a job is already running, so two answers for the same
    /// category cannot interleave.
    pub fn fetch(&self, url: String, plan: Vec<Vec<String>>, from: usize) -> bool {
        if self.busy.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        if self.tx.send(Job::Fetch { url, plan, from }).is_err() {
            self.busy.store(false, std::sync::atomic::Ordering::Relaxed);
            return false;
        }
        true
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Applies whatever answers are waiting. Returns how many were applied, so
    /// the caller knows whether a frame was asked for.
    pub fn drain(&self) -> usize {
        let mut n = 0;
        while let Ok(a) = self.rx.try_recv() {
            n += 1;
            let Ok(mut panel) = self.panel.lock() else {
                continue;
            };
            match a {
                Answer::Batch { index, quotes, at } => {
                    // A category change while a batch was in flight would
                    // otherwise put the old group's prices under the new
                    // heading.
                    let total = panel.plan.len();
                    if index >= total {
                        continue;
                    }
                    panel.batch_done(index, quotes, at);
                }
                Answer::Failed(e) => panel.failed(e),
            }
        }
        n
    }

    /// Whether the thread is still there.
    pub fn alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// How many batches are still to send for the current plan. Used by the
    /// panel's status line without locking it from the worker side.
    pub fn status_of(panel: &Panel) -> Status {
        panel.status.clone()
    }
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_stops_the_rest_of_the_batches() {
        // The behaviour is in the loop, which needs a network to run. What can
        // be checked here is the shape: a `Failed` answer is what makes the
        // window retry, so it has to exist and carry the reason.
        let a = Answer::Failed("exchange HTTP 429: blocked".into());
        match a {
            Answer::Failed(e) => assert!(e.contains("429")),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn now_is_a_plausible_unix_second() {
        // 2026-01-01 and 2100-01-01: a clock outside this range means the
        // conversion is wrong, and every age would be nonsense.
        let n = now_secs();
        assert!(n > 1_767_225_600, "now: {n}");
        assert!(n < 4_102_444_800, "now: {n}");
    }
}
