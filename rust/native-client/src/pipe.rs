use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Instant;
use weasel_native_protocol::{MAX_MESSAGE, Reply, decode_reply};
use windows_sys::Win32::Foundation::{
    ERROR_BAD_PIPE, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_NOT_CONNECTED, ERROR_SEM_TIMEOUT, ERROR_TIMEOUT, GENERIC_READ, GENERIC_WRITE,
    GetLastError, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};
use windows_sys::Win32::System::Pipes::{
    PIPE_READMODE_MESSAGE, PeekNamedPipe, SetNamedPipeHandleState, TransactNamedPipe,
    WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::CreateEventW;

pub(crate) struct Pipe {
    handle: OwnedHandle,
    event: OwnedHandle,
    buffer: Box<[u8]>,
}

pub(crate) enum ExchangeError {
    /// `TransactNamedPipe` failed synchronously because the server already closed the pipe
    /// (for example during an update or restart). The server definitely did not process the request.
    DisconnectedBeforeSend(io::Error),
    Io(io::Error),
}

pub(crate) fn is_disconnected(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_BAD_PIPE | ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED)
    )
}

pub(crate) fn is_timeout(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::TimedOut
        || matches!(
            error.raw_os_error().map(|code| code as u32),
            Some(ERROR_TIMEOUT | ERROR_SEM_TIMEOUT | WAIT_TIMEOUT)
        )
}

fn remaining(deadline: Instant) -> u32 {
    let duration = deadline.saturating_duration_since(Instant::now());
    if duration.is_zero() {
        0
    } else {
        (duration.as_millis() + 1) as u32
    }
}

impl Pipe {
    pub(crate) fn open(name: &[u16], deadline: Instant) -> io::Result<Self> {
        let handle = loop {
            let timeout = remaining(deadline);
            if timeout == 0 {
                return Err(io::Error::from_raw_os_error(ERROR_TIMEOUT as i32));
            }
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
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            if unsafe { WaitNamedPipeW(name.as_ptr(), timeout) } == 0 {
                return Err(io::Error::last_os_error());
            }
        };
        crate::peer::authenticate(handle.as_raw_handle())?;
        if unsafe {
            SetNamedPipeHandleState(
                handle.as_raw_handle(),
                &PIPE_READMODE_MESSAGE,
                null(),
                null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            handle,
            event: unsafe { OwnedHandle::from_raw_handle(event) },
            buffer: vec![0; MAX_MESSAGE].into_boxed_slice(),
        })
    }

    pub(crate) fn exchange(
        &mut self,
        request: &[u8],
        deadline: Instant,
        submit: impl FnOnce() -> bool,
    ) -> Result<Option<Reply>, ExchangeError> {
        let mut operation = OVERLAPPED {
            hEvent: self.event.as_raw_handle(),
            ..Default::default()
        };
        let mut count = 0;
        let pipe = self.handle.as_raw_handle();
        // Check if the server already closed this pipe (e.g. after a restart or auto-update)
        // before marking the request submitted or writing any bytes.
        if unsafe {
            PeekNamedPipe(
                pipe,
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            if is_disconnected(&error) {
                return Err(ExchangeError::DisconnectedBeforeSend(error));
            }
        }
        if Instant::now() >= deadline || !submit() {
            return Ok(None);
        }
        if unsafe {
            TransactNamedPipe(
                pipe,
                request.as_ptr().cast(),
                request.len() as u32,
                self.buffer.as_mut_ptr().cast(),
                self.buffer.len() as u32,
                &mut count,
                &mut operation,
            )
        } == 0
        {
            let code = unsafe { GetLastError() };
            if code != ERROR_IO_PENDING {
                let error = io::Error::from_raw_os_error(code as i32);
                return Err(if is_disconnected(&error) {
                    ExchangeError::DisconnectedBeforeSend(error)
                } else {
                    ExchangeError::Io(error)
                });
            }
            if unsafe {
                GetOverlappedResultEx(pipe, &operation, &mut count, remaining(deadline), 0)
            } == 0
            {
                let error = io::Error::last_os_error();
                // Windows may still own these buffers after cancellation is requested.
                unsafe {
                    CancelIoEx(pipe, &operation);
                    GetOverlappedResult(pipe, &operation, &mut count, 1);
                }
                return Err(ExchangeError::Io(error));
            }
        }
        decode_reply(&self.buffer[..count as usize])
            .map(Some)
            .map_err(ExchangeError::Io)
    }
}
