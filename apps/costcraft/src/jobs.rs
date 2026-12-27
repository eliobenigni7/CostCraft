//! Work off the UI thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

fn counter(ctx: &egui::Context) -> Arc<AtomicUsize> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<AtomicUsize>>(egui::Id::unique("jobs"))
            .clone()
    })
}

/// True while something runs in the background.
pub fn busy(ctx: &egui::Context) -> bool {
    counter(ctx).load(Ordering::SeqCst) > 0
}

/// Runs `work` on its own thread. The receiver disconnects if it panics.
pub fn spawn<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (send, receive) = channel();
    let running = counter(ctx);
    running.fetch_add(1, Ordering::SeqCst);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Ok(value) = catch_unwind(AssertUnwindSafe(work)) {
            let _ = send.send(value);
        }
        drop(send);
        running.fetch_sub(1, Ordering::SeqCst);
        ctx.request_repaint();
    });
    receive
}

/// A value computed in the background for a key. The previous value stays until the next is ready.
pub struct Background<K, T> {
    value: Option<(K, T)>,
    running: Option<(K, Receiver<T>)>,
    failed: Option<K>,
}

impl<K, T> Default for Background<K, T> {
    fn default() -> Self {
        Self {
            value: None,
            running: None,
            failed: None,
        }
    }
}

impl<K: PartialEq + Clone, T: Send + 'static> Background<K, T> {
    /// Asks for the value of `key`. At most one calculation runs; it always finishes.
    pub fn request<F>(&mut self, ctx: &egui::Context, key: &K, work: impl FnOnce() -> F)
    where
        F: FnOnce() -> T + Send + 'static,
    {
        if let Some((_, receive)) = &self.running {
            match receive.try_recv() {
                Ok(value) => {
                    let (key, _) = self.running.take().expect("just seen");
                    self.value = Some((key, value));
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.failed = self.running.take().map(|(key, _)| key);
                }
            }
        }
        let known = self.value.as_ref().is_some_and(|(k, _)| k == key);
        if !known && self.failed.as_ref() != Some(key) {
            self.failed = None;
            self.running = Some((key.clone(), spawn(ctx, work())));
        }
    }

    pub fn latest(&self) -> Option<&T> {
        self.value.as_ref().map(|(_, v)| v)
    }

    /// What the latest value was calculated for.
    pub fn latest_key(&self) -> Option<&K> {
        self.value.as_ref().map(|(k, _)| k)
    }

    pub fn is_current(&self, key: &K) -> bool {
        self.value.as_ref().is_some_and(|(k, _)| k == key)
    }

    /// The calculation for this key panicked: a defect, reported as such.
    pub fn has_failed(&self, key: &K) -> bool {
        self.failed.as_ref() == Some(key)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// A value kept until its key changes, for tables that are cheap to build but not every frame.
pub struct Memo<K, T>(Option<(K, T)>);

impl<K, T> Default for Memo<K, T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq, T> Memo<K, T> {
    pub fn get(&mut self, key: K, build: impl FnOnce() -> T) -> &T {
        if self.0.as_ref().is_none_or(|(k, _)| *k != key) {
            self.0 = Some((key, build()));
        }
        &self.0.as_ref().expect("just filled").1
    }
}
