use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Mutex;
use std::thread;
use weasel_native_protocol::{MAX_MESSAGE, decode_request};

static FAULT_TEST_LOCK: Mutex<()> = Mutex::new(());
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_MESSAGE,
};

#[test]
fn warm_returns_before_open_reply_and_timed_out_key_is_never_replayed() {
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.NativeClientTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_MESSAGE as u32,
            MAX_MESSAGE as u32,
            0,
            null(),
        )
    };
    assert_ne!(pipe, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
    let pipe = unsafe { OwnedHandle::from_raw_handle(pipe) };
    let (observed, events) = mpsc::channel();
    let (release, reply_open) = mpsc::channel();
    let test_deadline = Duration::from_secs(5);
    let peer = thread::spawn(move || {
        let pipe = pipe.as_raw_handle();
        assert!(unsafe {
            ConnectNamedPipe(pipe, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        });
        let mut buffer = [0u8; 512];
        let mut count = 0;
        let mut read = || {
            if unsafe {
                ReadFile(
                    pipe,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut count,
                    null_mut(),
                )
            } == 0
            {
                return Err(unsafe { GetLastError() });
            }
            Ok(decode_request(&buffer[..count as usize]).unwrap())
        };
        assert!(matches!(read(), Ok(Request::Open { .. })));
        observed.send("opened").unwrap();
        reply_open.recv_timeout(test_deadline).unwrap();
        let response = encode(&Reply::Input(Frame {
            handled: false,
            ascii_mode: false,
            commit: None,
            composition: None,
            menu: None,
            colors: Default::default(),
        }))
        .unwrap();
        let mut written = 0;
        assert_ne!(
            unsafe {
                WriteFile(
                    pipe,
                    response.as_ptr(),
                    response.len() as u32,
                    &mut written,
                    null_mut(),
                )
            },
            0
        );
        assert_eq!(written, response.len() as u32);
        assert!(matches!(
            read(),
            Ok(Request::Key {
                keysym: 0x31,
                modifiers: 0
            })
        ));
        observed.send("key submitted").unwrap();
        assert!(matches!(read(), Err(ERROR_BROKEN_PIPE | ERROR_NO_DATA)));
    });
    let mut client = Client {
        pipe_name: name.into(),
        open_request: encode(&Request::Open {
            application: "native-client-test.exe".into(),
        })
        .unwrap()
        .into(),
        queue: None,
    };
    client.warm();
    assert_eq!(events.recv_timeout(test_deadline).unwrap(), "opened");
    release.send(()).unwrap();
    assert!(matches!(
        client.request(Request::Key {
            keysym: 0x31,
            modifiers: 0
        }),
        Err(RequestError::Indeterminate)
    ));
    assert_eq!(events.recv_timeout(test_deadline).unwrap(), "key submitted");
    drop(client);
    peer.join().unwrap();
}

#[test]
fn clear_queued_behind_slow_warm_succeeds_without_dropping_pipe() {
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.NativeClientNotifyTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_MESSAGE as u32,
            MAX_MESSAGE as u32,
            0,
            null(),
        )
    };
    assert_ne!(pipe, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
    let pipe = unsafe { OwnedHandle::from_raw_handle(pipe) };
    let (observed, events) = mpsc::channel();
    let test_deadline = Duration::from_secs(5);
    let peer = thread::spawn(move || {
        let pipe = pipe.as_raw_handle();
        assert!(unsafe {
            ConnectNamedPipe(pipe, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        });
        let mut buffer = [0u8; 512];
        let mut count = 0;
        let reply = encode(&Reply::Input(Frame {
            handled: false,
            ascii_mode: false,
            commit: None,
            composition: None,
            menu: None,
            colors: Default::default(),
        }))
        .unwrap();
        let mut read = || {
            assert_ne!(
                unsafe {
                    ReadFile(
                        pipe,
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                        &mut count,
                        null_mut(),
                    )
                },
                0
            );
            decode_request(&buffer[..count as usize]).unwrap()
        };
        let write_ok = || {
            let mut written = 0;
            assert_ne!(
                unsafe {
                    WriteFile(
                        pipe,
                        reply.as_ptr(),
                        reply.len() as u32,
                        &mut written,
                        null_mut(),
                    )
                },
                0
            );
        };
        assert!(matches!(read(), Request::Open { .. }));
        // Hold Open longer than REQUEST_BUDGET (350 ms) while Clear is already queued.
        thread::sleep(Duration::from_millis(420));
        write_ok();
        assert!(matches!(read(), Request::Clear));
        write_ok();
        observed.send("cleared").unwrap();
    });
    let mut client = Client {
        pipe_name: name.into(),
        open_request: encode(&Request::Open {
            application: "native-client-notify-test.exe".into(),
        })
        .unwrap()
        .into(),
        queue: None,
    };
    client.warm();
    client.clear();
    assert_eq!(events.recv_timeout(test_deadline).unwrap(), "cleared");
    drop(client);
    peer.join().unwrap();
}

#[test]
fn call_reconnects_transparently_after_server_restart() {
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.NativeClientReconnectTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let server_name = name.clone();
    let create_pipe = move || {
        let pipe = unsafe {
            CreateNamedPipeW(
                server_name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                2,
                MAX_MESSAGE as u32,
                MAX_MESSAGE as u32,
                0,
                null(),
            )
        };
        assert_ne!(pipe, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
        unsafe { OwnedHandle::from_raw_handle(pipe) }
    };

    let pipe1 = create_pipe();
    let (ready_tx, ready_rx) = mpsc::channel();
    let test_deadline = Duration::from_secs(5);
    let peer = thread::spawn(move || {
        let serve_one = |pipe: &OwnedHandle| {
            let raw = pipe.as_raw_handle();
            assert!(unsafe {
                ConnectNamedPipe(raw, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
            });
            let mut buffer = [0u8; 512];
            let mut count = 0;
            assert_ne!(
                unsafe {
                    ReadFile(
                        raw,
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                        &mut count,
                        null_mut(),
                    )
                },
                0
            );
            decode_request(&buffer[..count as usize]).unwrap()
        };
        let reply_frame = |pipe: &OwnedHandle, handled: bool| {
            let response = encode(&Reply::Input(Frame {
                handled,
                ascii_mode: false,
                commit: None,
                composition: None,
                menu: None,
                colors: Default::default(),
            }))
            .unwrap();
            let mut written = 0;
            assert_ne!(
                unsafe {
                    WriteFile(
                        pipe.as_raw_handle(),
                        response.as_ptr(),
                        response.len() as u32,
                        &mut written,
                        null_mut(),
                    )
                },
                0
            );
        };

        // First server instance accepts Open, then exits (drops pipe1) and new server opens pipe2.
        assert!(matches!(serve_one(&pipe1), Request::Open { .. }));
        reply_frame(&pipe1, false);
        let pipe2 = create_pipe();
        drop(pipe1);
        ready_tx.send(()).unwrap();

        // Second server instance receives the reconnected Open and the retried Key!
        assert!(matches!(serve_one(&pipe2), Request::Open { .. }));
        reply_frame(&pipe2, false);
        let mut buffer = [0u8; 512];
        let mut count = 0;
        assert_ne!(
            unsafe {
                ReadFile(
                    pipe2.as_raw_handle(),
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut count,
                    null_mut(),
                )
            },
            0
        );
        assert!(matches!(
            decode_request(&buffer[..count as usize]).unwrap(),
            Request::Key {
                keysym: 0x61,
                modifiers: 0
            }
        ));
        reply_frame(&pipe2, true);
    });

    let mut client = Client {
        pipe_name: name.into(),
        open_request: encode(&Request::Open {
            application: "native-client-reconnect-test.exe".into(),
        })
        .unwrap()
        .into(),
        queue: None,
    };
    client.warm();
    ready_rx.recv_timeout(test_deadline).unwrap();
    // Give the OS a moment to propagate the closed server handle before the next key arrives.
    thread::sleep(Duration::from_millis(20));
    let frame = client
        .request(Request::Key {
            keysym: 0x61,
            modifiers: 0,
        })
        .expect("first key after server restart should reconnect and succeed");
    assert!(frame.handled);
    drop(client);
    peer.join().unwrap();
}

#[test]
fn boot_warm_suppresses_not_found_and_timeout_only_during_grace_window() {
    use windows_sys::Win32::Foundation::{
        ERROR_BAD_PIPE, ERROR_SEM_TIMEOUT, ERROR_TIMEOUT, WAIT_TIMEOUT,
    };

    let not_found = io::Error::from(io::ErrorKind::NotFound);
    let os_timeout = io::Error::from_raw_os_error(ERROR_TIMEOUT as i32);
    let sem_timeout = io::Error::from_raw_os_error(ERROR_SEM_TIMEOUT as i32);
    let wait_timeout = io::Error::from_raw_os_error(WAIT_TIMEOUT as i32);
    let bad_pipe = io::Error::from_raw_os_error(ERROR_BAD_PIPE as i32);
    let timed_out = io::Error::from(io::ErrorKind::TimedOut);
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);

    assert!(pipe::is_timeout(&wait_timeout));
    assert!(should_suppress_boot_warm("warm", 36_203, &not_found));
    assert!(should_suppress_boot_warm("warm", 36_203, &os_timeout));
    assert!(should_suppress_boot_warm("warm", 36_203, &sem_timeout));
    assert!(should_suppress_boot_warm("warm", 36_203, &wait_timeout));
    assert!(should_suppress_boot_warm("warm", 36_203, &bad_pipe));
    assert!(should_suppress_boot_warm("warm", 36_203, &timed_out));

    // Real permission errors must still be logged during boot warm.
    assert!(!should_suppress_boot_warm("warm", 36_203, &denied));
    // After the boot grace window, timeouts and NotFound must be logged.
    assert!(!should_suppress_boot_warm(
        "warm",
        BOOT_WARM_GRACE_MS,
        &not_found
    ));
    assert!(!should_suppress_boot_warm(
        "warm",
        BOOT_WARM_GRACE_MS,
        &os_timeout
    ));
    assert!(!should_suppress_boot_warm(
        "warm",
        BOOT_WARM_GRACE_MS,
        &wait_timeout
    ));
    // Keystroke calls must never be suppressed even during boot.
    assert!(!should_suppress_boot_warm("call", 36_203, &not_found));
    assert!(!should_suppress_boot_warm("call", 36_203, &os_timeout));
    assert!(!should_suppress_boot_warm(
        "call-reconnect",
        36_203,
        &os_timeout
    ));

    // Session-open timeouts/disconnects during boot warm are also suppressed.
    assert!(should_suppress_boot_warm_open("warm", 36_203, &Ok(None)));
    assert!(should_suppress_boot_warm_open(
        "warm",
        36_203,
        &Err(ExchangeError::Io(io::Error::from_raw_os_error(
            WAIT_TIMEOUT as i32
        )))
    ));
    assert!(should_suppress_boot_warm_open(
        "warm",
        36_203,
        &Err(ExchangeError::DisconnectedBeforeSend(
            io::Error::from_raw_os_error(ERROR_BAD_PIPE as i32)
        ))
    ));
    assert!(!should_suppress_boot_warm_open(
        "warm",
        36_203,
        &Ok(Some(Reply::Error("engine error".into())))
    ));
    assert!(!should_suppress_boot_warm_open(
        "warm",
        BOOT_WARM_GRACE_MS,
        &Ok(None)
    ));
    assert!(!should_suppress_boot_warm_open("call", 36_203, &Ok(None)));
}

#[test]
fn expired_queued_warm_skips_pipe_open_without_fault() {
    let _guard = FAULT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    trace::reset_faults_for_test();
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.ExpiredWarmTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let (inbox, jobs) = mpsc::channel();
    let closed = Arc::new(AtomicBool::new(false));
    inbox
        .send(Work {
            job: Job::Warm,
            deadline: Instant::now() - Duration::from_millis(1),
        })
        .unwrap();
    drop(inbox);

    let mut worker = Worker {
        name: name.into(),
        open_request: encode(&Request::Open {
            application: "expired-warm-test.exe".into(),
        })
        .unwrap()
        .into(),
        jobs,
        closed,
        pipe: None,
        session_used: false,
        module: null_mut(),
    };
    worker.run();

    assert_eq!(trace::fault_count_for_test("pipe-open"), 0);
}

#[test]
fn expired_clear_on_fresh_pipe_keeps_pipe_without_fault() {
    let _guard = FAULT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    trace::reset_faults_for_test();
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.FreshClearTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_MESSAGE as u32,
            MAX_MESSAGE as u32,
            0,
            null(),
        )
    };
    assert_ne!(pipe, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
    let pipe = unsafe { OwnedHandle::from_raw_handle(pipe) };
    let (done_tx, done_rx) = mpsc::channel();
    let peer = thread::spawn(move || {
        let raw = pipe.as_raw_handle();
        assert!(unsafe {
            ConnectNamedPipe(raw, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        });
        let mut buffer = [0u8; 512];
        let mut count = 0;
        assert_ne!(
            unsafe { ReadFile(raw, buffer.as_mut_ptr(), buffer.len() as u32, &mut count, null_mut()) },
            0
        );
        assert!(matches!(
            decode_request(&buffer[..count as usize]).unwrap(),
            Request::Open { .. }
        ));
        let reply = encode(&Reply::Input(Frame {
            handled: false,
            ascii_mode: false,
            commit: None,
            composition: None,
            menu: None,
            colors: Default::default(),
        }))
        .unwrap();
        let mut written = 0;
        assert_ne!(
            unsafe { WriteFile(raw, reply.as_ptr(), reply.len() as u32, &mut written, null_mut()) },
            0
        );
        let _ = done_rx.recv_timeout(Duration::from_secs(5));
    });

    let (inbox, jobs) = mpsc::channel();
    let closed = Arc::new(AtomicBool::new(false));
    inbox
        .send(Work {
            job: Job::Warm,
            deadline: Instant::now() + Duration::from_secs(2),
        })
        .unwrap();
    inbox
        .send(Work {
            job: Job::Notify(Request::Clear),
            deadline: Instant::now() - Duration::from_millis(1),
        })
        .unwrap();
    drop(inbox);

    let mut worker = Worker {
        name: name.into(),
        open_request: encode(&Request::Open {
            application: "fresh-clear-test.exe".into(),
        })
        .unwrap()
        .into(),
        jobs,
        closed,
        pipe: None,
        session_used: false,
        module: null_mut(),
    };
    worker.run();

    assert!(worker.pipe.is_some());
    assert_eq!(trace::fault_count_for_test("ipc-notify"), 0);
    let _ = done_tx.send(());
    drop(worker);
    peer.join().unwrap();
}

#[test]
fn prepare_retries_when_server_disconnects_during_open() {
    let _guard = FAULT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    trace::reset_faults_for_test();
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.OpenRetryTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let server_name = name.clone();
    let create_pipe = move || {
        let pipe = unsafe {
            CreateNamedPipeW(
                server_name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                2,
                MAX_MESSAGE as u32,
                MAX_MESSAGE as u32,
                0,
                null(),
            )
        };
        assert_ne!(pipe, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
        unsafe { OwnedHandle::from_raw_handle(pipe) }
    };

    let pipe1 = create_pipe();
    let pipe2 = create_pipe();
    let peer = thread::spawn(move || {
        // First pipe accepts connection and immediately closes (simulating server shutdown).
        assert!(unsafe {
            ConnectNamedPipe(pipe1.as_raw_handle(), null_mut()) != 0
                || GetLastError() == ERROR_PIPE_CONNECTED
        });
        drop(pipe1);

        // Second pipe answers Request::Open cleanly.
        let raw = pipe2.as_raw_handle();
        assert!(unsafe {
            ConnectNamedPipe(raw, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        });
        let mut buffer = [0u8; 512];
        let mut count = 0;
        assert_ne!(
            unsafe { ReadFile(raw, buffer.as_mut_ptr(), buffer.len() as u32, &mut count, null_mut()) },
            0
        );
        assert!(matches!(
            decode_request(&buffer[..count as usize]).unwrap(),
            Request::Open { .. }
        ));
        let reply = encode(&Reply::Input(Frame {
            handled: false,
            ascii_mode: false,
            commit: None,
            composition: None,
            menu: None,
            colors: Default::default(),
        }))
        .unwrap();
        let mut written = 0;
        assert_ne!(
            unsafe { WriteFile(raw, reply.as_ptr(), reply.len() as u32, &mut written, null_mut()) },
            0
        );
    });

    let (_inbox, jobs) = mpsc::channel();
    let mut worker = Worker {
        name: name.into(),
        open_request: encode(&Request::Open {
            application: "open-retry-test.exe".into(),
        })
        .unwrap()
        .into(),
        jobs,
        closed: Arc::new(AtomicBool::new(false)),
        pipe: None,
        session_used: false,
        module: null_mut(),
    };
    assert!(
        worker
            .prepare(Instant::now() + Duration::from_secs(2), "warm")
            .is_some()
    );
    assert_eq!(trace::fault_count_for_test("session-open"), 0);
    drop(worker);
    peer.join().unwrap();
}

#[test]
fn open_pipe_waits_when_server_instance_mutex_exists() {
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let _guard = FAULT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    trace::reset_faults_for_test();
    let name: Vec<_> = format!(
        r"\\.\pipe\WeaselRust.StartingWaitTest.{}",
        std::process::id()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let mutex_name = instance_mutex_name(&name, "Instance");
    let mutex = unsafe { CreateMutexW(null(), 0, mutex_name.as_ptr()) };
    assert!(!mutex.is_null(), "{}", io::Error::last_os_error());
    let _mutex = unsafe { OwnedHandle::from_raw_handle(mutex) };

    let server_name = name.clone();
    let peer = thread::spawn(move || {
        // Server creates the pipe shortly after reserving its Instance mutex.
        thread::sleep(Duration::from_millis(80));
        let pipe = unsafe {
            CreateNamedPipeW(
                server_name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX_MESSAGE as u32,
                MAX_MESSAGE as u32,
                0,
                null(),
            )
        };
        assert_ne!(pipe, INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
        let pipe = unsafe { OwnedHandle::from_raw_handle(pipe) };
        let raw = pipe.as_raw_handle();
        assert!(unsafe {
            ConnectNamedPipe(raw, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        });
        let mut buffer = [0u8; 512];
        let mut count = 0;
        assert_ne!(
            unsafe { ReadFile(raw, buffer.as_mut_ptr(), buffer.len() as u32, &mut count, null_mut()) },
            0
        );
        let reply = encode(&Reply::Input(Frame {
            handled: false,
            ascii_mode: false,
            commit: None,
            composition: None,
            menu: None,
            colors: Default::default(),
        }))
        .unwrap();
        let mut written = 0;
        assert_ne!(
            unsafe { WriteFile(raw, reply.as_ptr(), reply.len() as u32, &mut written, null_mut()) },
            0
        );
    });

    let (_inbox, jobs) = mpsc::channel();
    let mut worker = Worker {
        name: name.into(),
        open_request: encode(&Request::Open {
            application: "starting-wait-test.exe".into(),
        })
        .unwrap()
        .into(),
        jobs,
        closed: Arc::new(AtomicBool::new(false)),
        pipe: None,
        session_used: false,
        module: null_mut(),
    };
    assert!(
        worker
            .prepare(Instant::now() + Duration::from_secs(2), "warm")
            .is_some()
    );
    assert_eq!(trace::fault_count_for_test("pipe-open"), 0);
    drop(worker);
    peer.join().unwrap();
}
