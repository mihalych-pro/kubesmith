//! Release-only acceptance with real fictional files and actual queue observations.

use super::*;
use kubesmith_core::discovery::WatchStatistics;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::thread;

const PHASE_LIMIT: Duration = Duration::from_secs(120);
const FILE_BYTES: usize = 524_288;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PauseAt {
    Reader,
    Read,
    Loaded,
}
#[derive(Default)]
struct PauseState {
    at: Option<PauseAt>,
    entered: bool,
    released: bool,
}
#[derive(Default)]
struct Pause {
    state: Mutex<PauseState>,
    wake: Condvar,
}
impl Pause {
    fn arm(&self, at: PauseAt) {
        *self.state.lock().unwrap() = PauseState {
            at: Some(at),
            entered: false,
            released: false,
        };
    }
    fn checkpoint(&self, point: Checkpoint) {
        let at = match point {
            Checkpoint::WatchRead => Some(PauseAt::Reader),
            Checkpoint::Read(_) => Some(PauseAt::Read),
            Checkpoint::Loaded(_) => Some(PauseAt::Loaded),
            _ => None,
        };
        let mut state = self.state.lock().unwrap();
        if state.at.is_none() || state.at != at || state.entered {
            return;
        }
        state.entered = true;
        self.wake.notify_all();
        state = self
            .wake
            .wait_timeout_while(state, PHASE_LIMIT, |state| !state.released)
            .unwrap()
            .0;
        assert!(state.released, "phase watchdog must release the checkpoint");
    }
    fn entered(&self, phase: &Phase) {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .wake
            .wait_timeout_while(state, phase.remaining(), |state| !state.entered)
            .unwrap();
        let entered = state.entered;
        drop(state);
        phase.check();
        assert!(entered, "checkpoint reached within phase");
    }
    fn release(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.released = true;
        state.at = None;
        self.wake.notify_all();
    }
}

#[derive(Default)]
struct PartialProgress {
    documents: AtomicUsize,
    sources: AtomicUsize,
    pending: AtomicUsize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TimeoutReport {
    name: &'static str,
    elapsed_ms: u128,
    documents: usize,
    sources: usize,
    pending: usize,
}
struct Expiry {
    name: &'static str,
    expired: AtomicBool,
    report: Mutex<Option<TimeoutReport>>,
    reports_emitted: AtomicUsize,
    control: Arc<Control>,
    pause: Arc<Pause>,
    writer_stop: Arc<AtomicBool>,
    progress: Arc<PartialProgress>,
}
impl Expiry {
    fn expire(&self, elapsed: Duration) {
        let mut report = self.report.lock().unwrap_or_else(PoisonError::into_inner);
        if report.is_some() {
            return;
        }
        self.control.cancel.store(true, Ordering::Release);
        self.control.stop.store(true, Ordering::Release);
        self.control.wake();
        self.writer_stop.store(true, Ordering::Release);
        self.pause.release();
        let value = TimeoutReport {
            name: self.name,
            elapsed_ms: elapsed.as_millis(),
            documents: self.progress.documents.load(Ordering::Acquire),
            sources: self.progress.sources.load(Ordering::Acquire),
            pending: self.progress.pending.load(Ordering::Acquire),
        };
        let _ = writeln!(
            std::io::stderr(),
            "PHASE TIMEOUT name={} elapsed_ms={} documents={} sources={} pending={}; eager-start acceptance FAILED; external RSS is in the time wrapper",
            value.name,
            value.elapsed_ms,
            value.documents,
            value.sources,
            value.pending
        );
        *report = Some(value);
        self.reports_emitted.fetch_add(1, Ordering::Release);
        self.expired.store(true, Ordering::Release);
    }
}
struct Phase {
    name: &'static str,
    start: Instant,
    expiry: Arc<Expiry>,
    done: Arc<(Mutex<bool>, Condvar)>,
    watchdog: Option<thread::JoinHandle<()>>,
}
impl Phase {
    fn new(
        name: &'static str,
        control: Arc<Control>,
        pause: Arc<Pause>,
        writer_stop: Arc<AtomicBool>,
        progress: Arc<PartialProgress>,
    ) -> Self {
        let start = Instant::now();
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let expiry = Arc::new(Expiry {
            name,
            expired: AtomicBool::new(false),
            report: Mutex::new(None),
            reports_emitted: AtomicUsize::new(0),
            control,
            pause,
            writer_stop,
            progress,
        });
        let signal = Arc::clone(&done);
        let failed = Arc::clone(&expiry);
        let watchdog = thread::spawn(move || {
            let (lock, wake) = &*signal;
            let completed = wake
                .wait_timeout_while(
                    lock.lock().unwrap_or_else(PoisonError::into_inner),
                    PHASE_LIMIT.saturating_sub(start.elapsed()),
                    |done| !*done,
                )
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            let timed_out = !*completed;
            drop(completed);
            if timed_out {
                failed.expire(start.elapsed());
            }
        });
        Self {
            name,
            start,
            expiry,
            done,
            watchdog: Some(watchdog),
        }
    }
    fn remaining(&self) -> Duration {
        PHASE_LIMIT.saturating_sub(self.start.elapsed())
    }
    fn expire_if_due(&self) -> bool {
        let elapsed = self.start.elapsed();
        if elapsed >= PHASE_LIMIT || self.expiry.expired.load(Ordering::Acquire) {
            self.expiry.expire(elapsed);
            true
        } else {
            false
        }
    }
    fn check(&self) {
        assert!(
            !self.expire_if_due(),
            "phase {} exceeded 120 seconds",
            self.name
        );
    }
    fn until(
        &self,
        workload: &Workload,
        accept: impl Fn(&WorkspaceSnapshot) -> bool,
    ) -> Arc<WorkspaceSnapshot> {
        loop {
            self.check();
            let snapshot = workload.cache.snapshot();
            if accept(&snapshot) {
                return snapshot;
            }
            workload
                .published
                .recv_timeout(self.remaining())
                .expect("publication within phase watchdog");
        }
    }
    fn call(&self, workload: &Workload, request: OwnerRequest) -> OwnerResponse {
        self.check();
        let value = workload
            .owner()
            .submit(request)
            .unwrap()
            .recv_timeout(self.remaining())
            .expect("owner response within phase")
            .unwrap();
        self.check();
        value
    }
}
impl Drop for Phase {
    fn drop(&mut self) {
        let unwinding = thread::panicking();
        self.expire_if_due();
        let (lock, wake) = &*self.done;
        *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.notify_all();
        let failed = self
            .watchdog
            .take()
            .is_some_and(|worker| worker.join().is_err());
        if !unwinding {
            self.check();
            assert!(!failed, "phase watchdog failed");
        }
    }
}

type BaselineStamps = HashMap<(DocumentId, bool), (u64, Option<SystemTime>)>;

#[derive(Default)]
struct Inspector {
    requested: AtomicBool,
    two: AtomicBool,
    checks: AtomicU64,
    stamps: Mutex<BaselineStamps>,
}
impl Inspector {
    fn inspect(&self, workspace: &Workspace, one: &str, two: &str) {
        if !self.requested.swap(false, Ordering::AcqRel) {
            return;
        }
        let expect_two = self.two.load(Ordering::Acquire);
        let mut stamps = self.stamps.lock().unwrap();
        for (index, doc) in workspace.documents.iter().enumerate() {
            let is_two = expect_two && index < 25;
            let expected = if is_two { two } else { one };
            let baseline = doc.baseline.as_ref().unwrap();
            assert!(
                baseline.text == expected,
                "saved baseline unchanged until explicit reload"
            );
            let stamp = (baseline.snapshot.len(), baseline.snapshot.modified());
            assert_eq!(*stamps.entry((doc.id, is_two)).or_insert(stamp), stamp);
            let crate::workspace::document::Content::Parsed { history, .. } = &doc.content else {
                panic!("parsed fixture");
            };
            assert!(
                history.model().document().render() == expected,
                "loaded text stays unchanged until explicit reload"
            );
            assert!(!history.can_undo() && !history.can_redo() && !history.is_changed());
        }
        self.checks.fetch_add(1, Ordering::AcqRel);
    }
}

struct Workload {
    owner: Option<WorkspaceOwner>,
    cache: WorkspaceCache,
    published: Receiver<Cursor>,
    pause: Arc<Pause>,
    watches: Arc<Mutex<Vec<WatchStatistics>>>,
    inspector: Arc<Inspector>,
    writer_stop: Arc<AtomicBool>,
    sampler_stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<u64>>>,
    reads: Arc<AtomicU64>,
    sampler: Option<thread::JoinHandle<()>>,
    progress: Arc<PartialProgress>,
}
impl Workload {
    fn start(start: OwnerStart, one: Arc<str>, two: Arc<str>, pause: Arc<Pause>) -> Self {
        let (published_tx, published) = mpsc::channel();
        let watches = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&watches);
        let paused = Arc::clone(&pause);
        let inspector = Arc::new(Inspector::default());
        let inspect = Arc::clone(&inspector);
        let hooks = Hooks {
            checkpoint: Some(Arc::new(move |point| {
                if let Checkpoint::Published(cursor) = point {
                    let _ = published_tx.send(cursor);
                }
                paused.checkpoint(point);
            })),
            observe_watch: Some(Arc::new(move |watch| observed.lock().unwrap().push(watch))),
            inspect_workspace: Some(Arc::new(move |workspace| {
                inspect.inspect(workspace, &one, &two)
            })),
            ..Hooks::default()
        };
        let owner = WorkspaceOwner::start(start, 10, clock, hooks).unwrap();
        let cache = owner.cache();
        let sampler_stop = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&sampler_stop);
        let samples = Arc::new(Mutex::new(Vec::new()));
        let timings = Arc::clone(&samples);
        let reads = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&reads);
        let reader = cache.clone();
        let progress = Arc::new(PartialProgress::default());
        let partial = Arc::clone(&progress);
        let sampler = thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let start = Instant::now();
                let snapshot = reader.snapshot();
                let changes = reader.changes(snapshot.workspace_id(), snapshot.cursor);
                partial
                    .documents
                    .store(snapshot.projection.documents.len(), Ordering::Release);
                partial
                    .sources
                    .store(snapshot.projection.sources.len(), Ordering::Release);
                partial.pending.store(
                    snapshot.projection.totals.pending_source_count,
                    Ordering::Release,
                );
                assert_eq!(changes.workspace_id, snapshot.workspace_id());
                assert!(changes.cursor >= snapshot.cursor);
                timings
                    .lock()
                    .unwrap()
                    .push(start.elapsed().as_nanos().try_into().unwrap());
                count.fetch_add(1, Ordering::AcqRel);
                thread::sleep(Duration::from_millis(2));
            }
        });
        Self {
            owner: Some(owner),
            cache,
            published,
            pause,
            watches,
            inspector,
            writer_stop: Arc::new(AtomicBool::new(false)),
            sampler_stop,
            samples,
            reads,
            sampler: Some(sampler),
            progress,
        }
    }
    fn owner(&self) -> &WorkspaceOwner {
        self.owner.as_ref().unwrap()
    }
    fn phase(&self, name: &'static str) -> Phase {
        Phase::new(
            name,
            Arc::clone(&self.owner().control),
            Arc::clone(&self.pause),
            Arc::clone(&self.writer_stop),
            Arc::clone(&self.progress),
        )
    }
    fn inspect(&self, phase: &Phase, two: bool) {
        self.inspector.two.store(two, Ordering::Release);
        self.inspector.requested.store(true, Ordering::Release);
        let snapshot = self.cache.snapshot();
        let doc = &snapshot.projection.documents[0];
        let before = self.inspector.checks.load(Ordering::Acquire);
        assert!(matches!(
            phase.call(
                self,
                OwnerRequest::Locations {
                    id: doc.id,
                    revision: doc.revision
                }
            ),
            OwnerResponse::Locations(_)
        ));
        assert_eq!(self.inspector.checks.load(Ordering::Acquire), before + 1);
    }
    fn stop(&mut self, phase: &Phase) {
        self.owner().request_stop();
        self.pause.release();
        let owner = self.owner.take().unwrap();
        let (done, finished) = mpsc::channel();
        let joiner = thread::spawn(move || {
            let _ = done.send(owner.join());
        });
        finished
            .recv_timeout(phase.remaining())
            .expect("owner stop within phase")
            .unwrap();
        joiner.join().unwrap();
    }
    fn measurements(&self) {
        let handles = self.watches.lock().unwrap();
        for (index, watch) in handles.iter().enumerate() {
            println!(
                "native_watch generation={} statistics={:?}",
                index + 1,
                watch.snapshot()
            );
        }
        let mut samples = self.samples.lock().unwrap().clone();
        samples.sort_unstable();
        let percentile = |p: usize| samples[(samples.len() - 1) * p / 100];
        println!(
            "cache_latency samples={} p50_ns={} p95_ns={} p99_ns={} max_ns={}",
            samples.len(),
            percentile(50),
            percentile(95),
            percentile(99),
            samples.last().unwrap()
        );
    }
}
impl Drop for Workload {
    fn drop(&mut self) {
        self.writer_stop.store(true, Ordering::Release);
        self.pause.release();
        if let Some(owner) = self.owner.take() {
            owner.request_stop();
            if thread::panicking() {
                thread::spawn(move || {
                    let _ = owner.join();
                });
            } else {
                owner.join().unwrap();
            }
        }
        self.sampler_stop.store(true, Ordering::Release);
        if let Some(sampler) = self.sampler.take()
            && !thread::panicking()
        {
            sampler.join().unwrap();
        }
    }
}

fn fixture(two: bool) -> Arc<str> {
    fixture_named(two.then_some("outside"))
}
fn fixture_named(second: Option<&str>) -> Arc<str> {
    let users = match second {
        Some(name) => format!("[{{name: reader, user: {{}}}}, {{name: {name}, user: {{}}}}]"),
        None => "[{name: reader, user: {}}]".to_owned(),
    };
    let mut text = format!("kind: Config\napiVersion: v1\nusers: {users}\n#");
    text.extend(std::iter::repeat_n('x', FILE_BYTES - text.len() - 1));
    text.push('\n');
    assert_eq!(text.len(), FILE_BYTES);
    text.into()
}
fn filename(index: usize) -> String {
    format!(
        "config-{index:03}.yaml{}",
        if index < 25 { "" } else { ".bak" }
    )
}
fn totals(snapshot: &WorkspaceSnapshot) {
    let projection = &snapshot.projection;
    assert_eq!(projection.documents.len(), 100);
    assert_eq!(projection.sources.len(), 101);
    assert_eq!(projection.rows.len(), 101);
    assert_eq!(
        projection
            .documents
            .iter()
            .filter(|doc| doc
                .target
                .as_ref()
                .unwrap()
                .extension()
                .is_some_and(|ext| ext == "bak"))
            .count(),
        75
    );
    assert_eq!(
        projection.totals,
        WorkspaceTotals {
            open_document_count: 100,
            file_row_count: 101,
            backup_row_count: 75,
            changed_document_count: 0,
            known_error_count: 0,
            known_warning_count: 0,
            pending_source_count: 0,
            unavailable_source_count: 1,
            unavailable_document_count: 0
        }
    );
    assert_eq!(
        projection
            .sources
            .iter()
            .filter(|source| source.document_id.is_none())
            .count(),
        1
    );
}

#[derive(Debug)]
enum WriterError {
    Io(std::io::Error),
    Panicked,
    Disconnected,
    Timeout,
}
impl std::fmt::Display for WriterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "writer IO failed: {error}"),
            Self::Panicked => f.write_str("writer thread panicked"),
            Self::Disconnected => f.write_str("writer finished before the requested wave"),
            Self::Timeout => f.write_str("writer wave deadline elapsed"),
        }
    }
}
struct Writer {
    worker: Option<thread::JoinHandle<Result<usize, WriterError>>>,
    waves: Receiver<usize>,
    stop: Arc<AtomicBool>,
}
impl Writer {
    fn start(folder: PathBuf, text: Arc<str>, first: usize, stop: Arc<AtomicBool>) -> Self {
        stop.store(false, Ordering::Release);
        let cancelled = Arc::clone(&stop);
        let (sent, waves) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut completed = 0;
            for wave in first..first + 10 {
                if cancelled.load(Ordering::Acquire) {
                    break;
                }
                for index in 0..25 {
                    if cancelled.load(Ordering::Acquire) {
                        return Ok(completed);
                    }
                    let temporary = folder.join(format!("pending-{wave}-{index}.tmp"));
                    if let Err(error) = fs::write(&temporary, text.as_bytes()) {
                        let _ = fs::remove_file(&temporary);
                        return Err(WriterError::Io(error));
                    }
                    if let Err(error) = fs::rename(&temporary, folder.join(filename(index))) {
                        let _ = fs::remove_file(&temporary);
                        return Err(WriterError::Io(error));
                    }
                }
                completed += 1;
                let _ = sent.send(wave);
                if wave < first + 9 {
                    thread::sleep(Duration::from_millis(600));
                }
            }
            Ok(completed)
        });
        Self {
            worker: Some(worker),
            waves,
            stop,
        }
    }
    fn wait_wave(&mut self, timeout: Duration) -> Result<usize, WriterError> {
        match self.waves.recv_timeout(timeout) {
            Ok(wave) => Ok(wave),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(WriterError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => match self.finish() {
                Err(error) => Err(error),
                Ok(_) => Err(WriterError::Disconnected),
            },
        }
    }
    fn finish(&mut self) -> Result<usize, WriterError> {
        self.worker
            .take()
            .ok_or(WriterError::Disconnected)?
            .join()
            .map_err(|_| WriterError::Panicked)?
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let result = worker
                .join()
                .map_err(|_| WriterError::Panicked)
                .and_then(|result| result);
            if let Err(error) = result {
                let _ = writeln!(std::io::stderr(), "writer shutdown failure: {error}");
            }
        }
    }
}

fn filesystem(directory: &std::path::Path) -> String {
    if cfg!(target_os = "macos") {
        let output = std::process::Command::new("/bin/df")
            .arg("-P")
            .arg(directory)
            .output()
            .unwrap();
        assert!(output.status.success());
        let output = String::from_utf8(output.stdout).unwrap();
        let device = output
            .lines()
            .last()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap();
        let volume = std::process::Command::new("/usr/sbin/diskutil")
            .args(["info", "-plist", device])
            .output()
            .unwrap();
        assert!(volume.status.success());
        let mut extractor = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "FilesystemType", "raw", "-o", "-", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        extractor
            .stdin
            .take()
            .unwrap()
            .write_all(&volume.stdout)
            .unwrap();
        let result = extractor.wait_with_output().unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout).unwrap()
    } else {
        let output = std::process::Command::new("stat")
            .args(["-f", "-c", "%T"])
            .arg(directory)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
#[ignore = "release acceptance: 100 fictional 512-KiB files, native bursts and external RSS"]
fn workspace_many_files_burst() {
    let folder = Folder::new();
    let directory = folder.path("configs");
    fs::create_dir(&directory).unwrap();
    let one = fixture(false);
    let two = fixture(true);
    let replacement = fixture_named(Some("replacement"));
    for index in 0..100 {
        folder.write(&format!("configs/{}", filename(index)), one.as_bytes());
    }
    let config = folder.write("settings.toml", "[files]\nmax_depth=1\nignore=['*.tmp']\n");
    let mut inputs = folder.inputs();
    inputs.args.config = Some(config);
    inputs.args.paths = CliPaths(vec![CliPath::Folder(directory.clone())]);
    let start = OwnerStart::Local {
        search: folder.env(),
        inputs: inputs.clone(),
    };
    let filesystem = filesystem(&directory);
    let toolchain = std::process::Command::new("rustc")
        .arg("-Vv")
        .output()
        .unwrap();
    assert!(toolchain.status.success());
    println!(
        "environment os={} arch={} filesystem={} profile={}\n{}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        filesystem.trim(),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        String::from_utf8(toolchain.stdout).unwrap()
    );
    let started = Instant::now();
    let pause = Arc::new(Pause::default());
    let mut workload = Workload::start(start, Arc::clone(&one), Arc::clone(&two), pause);
    {
        let phase = workload.phase("startup");
        let initial = phase.until(&workload, |snapshot| {
            matches!(snapshot.monitor, MonitorState::Ready { generation: 1, .. })
        });
        totals(&initial);
        assert!(initial.projection.documents.iter().all(
            |doc| doc.counts.users == Some(1) && doc.external_state == ExternalState::Unchanged
        ));
        println!(
            "startup_ms={} ready_documents={} ready_sources={} ready_rows={} backup_rows={} unavailable_sources={}",
            started.elapsed().as_millis(),
            initial.projection.documents.len(),
            initial.projection.sources.len(),
            initial.projection.rows.len(),
            initial.projection.totals.backup_row_count,
            initial.projection.totals.unavailable_source_count
        );
        workload.inspect(&phase, false);
    }
    let initial = workload.cache.snapshot();
    let ids: Vec<_> = initial
        .projection
        .documents
        .iter()
        .map(|doc| doc.id)
        .collect();
    let sources: Vec<_> = initial
        .projection
        .sources
        .iter()
        .map(|source| (source.id, source.document_id))
        .collect();
    {
        let phase = workload.phase("delayed-reader-burst");
        workload.pause.arm(PauseAt::Reader);
        workload.pause.entered(&phase);
        let held = Instant::now();
        let reads = workload.reads.load(Ordering::Acquire);
        let mut writer = Writer::start(
            directory.clone(),
            Arc::clone(&two),
            0,
            Arc::clone(&workload.writer_stop),
        );
        thread::sleep(Duration::from_secs(8));
        phase.check();
        assert!(workload.reads.load(Ordering::Acquire) > reads);
        let held_ms = held.elapsed().as_millis();
        workload.pause.release();
        let released = Instant::now();
        assert_eq!(writer.finish().expect("writer completes all waves"), 10);
        let changed = phase.until(&workload, |snapshot| {
            !snapshot.progress.reconciliation_pending
                && snapshot
                    .projection
                    .documents
                    .iter()
                    .take(25)
                    .all(|doc| doc.external_state == ExternalState::Changed)
        });
        let reconciliation_ms = released.elapsed().as_millis();
        totals(&changed);
        assert_eq!(
            changed
                .projection
                .sources
                .iter()
                .map(|source| (source.id, source.document_id))
                .collect::<Vec<_>>(),
            sources
        );
        assert_eq!(
            changed
                .projection
                .documents
                .iter()
                .map(|doc| doc.id)
                .collect::<Vec<_>>(),
            ids
        );
        assert!(
            changed
                .projection
                .documents
                .iter()
                .all(|doc| doc.counts.users == Some(1))
        );
        workload.inspect(&phase, false);
        println!(
            "withheld_reader_ms={} post_burst_reconciliation_ms={}",
            held_ms, reconciliation_ms
        );
        for id in &ids[..25] {
            let snapshot = workload.cache.snapshot();
            let revision = snapshot.projection.document(*id).unwrap().revision;
            phase.call(
                &workload,
                OwnerRequest::Reload {
                    id: *id,
                    revision,
                    discard: false,
                    now: NOW,
                },
            );
        }
        let reloaded = workload.cache.snapshot();
        assert!(
            reloaded
                .projection
                .documents
                .iter()
                .take(25)
                .all(|doc| doc.counts.users == Some(2))
        );
        workload.inspect(&phase, true);
    }
    {
        let phase = workload.phase("read-barrier-cache");
        workload.pause.arm(PauseAt::Read);
        workload.owner().request_refresh();
        workload.pause.entered(&phase);
        let cache = workload.cache.clone();
        let (sent, done) = mpsc::channel();
        let cache_reader = thread::spawn(move || {
            let snapshot = cache.snapshot();
            let changes = cache.changes(snapshot.workspace_id(), snapshot.cursor);
            sent.send((snapshot, changes)).unwrap();
        });
        let (snapshot, _) = done
            .recv_timeout(phase.remaining())
            .expect("cache completes before read barrier release");
        assert!(snapshot.progress.reconciliation_pending);
        cache_reader.join().unwrap();
        workload.pause.release();
        phase.until(&workload, |snapshot| {
            !snapshot.progress.reconciliation_pending
        });
    }
    {
        let phase = workload.phase("replacement-during-writes");
        let mut writer = Writer::start(
            directory.clone(),
            replacement,
            10,
            Arc::clone(&workload.writer_stop),
        );
        writer
            .wait_wave(phase.remaining())
            .expect("first writer wave");
        phase.call(
            &workload,
            OwnerRequest::ReplaceSources {
                inputs: inputs.clone(),
            },
        );
        assert_eq!(writer.finish().expect("writer completes all waves"), 10);
        let ready = phase.until(&workload, |snapshot| {
            !snapshot.progress.reconciliation_pending
                && matches!(snapshot.monitor, MonitorState::Ready { generation: 3, .. })
                && snapshot
                    .projection
                    .documents
                    .iter()
                    .take(25)
                    .all(|doc| doc.external_state == ExternalState::Changed)
        });
        totals(&ready);
        assert_eq!(
            ready
                .projection
                .sources
                .iter()
                .map(|source| (source.id, source.document_id))
                .collect::<Vec<_>>(),
            sources
        );
        assert_eq!(
            ready
                .projection
                .documents
                .iter()
                .map(|doc| doc.id)
                .collect::<Vec<_>>(),
            ids
        );
        workload.inspect(&phase, true);
        println!("replacement_phase_ms={}", phase.start.elapsed().as_millis());
    }
    {
        let pause = Arc::new(Pause::default());
        pause.arm(PauseAt::Loaded);
        let mut cancelled = Workload::start(
            OwnerStart::Local {
                search: folder.env(),
                inputs,
            },
            Arc::clone(&one),
            Arc::clone(&two),
            Arc::clone(&pause),
        );
        let phase = cancelled.phase("cancel-startup");
        pause.entered(&phase);
        let partial = cancelled.cache.snapshot();
        assert_eq!(partial.projection.documents.len(), 1);
        assert_eq!(partial.progress.remaining, Some(99));
        cancelled.owner().cancel();
        let released = Instant::now();
        pause.release();
        let incomplete = phase.until(&cancelled, |snapshot| {
            snapshot.startup == StartupState::Incomplete(StartupFailure::Cancelled)
        });
        assert_eq!(incomplete.projection.documents.len(), 1);
        assert_eq!(incomplete.progress.remaining, Some(99));
        assert_eq!(incomplete.progress.attempted, Some(1));
        println!(
            "cancel_after_release_ms={} loaded_documents={} pending_sources={}",
            released.elapsed().as_millis(),
            incomplete.projection.documents.len(),
            incomplete.projection.totals.pending_source_count
        );
        cancelled.stop(&phase);
    }
    {
        let phase = workload.phase("stop-during-burst");
        workload.pause.arm(PauseAt::Reader);
        workload.pause.entered(&phase);
        let mut writer = Writer::start(
            directory,
            Arc::clone(&two),
            20,
            Arc::clone(&workload.writer_stop),
        );
        writer
            .wait_wave(phase.remaining())
            .expect("first writer wave");
        let pending_at_stop = loop {
            phase.check();
            let handle = workload.watches.lock().unwrap().last().unwrap().clone();
            let observed = handle.snapshot();
            if observed.ingress.pending_records > 0
                || observed.ingress.rescan_pending
                || observed.delivery.pending_records > 0
                || observed.delivery.rescan_pending
            {
                break observed;
            }
            thread::sleep(Duration::from_millis(2));
        };
        println!("native_pending_before_stop={pending_at_stop:?}");
        assert!(
            !writer.worker.as_ref().unwrap().is_finished(),
            "writer remains active at stop"
        );
        for _ in 0..10_000 {
            workload.owner().request_refresh();
        }
        let app = *workload.owner().control.observation.lock().unwrap();
        let before_stop = workload.cache.snapshot();
        workload.owner().request_stop();
        let released = Instant::now();
        workload.pause.release();
        workload.stop(&phase);
        let stop_ms = released.elapsed().as_millis();
        workload.writer_stop.store(true, Ordering::Release);
        let completed = writer.finish().expect("writer stops without IO failure");
        assert_eq!(
            workload.cache.snapshot().projection.documents,
            before_stop.projection.documents
        );
        println!(
            "stop_after_release_ms={} stopped_writer_waves={} app_queue_statistics={app:?}",
            stop_ms, completed
        );
    }
    workload.measurements();
}

#[test]
fn phase_completion_cannot_accept_an_expired_deadline() {
    let folder = Folder::new();
    let workload = Workload::start(
        browser(&folder),
        fixture(false),
        fixture(true),
        Arc::new(Pause::default()),
    );
    let mut phase = workload.phase("expired-completion");
    phase.start = Instant::now() - PHASE_LIMIT;
    let completion = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(phase)));
    assert!(
        completion.is_err(),
        "late completion must fail even before the watchdog thread runs"
    );
}

struct ExpiryProbe {
    phase: Option<Phase>,
    expiry: Arc<Expiry>,
    control: Arc<Control>,
    pause: Arc<Pause>,
    writer_stop: Arc<AtomicBool>,
}
impl ExpiryProbe {
    fn new() -> Self {
        let control = Arc::new(Control {
            file_context: AtomicBool::new(false),
            exit: Mutex::default(),
            stop: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            refresh: AtomicBool::new(false),
            wake: Condvar::new(),
            idle: Mutex::new(()),
            observation: Mutex::new(OwnerQueueStatistics::default()),
        });
        let pause = Arc::new(Pause::default());
        pause.arm(PauseAt::Read);
        let writer_stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(PartialProgress::default());
        progress.documents.store(1, Ordering::Release);
        progress.sources.store(101, Ordering::Release);
        progress.pending.store(99, Ordering::Release);
        let phase = Phase::new(
            "expiry-effects",
            Arc::clone(&control),
            Arc::clone(&pause),
            Arc::clone(&writer_stop),
            progress,
        );
        let expiry = Arc::clone(&phase.expiry);
        Self {
            phase: Some(phase),
            expiry,
            control,
            pause,
            writer_stop,
        }
    }
    fn assert_reported_once(&self) {
        let report = self
            .expiry
            .report
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap();
        assert_eq!(report.name, "expiry-effects");
        assert!(report.elapsed_ms >= PHASE_LIMIT.as_millis());
        assert_eq!(
            (report.documents, report.sources, report.pending),
            (1, 101, 99)
        );
        assert_eq!(self.expiry.reports_emitted.load(Ordering::Acquire), 1);
        self.expiry.expire(PHASE_LIMIT + Duration::from_secs(1));
        assert_eq!(*self.expiry.report.lock().unwrap(), Some(report));
        assert_eq!(self.expiry.reports_emitted.load(Ordering::Acquire), 1);
    }
    fn flags(&self) -> (bool, bool, bool, bool) {
        (
            self.control.cancel.load(Ordering::Acquire),
            self.control.stop.load(Ordering::Acquire),
            self.writer_stop.load(Ordering::Acquire),
            self.pause.state.lock().unwrap().released,
        )
    }
}

#[test]
fn expired_phase_completion_performs_timeout_effects() {
    let mut probe = ExpiryProbe::new();
    probe.phase.as_mut().unwrap().start = Instant::now() - PHASE_LIMIT;
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(probe.phase.take())))
            .is_err()
    );
    assert_eq!(probe.flags(), (true, true, true, true));
    probe.assert_reported_once();
}
#[test]
fn expired_phase_unwinding_performs_timeout_effects_without_masking_original() {
    let mut probe = ExpiryProbe::new();
    let mut phase = probe.phase.take().unwrap();
    phase.start = Instant::now() - PHASE_LIMIT;
    let (sender, receiver) = mpsc::channel::<()>();
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let phase = phase;
        let _sender = sender;
        receiver
            .recv_timeout(phase.remaining())
            .expect("original receive failure");
    }))
    .unwrap_err();
    let message = failure.downcast_ref::<String>().unwrap();
    assert!(message.contains("original receive failure") && message.contains("Timeout"));
    assert_eq!(probe.flags(), (true, true, true, true));
    probe.assert_reported_once();
}
#[test]
fn failed_writer_destruction_does_not_panic() {
    let folder = Folder::new();
    let parent = folder.write("not-directory", "fictional");
    let writer = Writer::start(
        parent,
        Arc::from("fictional"),
        0,
        Arc::new(AtomicBool::new(false)),
    );
    assert!(writer.waves.recv_timeout(WAIT).is_err());
    let destruction = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(writer)));
    assert!(
        destruction.is_ok(),
        "a real writer IO failure must not make its destructor panic"
    );
}

#[test]
fn expired_phase_check_and_watchdog_share_one_report() {
    let mut probe = ExpiryProbe::new();
    probe.phase.as_mut().unwrap().start = Instant::now() - PHASE_LIMIT;
    let expiry = Arc::clone(&probe.expiry);
    let timer = thread::spawn(move || expiry.expire(PHASE_LIMIT));
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| probe
            .phase
            .as_ref()
            .unwrap()
            .check()))
        .is_err()
    );
    timer.join().unwrap();
    assert_eq!(probe.flags(), (true, true, true, true));
    probe.assert_reported_once();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(probe.phase.take())))
            .is_err()
    );
    probe.assert_reported_once();
}
#[test]
fn phase_before_deadline_keeps_normal_and_unrelated_failure_effects_separate() {
    for fail in [false, true] {
        let mut probe = ExpiryProbe::new();
        let phase = probe.phase.take().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _phase = phase;
            if fail {
                panic!("unrelated early failure");
            }
        }));
        assert_eq!(result.is_err(), fail);
        if let Err(error) = result {
            assert_eq!(
                error.downcast_ref::<&str>(),
                Some(&"unrelated early failure")
            );
        }
        assert_eq!(probe.flags(), (false, false, false, false));
        assert_eq!(probe.expiry.reports_emitted.load(Ordering::Acquire), 0);
        assert!(probe.expiry.report.lock().unwrap().is_none());
    }
}
#[test]
fn expired_phase_checkpoint_releases_its_pause_before_expiry() {
    let mut probe = ExpiryProbe::new();
    probe.phase.as_mut().unwrap().start = Instant::now() - PHASE_LIMIT;
    probe.pause.state.lock().unwrap().entered = true;
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| probe
            .pause
            .entered(probe.phase.as_ref().unwrap())))
        .is_err()
    );
    assert_eq!(probe.flags(), (true, true, true, true));
    probe.assert_reported_once();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(probe.phase.take())))
            .is_err()
    );
}
#[test]
fn writer_first_wave_returns_original_io_cause_and_allows_unwinding_cleanup() {
    let folder = Folder::new();
    let root = folder.path("");
    let parent = folder.write("not-directory", "fictional");
    let mut writer = Writer::start(
        parent.clone(),
        Arc::from("fictional"),
        0,
        Arc::new(AtomicBool::new(false)),
    );
    let error = writer.wait_wave(WAIT).unwrap_err();
    let WriterError::Io(error) = error else {
        panic!("original IO cause");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::NotADirectory);
    assert!(error.raw_os_error().is_some());
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(writer))).is_ok());
    let original = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut writer = Writer::start(
            parent.clone(),
            Arc::from("fictional"),
            0,
            Arc::new(AtomicBool::new(false)),
        );
        writer.wait_wave(WAIT).expect("first writer wave");
    }))
    .unwrap_err();
    let message = original.downcast_ref::<String>().unwrap();
    assert!(message.contains("NotADirectory"));
    assert!(!message.contains("Disconnected"));
    let caller = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let writer = Writer::start(
            parent.clone(),
            Arc::from("fictional"),
            0,
            Arc::new(AtomicBool::new(false)),
        );
        assert!(writer.waves.recv_timeout(WAIT).is_err());
        panic!("original caller failure");
    }))
    .unwrap_err();
    assert_eq!(
        caller.downcast_ref::<&str>(),
        Some(&"original caller failure")
    );
    assert_eq!(fs::read_to_string(parent).unwrap(), "fictional");
    drop(folder);
    assert!(!root.exists());
}
