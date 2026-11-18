use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Instant;
use weasel_native_protocol::{MAX_MESSAGE, Reply, decode_reply};
use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_TIMEOUT, GENERIC_READ, GENERIC_WRITE, GetLastError,
    INVALID_HANDLE_VALUE,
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

pub(crate) struct Pipe {
    handle: OwnedHandle,
    event: OwnedHandle,
    buffer: Box<[u8]>,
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
    ) -> io::Result<Option<Reply>> {
        let mut operation = OVERLAPPED {
            hEvent: self.event.as_raw_handle(),
            ..Default::default()
        };
        let mut count = 0;
        let pipe = self.handle.as_raw_handle();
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
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                return Err(io::Error::last_os_error());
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
                return Err(error);
            }
        }
        decode_reply(&self.buffer[..count as usize]).map(Some)
    }
}
