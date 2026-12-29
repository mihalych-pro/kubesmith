//! Bounded pending hints and change delivery.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::{Change, DEBOUNCE};

const MAX_RECORDS: usize = 256;
const MAX_BYTES: usize = 64 * 1024;

/// Observed pending details and lifetime counters for one mailbox.
/// A Rescan marker has no path detail bytes and is reported separately.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueStatistics {
    pub pending_records: usize,
    pub pending_bytes: usize,
    pub rescan_pending: bool,
    pub closed: bool,
    pub max_pending_records: usize,
    pub max_pending_bytes: usize,
    pub rescan_transitions: u64,
    pub overflow_collapses: u64,
}

pub(super) trait Detail {
    fn bytes(&self) -> usize;
    fn is_rescan(&self) -> bool {
        false
    }
}

impl Detail for PathBuf {
    fn bytes(&self) -> usize {
        self.as_os_str().as_encoded_bytes().len()
    }
}

impl Detail for Change {
    fn bytes(&self) -> usize {
        match self {
            Self::Added(path) | Self::Changed(path) | Self::Removed(path) => path.bytes(),
            Self::Rescan => 0,
        }
    }
    fn is_rescan(&self) -> bool {
        matches!(self, Self::Rescan)
    }
}

pub(super) struct Pending<T> {
    pub paths: VecDeque<T>,
    pub rescan: bool,
    bytes: usize,
    first: Option<Instant>,
    statistics: QueueStatistics,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self {
            paths: VecDeque::new(),
            rescan: false,
            bytes: 0,
            first: None,
            statistics: QueueStatistics::default(),
        }
    }
}

impl<T: Detail> Pending<T> {
    fn lose_details(&mut self, now: Instant, overflow: bool) {
        if !self.rescan {
            self.statistics.rescan_transitions =
                self.statistics.rescan_transitions.saturating_add(1);
            self.statistics.overflow_collapses = self
                .statistics
                .overflow_collapses
                .saturating_add(u64::from(overflow));
        }
        self.paths.clear();
        self.bytes = 0;
        self.rescan = true;
        self.first.get_or_insert(now);
    }

    fn take_window(&mut self) -> Self {
        let window = std::mem::take(self);
        self.statistics = window.statistics;
        window
    }

    fn push(&mut self, value: T, now: Instant) {
        if self.rescan {
            return;
        }
        let bytes = value.bytes();
        if value.is_rescan() || self.paths.len() == MAX_RECORDS || bytes > MAX_BYTES - self.bytes {
            self.lose_details(now, !value.is_rescan());
            return;
        }
        self.bytes += bytes;
        self.paths.push_back(value);
        self.statistics.max_pending_records =
            self.statistics.max_pending_records.max(self.paths.len());
        self.statistics.max_pending_bytes = self.statistics.max_pending_bytes.max(self.bytes);
        self.first.get_or_insert(now);
    }
}

pub(super) struct Mailbox<T> {
    pending: Mutex<Pending<T>>,
    ready: Condvar,
    pub closed: AtomicBool,
}

impl<T: Detail> Mailbox<T> {
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(Pending::default()),
            ready: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Pending<T>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, values: impl IntoIterator<Item = T>, lost: bool) {
        self.add_at(values, lost, Instant::now());
    }

    fn add_at(&self, values: impl IntoIterator<Item = T>, lost: bool, now: Instant) {
        let mut values = values.into_iter();
        let mut pending = self.lock();
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let idle = pending.first.is_none();
        if lost {
            pending.lose_details(now, false);
        }
        if !pending.rescan {
            for value in values.by_ref() {
                pending.push(value, now);
                if pending.rescan {
                    break;
                }
            }
        }
        if idle && pending.first.is_some() {
            self.ready.notify_one();
        }
        drop(pending);
    }

    pub fn statistics(&self) -> QueueStatistics {
        let pending = self.lock();
        QueueStatistics {
            pending_records: pending.paths.len(),
            pending_bytes: pending.bytes,
            rescan_pending: pending.rescan,
            closed: self.closed.load(Ordering::Acquire),
            ..pending.statistics
        }
    }

    pub fn close(&self) {
        let mut pending = self.lock();
        self.closed.store(true, Ordering::Release);
        pending.take_window();
        self.ready.notify_all();
    }
}

impl Mailbox<PathBuf> {
    pub fn hint(&self, result: notify::Result<notify::Event>) {
        match result {
            Err(_) => self.add([], true),
            Ok(event) if event.need_rescan() => self.add([], true),
            Ok(event) if event.kind.is_access() => {}
            Ok(event) => {
                let lost = event.paths.is_empty();
                self.add(event.paths, lost);
            }
        }
    }

    /// Take one first-event window. None means stop or test timeout.
    pub fn take(&self, timeout: Option<Duration>) -> Option<Pending<PathBuf>> {
        let start = Instant::now();
        let mut pending = self.lock();
        loop {
            if self.closed.load(Ordering::Acquire) {
                return None;
            }
            let now = Instant::now();
            let window_left = pending
                .first
                .map(|first| DEBOUNCE.saturating_sub(now.duration_since(first)));
            if window_left == Some(Duration::ZERO) {
                return Some(pending.take_window());
            }
            let limit_left = timeout.map(|limit| limit.saturating_sub(start.elapsed()));
            if limit_left == Some(Duration::ZERO) {
                return None;
            }
            let wait = match (window_left, limit_left) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            pending = match wait {
                Some(wait) => {
                    self.ready
                        .wait_timeout(pending, wait)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .ready
                    .wait(pending)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}

/// The bounded, single-consumer change receiver of a watch.
///
/// At most 256 records and 64 KiB of encoded path bytes wait in the queue.
/// Overflow replaces unread details with one sticky [`Change::Rescan`].
/// Later changes remain covered until the marker is read. Drop or stop
/// discards queued changes. No method reads files or runs discovery.
pub struct WatchEvents {
    pub(super) mailbox: Arc<Mailbox<Change>>,
}

impl std::fmt::Debug for WatchEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchEvents").finish_non_exhaustive()
    }
}

impl WatchEvents {
    /// Return the next change without waiting.
    ///
    /// # Errors
    /// Returns Empty while idle, or Disconnected after stop.
    pub fn try_recv(&self) -> Result<Change, TryRecvError> {
        self.pop(&mut self.mailbox.lock())
    }

    fn pop(&self, pending: &mut Pending<Change>) -> Result<Change, TryRecvError> {
        if self.mailbox.closed.load(Ordering::Acquire) {
            return Err(TryRecvError::Disconnected);
        }
        if pending.rescan {
            pending.take_window();
            return Ok(Change::Rescan);
        }
        let change = pending.paths.pop_front().ok_or(TryRecvError::Empty)?;
        pending.bytes -= change.bytes();
        if pending.paths.is_empty() {
            pending.first = None;
        }
        Ok(change)
    }

    /// Wait at most `timeout` for the next change.
    ///
    /// # Errors
    /// Returns Timeout while idle, or Disconnected after stop.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Change, RecvTimeoutError> {
        let start = Instant::now();
        let mut pending = self.mailbox.lock();
        loop {
            match self.pop(&mut pending) {
                Ok(change) => return Ok(change),
                Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
                Err(TryRecvError::Empty) => {}
            }
            let Some(left) = timeout.checked_sub(start.elapsed()) else {
                return Err(RecvTimeoutError::Timeout);
            };
            pending = self
                .mailbox
                .ready
                .wait_timeout(pending, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Drop for WatchEvents {
    fn drop(&mut self) {
        self.mailbox.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, AccessMode, Flag};
    use notify::{Event, EventKind};

    fn delivery() -> (Arc<Mailbox<Change>>, WatchEvents) {
        let mailbox = Arc::new(Mailbox::new());
        let receiver = WatchEvents {
            mailbox: Arc::clone(&mailbox),
        };
        (mailbox, receiver)
    }

    fn changes(start: usize, count: usize) -> impl Iterator<Item = Change> {
        (start..start + count)
            .map(|i| Change::Changed(PathBuf::from(format!("/fictional/config-{i}"))))
    }

    #[test]
    fn observations_measure_details_loss_and_survive_consumption_and_close() {
        let (output, receiver) = delivery();
        output.add(changes(0, 3), false);
        let measured = output.statistics();
        let bytes: usize = changes(0, 3).map(|change| change.bytes()).sum();
        assert_eq!(measured.pending_records, 3);
        assert_eq!(measured.pending_bytes, bytes);
        assert_eq!(measured.max_pending_records, 3);
        assert_eq!(measured.max_pending_bytes, bytes);
        assert_eq!(measured.overflow_collapses, 0);
        output.add(changes(3, 10_000), false);
        let overflow = output.statistics();
        assert!(overflow.rescan_pending);
        assert_eq!(overflow.pending_records, 0);
        assert_eq!(overflow.pending_bytes, 0);
        assert_eq!(overflow.rescan_transitions, 1);
        assert_eq!(overflow.overflow_collapses, 1);
        assert_eq!(receiver.try_recv(), Ok(Change::Rescan));
        let consumed = output.statistics();
        assert!(!consumed.rescan_pending);
        assert_eq!(consumed.max_pending_records, overflow.max_pending_records);
        assert_eq!(consumed.max_pending_bytes, overflow.max_pending_bytes);
        assert_eq!(consumed.overflow_collapses, 1);
        output.add([Change::Rescan], false);
        assert_eq!(receiver.try_recv(), Ok(Change::Rescan));
        assert_eq!(output.statistics().rescan_transitions, 2);
        assert_eq!(output.statistics().overflow_collapses, 1);
        output.close();
        let closed = output.statistics();
        assert!(closed.closed);
        assert_eq!(closed.rescan_transitions, 2);
        assert_eq!(closed.max_pending_records, overflow.max_pending_records);
    }

    #[test]
    fn delivery_retains_order_up_to_the_record_limit() {
        let (output, receiver) = delivery();
        output.add(changes(0, MAX_RECORDS), false);
        for expected in changes(0, MAX_RECORDS) {
            assert_eq!(receiver.try_recv(), Ok(expected));
        }
        assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(
            receiver.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Timeout)
        );
    }

    #[test]
    fn slow_reader_gets_one_sticky_rescan_then_new_changes() {
        let (output, receiver) = delivery();
        output.add(changes(0, 100), false);
        output.add(changes(100, 100), false);
        output.add(changes(200, 100), false);
        output.add(changes(300, 10_000), false);
        assert_eq!(receiver.recv_timeout(Duration::ZERO), Ok(Change::Rescan));
        assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
        output.add(changes(20_000, 1), false);
        assert_eq!(
            receiver.try_recv(),
            changes(20_000, 1).next().ok_or(TryRecvError::Empty)
        );
    }

    #[test]
    fn oversized_batch_and_path_payload_collapse_delivery() {
        let (output, receiver) = delivery();
        output.add(changes(0, MAX_RECORDS + 1), false);
        assert_eq!(receiver.try_recv(), Ok(Change::Rescan));
        let half = PathBuf::from("x".repeat(MAX_BYTES / 2 + 1));
        output.add([Change::Added(half.clone())], false);
        output.add([Change::Removed(half)], false);
        assert_eq!(receiver.try_recv(), Ok(Change::Rescan));
        output.add(
            [Change::Changed(PathBuf::from("x".repeat(MAX_BYTES + 1)))],
            false,
        );
        assert_eq!(receiver.try_recv(), Ok(Change::Rescan));
        output.add(
            [
                Change::Added(PathBuf::from("/first")),
                Change::Rescan,
                Change::Removed(PathBuf::from("/last")),
            ],
            false,
        );
        assert_eq!(receiver.try_recv(), Ok(Change::Rescan));
        assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn ingress_uses_first_event_deadline_even_with_recent_traffic() {
        let input = Mailbox::new();
        let now = Instant::now();
        input.add_at([PathBuf::from("/first")], false, now - DEBOUNCE);
        input.add_at([PathBuf::from("/last")], false, now);
        let window = input
            .take(Some(Duration::ZERO))
            .expect("the first window is due");
        assert!(!window.rescan);
        assert_eq!(
            window.paths,
            [PathBuf::from("/first"), PathBuf::from("/last")]
        );
        assert!(input.take(Some(Duration::ZERO)).is_none());
    }

    #[test]
    fn ingress_record_overflow_stays_rescan_until_its_window_is_taken() {
        let input = Mailbox::new();
        let paths = || (0..MAX_RECORDS).map(|i| PathBuf::from(format!("/fictional/config-{i}")));
        input.add(paths(), false);
        let window = input
            .take(Some(DEBOUNCE * 2))
            .expect("complete named window");
        assert!(!window.rescan);
        assert_eq!(
            window.paths.into_iter().collect::<Vec<_>>(),
            paths().collect::<Vec<_>>()
        );
        input.add(paths(), false);
        input.add([PathBuf::from("/overflow")], false);
        input.add([PathBuf::from("/covered")], false);
        let window = input.take(Some(DEBOUNCE * 2)).expect("overflow window");
        assert!(window.rescan);
        assert!(window.paths.is_empty());
        input.add([PathBuf::from("/new-window")], false);
        let window = input.take(Some(DEBOUNCE * 2)).expect("new named window");
        assert!(!window.rescan);
        assert_eq!(window.paths, [PathBuf::from("/new-window")]);
    }

    #[test]
    fn ingress_byte_overflow_and_uncertainty_are_observable_rescans() {
        let input = Mailbox::new();
        let inputs = [
            Ok(Event::new(EventKind::Any)),
            Err(notify::Error::generic("fictional loss")),
            Ok(
                Event::new(EventKind::Access(AccessKind::Open(AccessMode::Read)))
                    .set_flag(Flag::Rescan),
            ),
            Ok(Event::new(EventKind::Any).add_path(PathBuf::from("x".repeat(MAX_BYTES + 1)))),
            Ok(Event::new(EventKind::Any)
                .add_path(PathBuf::from("x".repeat(MAX_BYTES / 2 + 1)))
                .add_path(PathBuf::from("y".repeat(MAX_BYTES / 2 + 1)))),
        ];
        for result in inputs {
            input.hint(result);
            input.hint(Ok(
                Event::new(EventKind::Any).add_path(PathBuf::from("/later"))
            ));
            let window = input.take(Some(DEBOUNCE * 2)).expect("rescan window");
            assert!(window.rescan);
            assert!(window.paths.is_empty());
        }
        input.hint(Ok(Event::new(EventKind::Access(AccessKind::Open(
            AccessMode::Read,
        )))));
        assert!(input.take(Some(Duration::ZERO)).is_none());
    }

    #[test]
    fn close_discards_unread_history_and_wakes_waiting_reader() {
        let (output, receiver) = delivery();
        output.add(changes(0, 10_000), false);
        output.close();
        output.add(changes(10_000, 1), false);
        assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(
            receiver.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Disconnected)
        );

        let (output, receiver) = delivery();
        let worker = std::thread::spawn(move || receiver.recv_timeout(Duration::from_secs(10)));
        output.close();
        assert_eq!(
            worker.join().expect("reader exits"),
            Err(RecvTimeoutError::Disconnected)
        );
    }
}
