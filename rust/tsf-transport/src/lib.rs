#![cfg(windows)]

mod wire;

use std::ffi::c_void;
use std::num::NonZeroU32;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    FreeLibraryAndExitThread, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::CreateThread;
use wire::{END_SESSION, KEY, Packet, Pipe, request, start_request};

const PENDING: u8 = 0;
const SUBMITTED: u8 = 1;
const CANCELLED: u8 = 2;
const CONTROL_BUDGET: Duration = Duration::from_millis(1500);
const PREPARE_BUDGET: Duration = Duration::from_millis(3000);

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Command {
    Key = KEY,
    FocusIn = 0x8006,
    FocusOut = 0x8007,
    Caret = 0x8008,
    Clear = 0x800c,
    Tray = 0x800d,
    Select = 0x800e,
    Highlight = 0x800f,
    Page = 0x8010,
}

impl TryFrom<u32> for Command {
    type Error = ();

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Ok(match value {
            KEY => Self::Key,
            0x8006 => Self::FocusIn,
            0x8007 => Self::FocusOut,
            0x8008 => Self::Caret,
            0x800c => Self::Clear,
            0x800d => Self::Tray,
            0x800e => Self::Select,
            0x800f => Self::Highlight,
            0x8010 => Self::Page,
            _ => return Err(()),
        })
    }
}

struct Reply {
    initial: Box<[u16]>,
    packet: Packet,
}

enum Outcome {
    NotSent,
    Replied(Reply),
    Uncertain,
}

struct Work {
    deadline: Instant,
    kind: WorkKind,
}

enum WorkKind {
    Prepare,
    Notify(Command, u32),
    Ask {
        command: Command,
        parameter: u32,
        phase: Arc<AtomicU8>,
        answer: mpsc::SyncSender<Outcome>,
    },
}

struct Session {
    pipe: Pipe,
    id: NonZeroU32,
    initial: Box<[u16]>,
}

struct Worker {
    name: Arc<[u16]>,
    start: Arc<[u32]>,
    inbox: mpsc::Receiver<Work>,
    closing: Arc<AtomicBool>,
    session: Option<Session>,
    module: HMODULE,
}

impl Worker {
    fn ensure_session(&mut self, deadline: Instant) -> Option<&mut Session> {
        if self.session.is_none() {
            let mut pipe = Pipe::open(&self.name, deadline).ok()?;
            let initial = pipe.exchange(&self.start, deadline).ok()?;
            let id = NonZeroU32::new(initial.value)?;
            self.session = Some(Session {
                pipe,
                id,
                initial: initial.body,
            });
        }
        self.session.as_mut()
    }

    fn run(&mut self) {
        while let Ok(Work { deadline, kind }) = self.inbox.recv() {
            if self.closing.load(Ordering::Acquire) {
                break;
            }
            if Instant::now() >= deadline {
                // A lost clear or focus change must not leave that composition reusable.
                if matches!(kind, WorkKind::Notify(command, _) if command != Command::Caret) {
                    self.end_session();
                }
                continue;
            }
            match kind {
                WorkKind::Prepare => {
                    self.ensure_session(deadline);
                }
                WorkKind::Notify(command, parameter) => {
                    if let Some(session) = &mut self.session {
                        let frame = request(command as u32, parameter, session.id.get());
                        let result = session.pipe.exchange(&frame, deadline);
                        if result.is_err()
                            || (command == Command::Key
                                && result.is_ok_and(|packet| packet.session_unavailable()))
                        {
                            self.session = None;
                        }
                    }
                }
                WorkKind::Ask {
                    command,
                    parameter,
                    phase,
                    answer,
                } => {
                    let outcome = self.ask(command, parameter, &phase, deadline);
                    if answer.send(outcome).is_err() && phase.load(Ordering::Acquire) == SUBMITTED {
                        self.end_session();
                    }
                }
            }
        }
        self.end_session();
    }

    fn ask(
        &mut self,
        command: Command,
        parameter: u32,
        phase: &AtomicU8,
        deadline: Instant,
    ) -> Outcome {
        if phase.load(Ordering::Acquire) == CANCELLED {
            return Outcome::NotSent;
        }
        let Some(session) = self.ensure_session(deadline) else {
            return Outcome::NotSent;
        };
        // After this claim the caller cannot pass the key through, even if it times out.
        if Instant::now() >= deadline
            || phase
                .compare_exchange(PENDING, SUBMITTED, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Outcome::NotSent;
        }
        let frame = request(command as u32, parameter, session.id.get());
        match session.pipe.exchange(&frame, deadline) {
            Ok(packet) if command == Command::Key && packet.session_unavailable() => {
                self.session = None;
                Outcome::NotSent
            }
            Ok(packet) => Outcome::Replied(Reply {
                initial: std::mem::take(&mut session.initial),
                packet,
            }),
            Err(_) => {
                self.session = None;
                Outcome::Uncertain
            }
        }
    }

    fn end_session(&mut self) {
        if let Some(mut session) = self.session.take() {
            let frame = request(END_SESSION, 0, session.id.get());
            let _ = session
                .pipe
                .exchange(&frame, Instant::now() + CONTROL_BUDGET);
        }
    }
}

unsafe extern "system" fn worker_entry(context: *mut c_void) -> u32 {
    let mut worker = unsafe { Box::from_raw(context.cast::<Worker>()) };
    worker.run();
    let module = worker.module;
    drop(worker);
    // The host can release its TSF DLL as soon as Deactivate returns.
    unsafe { FreeLibraryAndExitThread(module, 0) };
}

struct WorkQueue {
    sender: mpsc::Sender<Work>,
    closing: Arc<AtomicBool>,
}

impl Drop for WorkQueue {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
    }
}

struct Client {
    name: Arc<[u16]>,
    start: Arc<[u32]>,
    worker: Option<WorkQueue>,
}

impl Client {
    fn new(name: &[u16], metadata: &[u16]) -> Self {
        Self {
            name: name.into(),
            start: start_request(metadata).into(),
            worker: None,
        }
    }

    fn start_worker(&mut self) -> Option<&mpsc::Sender<Work>> {
        if self.worker.is_none() {
            let mut module = null_mut();
            if unsafe {
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                    worker_entry as *const u16,
                    &mut module,
                )
            } == 0
            {
                return None;
            }
            let (sender, inbox) = mpsc::channel();
            let closing = Arc::new(AtomicBool::new(false));
            let worker = Box::new(Worker {
                name: self.name.clone(),
                start: self.start.clone(),
                inbox,
                closing: closing.clone(),
                session: None,
                module,
            });
            let raw = Box::into_raw(worker);
            let thread =
                unsafe { CreateThread(null(), 0, Some(worker_entry), raw.cast(), 0, null_mut()) };
            if thread.is_null() {
                unsafe {
                    drop(Box::from_raw(raw));
                    windows_sys::Win32::Foundation::FreeLibrary(module);
                }
                return None;
            }
            unsafe { CloseHandle(thread) };
            self.worker = Some(WorkQueue { sender, closing });
        }
        self.worker.as_ref().map(|worker| &worker.sender)
    }

    fn prepare(&mut self) {
        if let Some(worker) = self.start_worker() {
            let _ = worker.send(Work {
                deadline: Instant::now() + PREPARE_BUDGET,
                kind: WorkKind::Prepare,
            });
        }
    }

    fn notify(&self, command: Command, parameter: u32) {
        if let Some(worker) = &self.worker {
            let _ = worker.sender.send(Work {
                deadline: Instant::now() + CONTROL_BUDGET,
                kind: WorkKind::Notify(command, parameter),
            });
        }
    }

    fn ask(&mut self, command: Command, parameter: u32, budget: Duration) -> Outcome {
        let deadline = Instant::now() + budget;
        let Some(worker) = self.start_worker() else {
            return Outcome::NotSent;
        };
        let phase = Arc::new(AtomicU8::new(PENDING));
        let (answer, reply) = mpsc::sync_channel(0);
        if worker
            .send(Work {
                deadline,
                kind: WorkKind::Ask {
                    command,
                    parameter,
                    phase: phase.clone(),
                    answer,
                },
            })
            .is_err()
        {
            return Outcome::NotSent;
        }
        if let Ok(outcome) = reply.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            return outcome;
        }
        match phase.compare_exchange(PENDING, CANCELLED, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Outcome::NotSent,
            Err(_) => Outcome::Uncertain,
        }
    }
}

#[repr(C)]
struct Buffer {
    data: *mut u16,
    size: usize,
}

impl From<Box<[u16]>> for Buffer {
    fn from(words: Box<[u16]>) -> Self {
        let size = words.len();
        let data = if size == 0 {
            null_mut()
        } else {
            Box::into_raw(words).cast::<u16>()
        };
        Self { data, size }
    }
}

#[repr(C)]
struct ResultData {
    value: u32,
    initial: Buffer,
    body: Buffer,
}

// The C++ adapter owns each handle and calls it from one TSF apartment. It passes
// live UTF-16 slices (including one terminating NUL) and owns each returned buffer.
#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_new(
    name: *const u16,
    name_len: usize,
    metadata: *const u16,
    metadata_len: usize,
) -> *mut Client {
    let name = unsafe { std::slice::from_raw_parts(name, name_len) };
    let metadata = unsafe { std::slice::from_raw_parts(metadata, metadata_len) };
    debug_assert!(name.last() == Some(&0) && metadata.last() == Some(&0));
    Box::into_raw(Box::new(Client::new(name, metadata)))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_prepare(client: &mut Client) {
    client.prepare();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_notify(client: &Client, command: u32, parameter: u32) {
    if let Ok(command) = Command::try_from(command) {
        client.notify(command, parameter);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_request(
    client: &mut Client,
    command: u32,
    parameter: u32,
    ms: u32,
    data: &mut ResultData,
) -> u32 {
    let Ok(command) = Command::try_from(command) else {
        return 0;
    };
    match client.ask(command, parameter, Duration::from_millis(ms.into())) {
        Outcome::NotSent => 0,
        Outcome::Replied(reply) => {
            *data = ResultData {
                value: reply.packet.value,
                initial: reply.initial.into(),
                body: reply.packet.body.into(),
            };
            1
        }
        Outcome::Uncertain => 2,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_end(client: &mut Client) {
    client.worker = None;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_delete(client: *mut Client) {
    unsafe { drop(Box::from_raw(client)) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn weasel_tsf_free_buffer(buffer: Buffer) {
    if buffer.size != 0 {
        let slice = std::ptr::slice_from_raw_parts_mut(buffer.data, buffer.size);
        unsafe { drop(Box::from_raw(slice)) };
    }
}

#[cfg(test)]
mod tests;
