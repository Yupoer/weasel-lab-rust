//! Measures key round trips against the running server, as a TIP would see them. It composes
//! Bopomofo and cancels with Escape, so nothing is committed or learned.
//!
//! cargo run --release --manifest-path rust/native-server/Cargo.toml --example live_latency -- [rounds]

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    use std::ffi::OsString;
    use std::fs::OpenOptions;
    use std::io::{Read, Write};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::time::{Duration, Instant};
    use weasel_native_protocol::{MAX_MESSAGE, Reply, Request, decode_reply, encode, pipe_name};
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{PIPE_READMODE_MESSAGE, SetNamedPipeHandleState};

    let rounds: usize = std::env::args()
        .nth(1)
        .map_or(Ok(30), |n| n.parse())
        .unwrap_or(30);
    let name = pipe_name()?;
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
        .open(OsString::from_wide(&name[..name.len() - 1]))?;
    let mode = PIPE_READMODE_MESSAGE;
    unsafe {
        SetNamedPipeHandleState(
            pipe.as_raw_handle(),
            &mode,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    let mut buffer = vec![0; MAX_MESSAGE];
    let mut call = |request: Request| -> std::io::Result<(Duration, bool)> {
        let message = encode(&request)?;
        let started = Instant::now();
        pipe.write_all(&message)?;
        let size = pipe.read(&mut buffer)?;
        let elapsed = started.elapsed();
        match decode_reply(&buffer[..size])? {
            Reply::Input(frame) => Ok((elapsed, frame.ascii_mode)),
            other => Err(std::io::Error::other(format!("unexpected reply {other:?}"))),
        }
    };
    let (open, ascii) = call(Request::Open {
        application: "latency-probe.exe".into(),
    })?;
    println!("open {open:?} ascii_mode={ascii}");
    let block: usize = std::env::args()
        .nth(2)
        .map_or(Ok(rounds), |n| n.parse())
        .unwrap_or(rounds);
    for _ in 0..rounds.div_ceil(block) {
        let mut keys = Vec::new();
        for _ in 0..block {
            for key in b"su3cl3" {
                keys.push(
                    call(Request::Key {
                        keysym: i32::from(*key),
                        modifiers: 0,
                    })?
                    .0,
                );
            }
            call(Request::Key {
                keysym: 0xff1b,
                modifiers: 0,
            })?;
        }
        keys.sort();
        let at = |p: f64| keys[((keys.len() - 1) as f64 * p) as usize];
        println!(
            "{} keys: p50 {:?} p90 {:?} p99 {:?} max {:?}",
            keys.len(),
            at(0.5),
            at(0.9),
            at(0.99),
            keys[keys.len() - 1]
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}
