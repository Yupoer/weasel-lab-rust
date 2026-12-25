#![cfg(windows)]

mod candidates;
mod edit;
mod key;
mod mode;
mod service;

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use weasel_native_protocol::TIP_CLSID;
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, E_UNEXPECTED, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::UI::TextServices::ITfTextInputProcessorEx;
use windows::core::{BOOL, Error, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);

struct ModuleRef;

impl ModuleRef {
    fn new() -> Self {
        OBJECTS.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for ModuleRef {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::Release);
    }
}

#[implement(IClassFactory)]
struct Factory {
    _module: ModuleRef,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if object.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { object.write(ptr::null_mut()) };
        if iid.is_null() {
            return Err(E_POINTER.into());
        }
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let processor: ITfTextInputProcessorEx = service::Tip::new().into();
        unsafe { processor.query(iid, object) }.ok()
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::Relaxed);
        } else {
            decrement_lock(&LOCKS)?;
        }
        Ok(())
    }
}

fn decrement_lock(locks: &AtomicUsize) -> Result<()> {
    let mut current = locks.load(Ordering::Relaxed);
    while let Some(next) = current.checked_sub(1) {
        match locks.compare_exchange_weak(current, next, Ordering::Release, Ordering::Relaxed) {
            Ok(_) => return Ok(()),
            Err(observed) => current = observed,
        }
    }
    Err(Error::from_hresult(E_UNEXPECTED))
}

/// Returns the class factory for the Weasel Rust text service.
///
/// # Safety
/// Non-null GUID pointers must be readable and the output pointer must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if object.is_null() {
        return E_POINTER;
    }
    unsafe { object.write(ptr::null_mut()) };
    if clsid.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if unsafe { *clsid } != GUID::from_u128(TIP_CLSID) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    weasel_native_client::trace!("class object requested");
    let factory: IClassFactory = Factory {
        _module: ModuleRef::new(),
    }
    .into();
    unsafe { factory.query(iid, object) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::Acquire) == 0
        && LOCKS.load(Ordering::Acquire) == 0
        && !weasel_native_client::workers_alive()
    {
        S_OK
    } else {
        S_FALSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrement_lock_decrements_without_underflow() {
        let locks = AtomicUsize::new(2);
        assert!(decrement_lock(&locks).is_ok());
        assert_eq!(locks.load(Ordering::Acquire), 1);
        assert!(decrement_lock(&locks).is_ok());
        assert_eq!(locks.load(Ordering::Acquire), 0);
        let err = decrement_lock(&locks).expect_err("underflow must fail");
        assert_eq!(err.code(), E_UNEXPECTED);
        assert_eq!(locks.load(Ordering::Acquire), 0);
    }
}
