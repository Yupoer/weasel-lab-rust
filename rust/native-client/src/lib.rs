#![cfg(windows)]

mod peer;
mod pipe;
pub mod trace;
#[cfg(test)]
mod tests;

use pipe::{ExchangeError, Pipe};
use std::ffi::c_void;
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use weasel_native_protocol::{Frame, Reply, Request, encode, instance_mutex_name, pipe_name};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, FreeLibrary, GetLastError, HMODULE,
};
use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
use windows_sys::Win32::System::LibraryLoader::{
    FreeLibraryAndExitThread, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleHandleExW,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateThread, OpenMutexW, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};

/// Long enough to absorb a brief dictionary page-in or staged build swap (~150-250 ms) without
/// resetting the pipe, while still well below Windows' hung-UI threshold.
const REQUEST_BUDGET: Duration = Duration::from_millis(350);
/// No key waits on the session a focus change opens. Abandoning it at the key budget dropped the
/// half-open session, so the next key paid for a new one and also reached the application as
/// English.
const WARM_BUDGET: Duration = Duration::from_secs(2);
/// Background notifications (`Clear` / `Disarm`) are fire-and-forget and may sit behind a `Warm`
/// job in the worker inbox. Using the key budget caused them to expire before submission
/// and drop a healthy pipe.
const NOTIFY_BUDGET: Duration = Duration::from_secs(2);
const SERVER_LAUNCH_COOLDOWN_MS: u64 = 10_000;
const BOOT_WARM_GRACE_MS: u64 = 120_000;
const PENDING: u8 = 0;
const SUBMITTED: u8 = 1;
const CANCELLED: u8 = 2;
static WORKERS: AtomicUsize = AtomicUsize::new(0);
static LAST_SERVER_LAUNCH_TICK: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum RequestError {
    /// The engine could not have processed this request.
    Unsent,
    /// The request may already have changed the engine. Do not replay it.
    Indeterminate,
    /// The engine rejected a submitted request. Do not replay it.
    Rejected(String),
}

type ResultFrame = Result<Frame, RequestError>;

enum Job {
    Warm,
    Notify(Request),
    Call {
        request: Request,
        phase: Arc<AtomicU8>,
        completion: mpsc::SyncSender<ResultFrame>,
    },
}

struct Work {
    job: Job,
    deadline: Instant,
}

struct Queue {
    inbox: mpsc::Sender<Work>,
    closed: Arc<AtomicBool>,
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

pub struct Client {
    pipe_name: Arc<[u16]>,
    open_request: Arc<[u8]>,
    queue: Option<Queue>,
}

impl Client {
    pub fn new() -> io::Result<Self> {
        let path = std::env::current_exe()?;
        let application = path
            .file_name()
            .ok_or(io::ErrorKind::InvalidInput)?
            .to_string_lossy()
            .to_lowercase();
        Ok(Self {
            pipe_name: pipe_name()?.into(),
            open_request: encode(&Request::Open { application })?.into(),
            queue: None,
        })
    }

    pub fn warm(&mut self) {
        match self.start() {
            Ok(queue) => {
                let _ = queue.inbox.send(Work {
                    job: Job::Warm,
                    deadline: Instant::now() + WARM_BUDGET,
                });
            }
            Err(error) => {
                fault!("worker-start", "warm failed to start worker: {error}");
            }
        }
    }

    pub fn clear(&mut self) {
        self.notify(Request::Clear);
    }

    pub fn disarm(&mut self) {
        self.notify(Request::Disarm);
    }

    fn notify(&self, request: Request) {
        if let Some(queue) = &self.queue {
            let _ = queue.inbox.send(Work {
                job: Job::Notify(request),
                deadline: Instant::now() + NOTIFY_BUDGET,
            });
        }
    }

    pub fn reset(&mut self) {
        self.queue = None;
    }

    pub fn request(&mut self, request: Request) -> ResultFrame {
        let started = Instant::now();
        let deadline = started + REQUEST_BUDGET;
        let queue = self.start().map_err(|error| {
            fault!("worker-start", "request failed to start worker: {error}");
            RequestError::Unsent
        })?;
        let phase = Arc::new(AtomicU8::new(PENDING));
        let (completion, answer) = mpsc::sync_channel(0);
        queue
            .inbox
            .send(Work {
                deadline,
                job: Job::Call {
                    request,
                    phase: phase.clone(),
                    completion,
                },
            })
            .map_err(|_| {
                fault!("worker-inbox", "worker inbox closed before sending request");
                RequestError::Unsent
            })?;
        match answer.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => result,
            Err(recv_err) => {
                let elapsed_ms = started.elapsed().as_millis();
                match phase.compare_exchange(
                    PENDING,
                    CANCELLED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => {
                        fault!(
                            "ipc-timeout-unsent",
                            "request timed out after {elapsed_ms}ms before pipe submit ({recv_err:?}); key bypassed to app"
                        );
                        Err(RequestError::Unsent)
                    }
                    Err(_) => {
                        fault!(
                            "ipc-timeout-indeterminate",
                            "request timed out after {elapsed_ms}ms awaiting server reply ({recv_err:?}); resetting session"
                        );
                        Err(RequestError::Indeterminate)
                    }
                }
            }
        }
    }

    fn start(&mut self) -> io::Result<&Queue> {
        if let Some(ref queue) = self.queue {
            return Ok(queue);
        }
        let mut module = null_mut();
        if unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                worker_entry as *const u16,
                &mut module,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let (inbox, jobs) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let worker = Box::into_raw(Box::new(Worker {
            name: self.pipe_name.clone(),
            open_request: self.open_request.clone(),
            jobs,
            closed: closed.clone(),
            pipe: None,
            session_used: false,
            module,
        }));
        WORKERS.fetch_add(1, Ordering::Relaxed);
        let thread =
            unsafe { CreateThread(null(), 0, Some(worker_entry), worker.cast(), 0, null_mut()) };
        if thread.is_null() {
            let error = io::Error::last_os_error();
            WORKERS.fetch_sub(1, Ordering::Relaxed);
            unsafe {
                drop(Box::from_raw(worker));
                FreeLibrary(module);
            }
            return Err(error);
        }
        // The first TSF request can be waiting before this worker has done any pipe I/O.
        unsafe {
            SetThreadPriority(thread, THREAD_PRIORITY_ABOVE_NORMAL);
            CloseHandle(thread);
        }
        Ok(self.queue.insert(Queue { inbox, closed }))
    }
}

pub fn workers_alive() -> bool {
    WORKERS.load(Ordering::Relaxed) != 0
}

struct Worker {
    name: Arc<[u16]>,
    open_request: Arc<[u8]>,
    jobs: mpsc::Receiver<Work>,
    closed: Arc<AtomicBool>,
    pipe: Option<Pipe>,
    session_used: bool,
    module: HMODULE,
}

impl Worker {
    fn drop_pipe(&mut self) {
        self.pipe = None;
        self.session_used = false;
    }

    fn run(&mut self) {
        while let Ok(Work { job, deadline }) = self.jobs.recv() {
            if self.closed.load(Ordering::Acquire) {
                break;
            }
            match job {
                Job::Warm => {
                    if self.pipe.is_none() {
                        if Instant::now() < deadline {
                            self.prepare(deadline, "warm");
                        } else {
                            trace!("warm job expired before start");
                        }
                    }
                }
                Job::Notify(request) => {
                    if let Some(pipe) = &mut self.pipe {
                        let kind = match request {
                            Request::Clear => "clear",
                            Request::Disarm => "disarm",
                            _ => "notify",
                        };
                        let is_clear = matches!(request, Request::Clear);
                        let encoded = match encode(&request) {
                            Ok(encoded) => encoded,
                            Err(error) => {
                                fault!("ipc-notify", "{kind} notify encode error: {error}");
                                self.drop_pipe();
                                continue;
                            }
                        };
                        match pipe.exchange(&encoded, deadline, || true) {
                            Ok(Some(Reply::Input(_))) => {}
                            Ok(None) => {
                                if is_clear && self.session_used {
                                    fault!(
                                        "ipc-notify",
                                        "clear notify expired before submit, dropping pipe"
                                    );
                                    self.drop_pipe();
                                } else {
                                    trace!("{kind} notify expired before submit; keeping pipe");
                                }
                            }
                            Ok(Some(Reply::Error(message))) => {
                                fault!("ipc-notify", "{kind} notify rejected by server: {message}");
                                self.drop_pipe();
                            }
                            Ok(Some(Reply::Control(_))) => {
                                fault!(
                                    "ipc-notify",
                                    "unexpected control reply to {kind} notify, dropping pipe"
                                );
                                self.drop_pipe();
                            }
                            Err(ExchangeError::DisconnectedBeforeSend(error)) => {
                                // Server restarted or exited; the old session is already gone.
                                trace!("{kind} notify saw server disconnect: {error}");
                                self.drop_pipe();
                            }
                            Err(ExchangeError::Io(error)) if pipe::is_disconnected(&error) => {
                                trace!("{kind} notify pipe disconnected: {error}");
                                self.drop_pipe();
                            }
                            Err(ExchangeError::Io(error)) => {
                                fault!(
                                    "ipc-notify",
                                    "{kind} notify pipe error, dropping pipe: {error}"
                                );
                                self.drop_pipe();
                            }
                        }
                    }
                }
                Job::Call {
                    request,
                    phase,
                    completion,
                } => {
                    let result = self.call(request, &phase, deadline);
                    if completion.send(result).is_err()
                        && phase.load(Ordering::Acquire) == SUBMITTED
                    {
                        self.drop_pipe();
                    }
                }
            }
        }
    }

    fn open_pipe(&self, deadline: Instant, via: &str) -> Option<Pipe> {
        let started = Instant::now();
        let mut launched = false;
        loop {
            match Pipe::open(&self.name, deadline) {
                Ok(pipe) => return Some(pipe),
                Err(error) => {
                    if error.kind() == io::ErrorKind::NotFound {
                        let starting = server_instance_starting(&self.name);
                        if !starting && !launched {
                            launched = maybe_start_installed_server();
                        }
                        if starting || launched || via == "call-reconnect" {
                            let remaining = deadline.saturating_duration_since(Instant::now());
                            if !remaining.is_zero() {
                                std::thread::sleep(remaining.min(Duration::from_millis(40)));
                                if Instant::now() < deadline {
                                    continue;
                                }
                            }
                        }
                    } else if pipe::is_disconnected(&error) {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if !remaining.is_zero() {
                            std::thread::sleep(remaining.min(Duration::from_millis(20)));
                            if Instant::now() < deadline {
                                continue;
                            }
                        }
                    }
                    if should_suppress_boot_warm(via, unsafe { GetTickCount64() }, &error) {
                        trace!(
                            "server pipe not ready yet during boot warm (elapsed={}ms): {error}",
                            started.elapsed().as_millis()
                        );
                    } else {
                        fault!(
                            "pipe-open",
                            "failed to open server pipe (via={via}, elapsed={}ms): {error}",
                            started.elapsed().as_millis()
                        );
                    }
                    return None;
                }
            }
        }
    }

    fn prepare(&mut self, deadline: Instant, via: &str) -> Option<&mut Pipe> {
        if self.pipe.is_none() {
            let started = Instant::now();
            for attempt in 0..2 {
                let mut pipe = self.open_pipe(deadline, via)?;
                let opened = pipe.exchange(&self.open_request, deadline, || true);
                if matches!(opened, Ok(Some(Reply::Input(_)))) {
                    trace!("session opened");
                    self.pipe = Some(pipe);
                    self.session_used = false;
                    return self.pipe.as_mut();
                }
                let disconnected = matches!(
                    &opened,
                    Err(ExchangeError::DisconnectedBeforeSend(_))
                ) || matches!(
                    &opened,
                    Err(ExchangeError::Io(error)) if pipe::is_disconnected(error)
                );
                if attempt == 0 && disconnected && Instant::now() < deadline {
                    trace!("pipe disconnected during session open; retrying");
                    continue;
                }
                let reason = match &opened {
                    Err(ExchangeError::DisconnectedBeforeSend(error))
                    | Err(ExchangeError::Io(error)) => format!("{error}"),
                    Ok(None) => "deadline expired before open submit".into(),
                    Ok(Some(Reply::Error(message))) => format!("server error: {message}"),
                    Ok(Some(_)) => "unexpected reply".into(),
                };
                if should_suppress_boot_warm_open(via, unsafe { GetTickCount64() }, &opened) {
                    trace!(
                        "session open not ready yet during boot warm (elapsed={}ms): {reason}",
                        started.elapsed().as_millis()
                    );
                } else {
                    fault!(
                        "session-open",
                        "failed to open Rime session (via={via}, elapsed={}ms): {reason}",
                        started.elapsed().as_millis()
                    );
                }
                return None;
            }
        }
        self.pipe.as_mut()
    }

    fn call(&mut self, request: Request, phase: &AtomicU8, deadline: Instant) -> ResultFrame {
        if phase.load(Ordering::Acquire) == CANCELLED {
            return Err(RequestError::Unsent);
        }
        let request = encode(&request).map_err(|error| {
            fault!("ipc-encode", "failed to encode request: {error}");
            RequestError::Unsent
        })?;
        for attempt in 0..2 {
            let had_pipe = self.pipe.is_some();
            let via = if attempt == 0 { "call" } else { "call-reconnect" };
            let pipe = self.prepare(deadline, via).ok_or(RequestError::Unsent)?;
            let mut submitted = false;
            match pipe.exchange(&request, deadline, || {
                let ok = phase
                    .compare_exchange(PENDING, SUBMITTED, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok();
                if ok {
                    submitted = true;
                }
                ok
            }) {
                Ok(Some(Reply::Input(result))) => {
                    self.session_used = true;
                    return Ok(result);
                }
                Ok(None) => {
                    if phase.load(Ordering::Acquire) != CANCELLED {
                        fault!(
                            "ipc-deadline-unsent",
                            "request expired before pipe submit; key bypassed to app"
                        );
                    }
                    return Err(RequestError::Unsent);
                }
                Ok(Some(Reply::Error(message))) => {
                    fault!("server-rejected", "server rejected request: {message}");
                    self.drop_pipe();
                    return Err(RequestError::Rejected(message));
                }
                Err(ExchangeError::DisconnectedBeforeSend(error)) => {
                    self.drop_pipe();
                    // Cached pipe died before this request was sent (e.g. server restarted for an
                    // update). Re-open and retry once so even the very first key succeeds cleanly.
                    let phase_ready = phase.load(Ordering::Acquire) == PENDING
                        || phase
                            .compare_exchange(
                                SUBMITTED,
                                PENDING,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            )
                            .is_ok();
                    if attempt == 0 && had_pipe && Instant::now() < deadline && phase_ready {
                        trace!("cached pipe disconnected before send ({error}); reconnecting");
                        continue;
                    }
                    fault!("ipc-io", "pipe disconnected before send: {error}");
                    return Err(RequestError::Unsent);
                }
                Err(ExchangeError::Io(error)) => {
                    if submitted {
                        self.session_used = true;
                    }
                    fault!("ipc-io", "pipe exchange failed: {error}");
                    self.drop_pipe();
                    return Err(RequestError::Indeterminate);
                }
                Ok(Some(Reply::Control(_))) => {
                    fault!("ipc-protocol", "unexpected control reply for input request");
                    self.drop_pipe();
                    return Err(RequestError::Indeterminate);
                }
            }
        }
        Err(RequestError::Unsent)
    }
}

fn should_suppress_boot_warm(via: &str, tick_ms: u64, error: &io::Error) -> bool {
    via == "warm"
        && tick_ms < BOOT_WARM_GRACE_MS
        && (error.kind() == io::ErrorKind::NotFound
            || pipe::is_timeout(error)
            || pipe::is_disconnected(error))
}

fn should_suppress_boot_warm_open(
    via: &str,
    tick_ms: u64,
    opened: &Result<Option<Reply>, ExchangeError>,
) -> bool {
    if via != "warm" || tick_ms >= BOOT_WARM_GRACE_MS {
        return false;
    }
    match opened {
        Ok(None) | Err(ExchangeError::DisconnectedBeforeSend(_)) => true,
        Err(ExchangeError::Io(error)) => pipe::is_timeout(error) || pipe::is_disconnected(error),
        _ => false,
    }
}

/// True when a server instance for `pipe_name` already holds its session-local instance mutex
/// (for example while warming dictionaries during boot or restart before opening the pipe).
fn server_instance_starting(pipe_name: &[u16]) -> bool {
    let mutex_name = instance_mutex_name(pipe_name, "Instance");
    let handle = unsafe { OpenMutexW(SYNCHRONIZE, 0, mutex_name.as_ptr()) };
    if !handle.is_null() {
        unsafe { CloseHandle(handle) };
        return true;
    }
    unsafe { GetLastError() == ERROR_ACCESS_DENIED }
}

/// Ensures the installed server is starting when a Medium-integrity host cannot find the pipe.
/// Returns true if an installed server launch was attempted (or was already triggered recently).
fn maybe_start_installed_server() -> bool {
    let Some(server) = peer::installed_server_exe_if_medium_integrity() else {
        return false;
    };
    let now = unsafe { GetTickCount64() }.max(1);
    let last = LAST_SERVER_LAUNCH_TICK.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < SERVER_LAUNCH_COOLDOWN_MS {
        return true;
    }
    if LAST_SERVER_LAUNCH_TICK
        .compare_exchange(last, now, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return true;
    }
    let mut command = Command::new(&server);
    if let Some(dir) = server.parent() {
        command.current_dir(dir);
    }
    match command
        .arg("--start-installed")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => {
            trace!("triggered on-demand server start");
            true
        }
        Err(error) => {
            trace!("on-demand server start failed: {error}");
            false
        }
    }
}

unsafe extern "system" fn worker_entry(argument: *mut c_void) -> u32 {
    let mut worker = unsafe { Box::from_raw(argument.cast::<Worker>()) };
    worker.run();
    let module = worker.module;
    drop(worker);
    WORKERS.fetch_sub(1, Ordering::Relaxed);
    unsafe { FreeLibraryAndExitThread(module, 0) };
}
