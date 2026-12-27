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
        // Hold Open longer than REQUEST_BUDGET (120 ms) while Clear is already queued.
        thread::sleep(Duration::from_millis(180));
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
