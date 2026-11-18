use std::io::{Error, Result};
use std::mem::size_of_val;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_DATA, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_TIMEOUT,
    GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};
use windows_sys::Win32::System::Pipes::{
    PIPE_READMODE_MESSAGE, SetNamedPipeHandleState, TransactNamedPipe, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::CreateEventW;

pub(crate) const START_SESSION: u32 = 0x8002;
pub(crate) const BACKGROUND_SESSION: u32 = 1;
pub(crate) const END_SESSION: u32 = 0x8003;
pub(crate) const KEY: u32 = 0x8004;
pub(crate) const MAX_FRAME: usize = 64 * 1024;

pub(crate) struct Packet {
    pub(crate) value: u32,
    pub(crate) body: Box<[u16]>,
}

impl Packet {
    pub(crate) fn session_unavailable(&self) -> bool {
        self.value == 0 && self.body.is_empty()
    }
}

pub(crate) fn request(command: u32, parameter: u32, session: u32) -> [u32; 3] {
    [command, parameter, session]
}

pub(crate) fn start_request(metadata: &[u16]) -> Vec<u32> {
    let mut frame = request(START_SESSION, BACKGROUND_SESSION, 0).to_vec();
    frame.extend(
        metadata.chunks(2).map(|units| {
            u32::from(units[0]) | (u32::from(units.get(1).copied().unwrap_or(0)) << 16)
        }),
    );
    frame
}

pub(crate) fn remaining_ms(deadline: Instant) -> Result<u32> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Error::from_raw_os_error(ERROR_TIMEOUT as i32));
    }
    Ok((remaining.as_millis() + 1).min(u128::from(u32::MAX - 1)) as u32)
}

pub(crate) struct Pipe {
    handle: OwnedHandle,
    event: OwnedHandle,
    reply: Box<[u16]>,
}

impl Pipe {
    pub(crate) fn open(name: &[u16], deadline: Instant) -> Result<Self> {
        let handle = loop {
            let timeout = remaining_ms(deadline)?;
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                break unsafe { OwnedHandle::from_raw_handle(handle) };
            }
            let error = unsafe { GetLastError() };
            if error != ERROR_PIPE_BUSY {
                return Err(Error::from_raw_os_error(error as i32));
            }
            if unsafe { WaitNamedPipeW(name.as_ptr(), timeout) } == 0 {
                return Err(Error::last_os_error());
            }
        };
        if unsafe {
            SetNamedPipeHandleState(
                handle.as_raw_handle(),
                &PIPE_READMODE_MESSAGE,
                null(),
                null(),
            )
        } == 0
        {
            return Err(Error::last_os_error());
        }
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(Error::last_os_error());
        }
        Ok(Self {
            handle,
            event: unsafe { OwnedHandle::from_raw_handle(event) },
            reply: vec![0; MAX_FRAME / 2].into_boxed_slice(),
        })
    }

    pub(crate) fn exchange(&mut self, frame: &[u32], deadline: Instant) -> Result<Packet> {
        remaining_ms(deadline)?;
        let mut op = OVERLAPPED {
            hEvent: self.event.as_raw_handle(),
            ..OVERLAPPED::default()
        };
        let mut count = 0;
        let pipe = self.handle.as_raw_handle();
        // The worker owns both buffers and drains any pending operation before returning.
        if unsafe {
            TransactNamedPipe(
                pipe,
                frame.as_ptr().cast(),
                size_of_val(frame) as u32,
                self.reply.as_mut_ptr().cast(),
                MAX_FRAME as u32,
                &mut count,
                &mut op,
            )
        } == 0
        {
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                return Err(Error::last_os_error());
            }
            complete(pipe, &op, &mut count, deadline)?;
        }
        parse_reply(&self.reply, count as usize)
    }
}

fn complete(pipe: HANDLE, op: &OVERLAPPED, count: &mut u32, deadline: Instant) -> Result<()> {
    let timeout = remaining_ms(deadline).unwrap_or(0);
    if unsafe { GetOverlappedResultEx(pipe, op, count, timeout, 0) } != 0 {
        return Ok(());
    }
    let error = unsafe { GetLastError() };
    unsafe {
        CancelIoEx(pipe, op);
        GetOverlappedResult(pipe, op, count, 1);
    }
    let error = if matches!(error, WAIT_TIMEOUT | ERROR_IO_INCOMPLETE) {
        ERROR_TIMEOUT
    } else {
        error
    };
    Err(Error::from_raw_os_error(error as i32))
}

fn parse_reply(words: &[u16], bytes: usize) -> Result<Packet> {
    let invalid = || Error::from_raw_os_error(ERROR_INVALID_DATA as i32);
    if !(4..=MAX_FRAME).contains(&bytes) || !bytes.is_multiple_of(2) {
        return Err(invalid());
    }
    let value = u32::from(words[0]) | (u32::from(words[1]) << 16);
    let body = &words[2..bytes / 2];
    if body.is_empty() {
        return Ok(Packet {
            value,
            body: Box::default(),
        });
    }
    let end = body
        .iter()
        .position(|&unit| unit == 0)
        .ok_or_else(invalid)?;
    let (text, padding) = body.split_at(end);
    if !(text == [b'.' as u16, b'\n' as u16]
        || text.ends_with(&[b'\n' as u16, b'.' as u16, b'\n' as u16]))
        || padding.iter().any(|&unit| unit != 0)
    {
        return Err(invalid());
    }
    Ok(Packet {
        value,
        body: body[..=end].into(),
    })
}
