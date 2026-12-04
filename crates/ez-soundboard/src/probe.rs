//! The background check that marks broken sounds before anyone clicks them. Every tab's
//! sounds are queued when the tab is loaded, added or refreshed; one thread at a time
//! checks the queue, and the window takes its results as they come in.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;

/// One sound's result: the reason when it can't play.
type Checked = (PathBuf, Option<String>);

#[derive(Default)]
pub(crate) struct Probe {
    /// Sounds waiting for a check; the next thread takes them all.
    queued: Vec<PathBuf>,
    /// The running check. Its sender hangs up when all its sounds are checked.
    running: Option<Receiver<Checked>>,
    /// The running check's sounds that have no result yet.
    pending: HashSet<PathBuf>,
}

impl Probe {
    /// Adds `paths` to the next check.
    pub fn queue(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.queued.extend(paths);
    }

    /// Stops the running check (its thread ends at its next result) and queues the sounds
    /// it hadn't checked yet again, so no stale result comes in after this.
    pub fn restart(&mut self) {
        self.running = None;
        self.queued.extend(self.pending.drain());
    }

    /// Whether sounds are still waiting for, or in, a check.
    pub fn is_busy(&self) -> bool {
        self.running.is_some() || !self.queued.is_empty()
    }

    /// Marks the broken sounds that came in as `unplayable` (and redraws), and starts a
    /// thread on the queued sounds when none runs. The thread wakes `ctx` for each broken
    /// sound and when it is done.
    pub fn poll(&mut self, ctx: &egui::Context, unplayable: &mut HashMap<PathBuf, String>) {
        if let Some(results) = &self.running {
            loop {
                match results.try_recv() {
                    Ok((path, broken)) => {
                        self.pending.remove(&path);
                        if let Some(reason) = broken {
                            unplayable.insert(path, reason);
                            // Taken after the board was drawn: draw it again with the mark.
                            ctx.request_repaint();
                        }
                    }
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            self.running = None;
            self.pending.clear();
        }
        if !self.queued.is_empty() {
            self.start(ctx);
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let paths = std::mem::take(&mut self.queued);
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let batch = paths.clone();
        let spawned = std::thread::Builder::new()
            .name("ezsb-probe".into())
            .spawn(move || {
                for path in batch {
                    let broken = ezsb_audio::decode::probe(&path).err().map(|e| e.reason);
                    let wake = broken.is_some();
                    if tx.send((path, broken)).is_err() {
                        return;
                    }
                    if wake {
                        ctx.request_repaint();
                    }
                }
                // Asked for before hanging up, so whoever sees the hang-up knows the last
                // redraw is already asked for. egui answers a request with two frames, so
                // the second still sees the hang-up even if the first came too early.
                ctx.request_repaint();
                drop(tx);
            });
        // No thread: broken sounds are still caught when clicked.
        if spawned.is_ok() {
            self.pending = paths.into_iter().collect();
            self.running = Some(rx);
        }
    }
}
