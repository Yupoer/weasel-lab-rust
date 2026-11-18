use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::AtomicUsize;
use std::thread;
use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
};

const TEST_TIMEOUT: Duration = Duration::from_secs(5);
const METADATA: &str =
    "action=session\nsession.client_app=rust-pipe-test.exe\nsession.client_type=tsf\n.\n";

struct Peer(OwnedHandle);

impl Peer {
    fn new() -> (Self, Client) {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            r"\\.\pipe\weasel-rust-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        );
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                wire::MAX_FRAME as u32,
                wire::MAX_FRAME as u32,
                0,
                null(),
            )
        };
        assert_ne!(
            pipe,
            INVALID_HANDLE_VALUE,
            "{}",
            std::io::Error::last_os_error()
        );
        let metadata: Vec<_> = METADATA.encode_utf16().chain([0]).collect();
        (
            Self(unsafe { OwnedHandle::from_raw_handle(pipe) }),
            Client::new(&name, &metadata),
        )
    }

    fn connect(&self) {
        assert!(
            unsafe {
                ConnectNamedPipe(self.0.as_raw_handle(), null_mut()) != 0
                    || GetLastError() == ERROR_PIPE_CONNECTED
            },
            "{}",
            std::io::Error::last_os_error()
        );
    }

    fn read(&self) -> ([u32; 3], Vec<u16>) {
        let mut frame = [0; 512];
        let mut bytes = 0;
        assert_ne!(
            unsafe {
                ReadFile(
                    self.0.as_raw_handle(),
                    frame.as_mut_ptr(),
                    frame.len() as u32,
                    &mut bytes,
                    null_mut(),
                )
            },
            0,
            "{}",
            std::io::Error::last_os_error()
        );
        let frame = &frame[..bytes as usize];
        let header = std::array::from_fn(|i| {
            u32::from_le_bytes(frame[4 * i..4 * i + 4].try_into().unwrap())
        });
        let body = frame[12..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes(pair.try_into().unwrap()))
            .collect();
        (header, body)
    }

    fn respond(&self, value: u32, text: Option<&str>) {
        let mut frame = Vec::from(value.to_le_bytes());
        if let Some(text) = text {
            frame.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            frame.resize(wire::MAX_FRAME, 0);
        }
        let mut written = 0;
        assert_ne!(
            unsafe {
                WriteFile(
                    self.0.as_raw_handle(),
                    frame.as_ptr(),
                    frame.len() as u32,
                    &mut written,
                    null_mut(),
                )
            },
            0,
            "{}",
            std::io::Error::last_os_error()
        );
        assert_eq!(written, frame.len() as u32);
    }
}

#[test]
fn lifecycle_returns_while_peer_holds_replies_and_key_has_one_round_trip() {
    let (peer, mut client) = Peer::new();
    let (observed, events) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    let started = "action=status\nstatus.ascii_mode=0\n.\n";
    let entered = "action=commit\ncommit=巴\n.\n";
    let server = thread::spawn(move || {
        peer.connect();
        let (header, body) = peer.read();
        assert_eq!(header, [0x8002, 1, 0]);
        assert_eq!(
            String::from_utf16(&body).unwrap().trim_end_matches('\0'),
            METADATA
        );
        observed.send("start").unwrap();
        pause.recv_timeout(TEST_TIMEOUT).unwrap();
        peer.respond(42, Some(started));
        assert_eq!(peer.read().0, [0x8006, 0, 42]);
        observed.send("focus").unwrap();
        pause.recv_timeout(TEST_TIMEOUT).unwrap();
        peer.respond(0, None);
        assert_eq!(peer.read().0, [0x8004, 0x31, 42]);
        peer.respond(1, Some(entered));
        assert_eq!(peer.read().0, [0x8003, 0, 42]);
        observed.send("end").unwrap();
        pause.recv_timeout(TEST_TIMEOUT).unwrap();
        peer.respond(0, None);
    });
    client.prepare();
    assert_eq!(events.recv_timeout(TEST_TIMEOUT).unwrap(), "start");
    release.send(()).unwrap();
    client.notify(Command::FocusIn, 0);
    assert_eq!(events.recv_timeout(TEST_TIMEOUT).unwrap(), "focus");
    release.send(()).unwrap();
    let Outcome::Replied(reply) = client.ask(Command::Key, 0x31, TEST_TIMEOUT) else {
        panic!("key did not receive its reply");
    };
    assert_eq!(reply.packet.value, 1);
    assert_eq!(
        String::from_utf16(&reply.initial).unwrap(),
        format!("{started}\0")
    );
    assert_eq!(
        String::from_utf16(&reply.packet.body).unwrap(),
        format!("{entered}\0")
    );
    drop(client);
    assert_eq!(events.recv_timeout(TEST_TIMEOUT).unwrap(), "end");
    release.send(()).unwrap();
    server.join().unwrap();
}

#[test]
fn expired_unsent_key_is_not_replayed_and_submitted_key_stays_uncertain() {
    let (peer, mut client) = Peer::new();
    let (observed, events) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    let server = thread::spawn(move || {
        peer.connect();
        assert_eq!(peer.read().0, [0x8002, 1, 0]);
        observed.send("start").unwrap();
        pause.recv_timeout(TEST_TIMEOUT).unwrap();
        peer.respond(42, None);
        assert_eq!(peer.read().0, [0x8004, 0x32, 42]);
        observed.send("key").unwrap();
        pause.recv_timeout(TEST_TIMEOUT).unwrap();
    });
    client.prepare();
    assert_eq!(events.recv_timeout(TEST_TIMEOUT).unwrap(), "start");
    assert!(matches!(
        client.ask(Command::Key, 0x31, Duration::from_millis(40)),
        Outcome::NotSent
    ));
    release.send(()).unwrap();
    assert!(matches!(
        client.ask(Command::Key, 0x32, Duration::from_secs(1)),
        Outcome::Uncertain
    ));
    assert_eq!(events.recv_timeout(TEST_TIMEOUT).unwrap(), "key");
    release.send(()).unwrap();
    drop(client);
    server.join().unwrap();
}

#[test]
fn a_rejected_stale_session_does_not_keep_passing_later_keys_through() {
    let (peer, mut client) = Peer::new();
    let (discarded, can_disconnect) = mpsc::channel();
    let (ready, new_session) = mpsc::channel();
    let server = thread::spawn(move || {
        peer.connect();
        assert_eq!(peer.read().0, [0x8002, 1, 0]);
        peer.respond(42, None);
        assert_eq!(peer.read().0, [0x8004, 0x31, 42]);
        peer.respond(0, None);
        can_disconnect.recv_timeout(TEST_TIMEOUT).unwrap();
        assert_ne!(unsafe { DisconnectNamedPipe(peer.0.as_raw_handle()) }, 0);
        ready.send(()).unwrap();
        peer.connect();
        assert_eq!(peer.read().0, [0x8002, 1, 0]);
        peer.respond(43, None);
        assert_eq!(peer.read().0, [0x8004, 0x32, 43]);
        peer.respond(1, Some("action=commit\ncommit=巴\n.\n"));
        assert_eq!(peer.read().0, [0x8003, 0, 43]);
        peer.respond(0, None);
    });
    assert!(matches!(
        client.ask(Command::Key, 0x31, TEST_TIMEOUT),
        Outcome::NotSent
    ));
    discarded.send(()).unwrap();
    new_session.recv_timeout(TEST_TIMEOUT).unwrap();
    let Outcome::Replied(reply) = client.ask(Command::Key, 0x32, TEST_TIMEOUT) else {
        panic!("new session did not handle the next key");
    };
    assert_eq!(reply.packet.value, 1);
    drop(client);
    server.join().unwrap();
}

#[test]
fn deactivation_discards_old_focus_work_before_retiring_the_session() {
    let (peer, mut client) = Peer::new();
    let (received, start) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    let server = thread::spawn(move || {
        peer.connect();
        assert_eq!(peer.read().0, [0x8002, 1, 0]);
        received.send(()).unwrap();
        pause.recv_timeout(TEST_TIMEOUT).unwrap();
        peer.respond(42, None);
        assert_eq!(peer.read().0, [0x8003, 0, 42]);
        peer.respond(0, None);
    });
    client.prepare();
    start.recv_timeout(TEST_TIMEOUT).unwrap();
    client.notify(Command::FocusIn, 0);
    client.notify(Command::Clear, 0);
    drop(client);
    release.send(()).unwrap();
    server.join().unwrap();
}
