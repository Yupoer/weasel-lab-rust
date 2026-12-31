use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::thread;
use weasel_native_protocol::{MAX_MESSAGE, decode_request};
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
    use windows_sys::Win32::Foundation::{ERROR_SEM_TIMEOUT, ERROR_TIMEOUT};

    let not_found = io::Error::from(io::ErrorKind::NotFound);
    let os_timeout = io::Error::from_raw_os_error(ERROR_TIMEOUT as i32);
    let sem_timeout = io::Error::from_raw_os_error(ERROR_SEM_TIMEOUT as i32);
    let timed_out = io::Error::from(io::ErrorKind::TimedOut);
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);

    assert!(should_suppress_boot_warm("warm", 36_203, &not_found));
    assert!(should_suppress_boot_warm("warm", 36_203, &os_timeout));
    assert!(should_suppress_boot_warm("warm", 36_203, &sem_timeout));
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
    // Keystroke calls must never be suppressed even during boot.
    assert!(!should_suppress_boot_warm("call", 36_203, &not_found));
    assert!(!should_suppress_boot_warm("call", 36_203, &os_timeout));
    assert!(!should_suppress_boot_warm(
        "call-reconnect",
        36_203,
        &os_timeout
    ));
}

#[test]
fn expired_queued_warm_skips_pipe_open_without_fault() {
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
        module: null_mut(),
    };
    worker.run();

    assert_eq!(trace::fault_count_for_test("pipe-open"), 0);
}
