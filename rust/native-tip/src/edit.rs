use crate::ModuleRef;
use crate::candidates::{Anchor, Panel};
use crate::service::{Composition, Shared, Target};
use weasel_native_client::{fault, trace};
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::ptr;
use std::rc::{Rc, Weak};
use weasel_native_protocol::Frame;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::TextServices::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowRect,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::{BOOL, Interface, Ref, Result, implement};

type Edit = Box<dyn FnOnce(u32) -> Result<()>>;

#[implement(ITfEditSession, Agile = false)]
struct EditSession {
    edit: RefCell<Option<Edit>>,
    _module: ModuleRef,
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        let edit = self.edit.borrow_mut().take();
        match edit {
            Some(edit) => edit(cookie),
            None => Ok(()),
        }
    }
}

#[implement(ITfCompositionSink, Agile = false)]
struct CompositionSink {
    shared: Weak<Shared>,
    target: Weak<Target>,
    _module: ModuleRef,
}

impl ITfCompositionSink_Impl for CompositionSink_Impl {
    fn OnCompositionTerminated(&self, cookie: u32, composition: Ref<ITfComposition>) -> Result<()> {
        let Some(target) = self.target.upgrade() else {
            return Ok(());
        };
        let current = target.composition.borrow().clone();
        if let Some(current) = current
            && Some(current.handle()) == composition.as_ref()
        {
            target.composition.borrow_mut().take();
            trace!("application ended the {} composition", match current {
                Composition::Inline(_) => "inline",
                Composition::Placeholder(_) => "placeholder",
            });
            if let Composition::Inline(_) = current
                && let Some(shared) = self.shared.upgrade()
            {
                fault!(
                    "composition-terminated",
                    "application terminated active inline composition"
                );
                shared.composition_lost(&target);
            }
            let range = unsafe { composition.ok()?.GetRange()? };
            unsafe { range.SetText(cookie, 0, &[])? };
        }
        Ok(())
    }
}

pub(crate) fn apply(shared: &Rc<Shared>, target: &Rc<Target>, id: u32, frame: Frame) -> Result<()> {
    let revision = target.revision.get();
    let shared_for_edit = shared.clone();
    let target_for_edit = target.clone();
    write(shared, target, id, move |cookie| {
        let shared = shared_for_edit;
        let target = target_for_edit;
        if target.retired.get() || target.revision.get() != revision {
            return Ok(());
        }
        let result = render_frame(&shared, &target, cookie, frame);
        if let Err(error) = &result {
            fault!("edit-render", "render_frame failed: {error}");
        }
        if result.is_err() {
            let _ = end_composition(&target, cookie, None);
            shared.composition_lost(&target);
        }
        result
    })
}

pub(crate) fn cancel(shared: &Rc<Shared>, target: &Rc<Target>, id: u32) -> Result<()> {
    let owner = target.clone();
    write(shared, target, id, move |cookie| {
        end_composition(&owner, cookie, None)
    })
}

struct PendingWrite {
    shared: Rc<Shared>,
    target: Rc<Target>,
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        self.shared
            .pending_writes
            .set(self.shared.pending_writes.get() - 1);
        self.target
            .pending_writes
            .set(self.target.pending_writes.get() - 1);
    }
}

fn write(
    shared: &Rc<Shared>,
    target: &Rc<Target>,
    id: u32,
    edit: impl FnOnce(u32) -> Result<()> + 'static,
) -> Result<()> {
    // TSF can grant synchronous edits ahead of queued writes. Once a write queues,
    // keep later commits and cancellations in request order until it drains.
    let pending = shared.pending_writes.get();
    let priority = if pending == 0 {
        TF_ES_ASYNCDONTCARE
    } else {
        TF_ES_ASYNC
    };
    shared.pending_writes.set(pending + 1);
    target.pending_writes.set(target.pending_writes.get() + 1);
    let pending = PendingWrite {
        shared: shared.clone(),
        target: target.clone(),
    };
    request(
        &target.context,
        id,
        priority | TF_ES_READWRITE,
        move |cookie| {
            let result = edit(cookie);
            drop(pending);
            result
        },
    )
}

fn request(
    context: &ITfContext,
    id: u32,
    flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
    edit: impl FnOnce(u32) -> Result<()> + 'static,
) -> Result<()> {
    let session: ITfEditSession = EditSession {
        edit: RefCell::new(Some(Box::new(edit))),
        _module: ModuleRef::new(),
    }
    .into();
    unsafe { context.RequestEditSession(id, &session, flags)? }.ok()
}

fn render_frame(shared: &Rc<Shared>, target: &Rc<Target>, cookie: u32, frame: Frame) -> Result<()> {
    let Frame {
        commit,
        composition,
        menu,
        colors,
        ..
    } = frame;
    let composition = composition.filter(|text| !text.preedit.is_empty());
    let inline = composition.as_ref().filter(|text| text.inline);
    if commit.is_some() || composition.is_none() {
        end_composition(target, cookie, commit.as_deref())?;
    }
    if composition.is_some() && inline.is_none() && target.composition.borrow().is_none() {
        // Like the original Weasel, keep an application composition open while composing in
        // the candidate panel. IMM32 (CUAS) clients such as Zed only accept text that ends a
        // composition, and the placeholder lets CUAS report the caret position. Applications
        // that refuse it, such as some games, still receive commits by insertion.
        let placeholder = (|| {
            let current = start_composition(shared, target, cookie, Composition::Placeholder)?;
            let range = unsafe { current.GetRange()? };
            unsafe {
                range.SetText(cookie, TF_ST_CORRECTION, &[u16::from(b' ')])?;
                range.Collapse(cookie, TF_ANCHOR_START)?;
            }
            set_selection(&target.context, cookie, &range)
        })();
        if let Err(error) = placeholder {
            trace!("placeholder refused: {error}");
            end_composition(target, cookie, None)?;
        }
    }
    if let Some(preedit) = inline {
        let text: Vec<u16> = preedit.preedit.encode_utf16().collect();
        let caret = preedit.preedit[..preedit.caret].encode_utf16().count() as i32;
        let current = target.composition.borrow().as_ref().map(|c| c.handle().clone());
        let current = match current {
            Some(composition) => composition,
            None => start_composition(shared, target, cookie, Composition::Inline)?,
        };
        *target.composition.borrow_mut() = Some(Composition::Inline(current.clone()));
        let range = unsafe { current.GetRange()? };
        unsafe {
            range.SetText(cookie, 0, &text)?;
            range.Collapse(cookie, TF_ANCHOR_START)?;
            if caret != 0 {
                let mut shifted = 0;
                range.ShiftEnd(cookie, caret, &mut shifted, ptr::null())?;
                range.Collapse(cookie, TF_ANCHOR_END)?;
            }
        }
        set_selection(&target.context, cookie, &range)?;
    }
    let composition = composition.filter(|text| !text.inline);
    if composition.is_some() || menu.is_some() {
        shared.show(
            target,
            Panel {
                composition,
                menu,
                colors,
            },
            resolve_anchor(target, cookie),
            context_window(&target.context),
        );
    } else {
        shared.hide(target);
    }
    Ok(())
}

fn start_composition(
    shared: &Rc<Shared>,
    target: &Rc<Target>,
    cookie: u32,
    kind: fn(ITfComposition) -> Composition,
) -> Result<ITfComposition> {
    let insert = target.context.cast::<ITfInsertAtSelection>()?;
    let context = target.context.cast::<ITfContextComposition>()?;
    let range = unsafe { insert.InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, &[])? };
    let sink: ITfCompositionSink = CompositionSink {
        shared: Rc::downgrade(shared),
        target: Rc::downgrade(target),
        _module: ModuleRef::new(),
    }
    .into();
    let composition = unsafe { context.StartComposition(cookie, &range, &sink)? };
    *target.composition.borrow_mut() = Some(kind(composition.clone()));
    Ok(composition)
}

fn end_composition(target: &Target, cookie: u32, commit: Option<&str>) -> Result<()> {
    let text: Vec<u16> = commit.unwrap_or_default().encode_utf16().collect();
    let composition = target.composition.borrow().as_ref().map(|c| c.handle().clone());
    if let Some(composition) = composition {
        let range = unsafe { composition.GetRange()? };
        // The composition sink can fire while setting empty text or ending explicitly.
        // Remove our association first so the callback cannot clear a new engine reply.
        target.composition.borrow_mut().take();
        let replace = unsafe { range.SetText(cookie, 0, &text) };
        let positioned = if commit.is_some() && replace.is_ok() {
            unsafe { range.Collapse(cookie, TF_ANCHOR_END) }
                .and_then(|()| set_selection(&target.context, cookie, &range))
        } else {
            Ok(())
        };
        let ended = unsafe { composition.EndComposition(cookie) };
        replace.and(positioned).and(ended)
    } else if !text.is_empty() {
        let insert = target.context.cast::<ITfInsertAtSelection>()?;
        let range = unsafe {
            insert.InsertTextAtSelection(cookie, INSERT_TEXT_AT_SELECTION_FLAGS(0), &text)?
        };
        unsafe { range.Collapse(cookie, TF_ANCHOR_END)? };
        set_selection(&target.context, cookie, &range)
    } else {
        Ok(())
    }
}

fn set_selection(context: &ITfContext, cookie: u32, range: &ITfRange) -> Result<()> {
    let mut selection = TF_SELECTION {
        range: ManuallyDrop::new(Some(range.clone())),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_NONE,
            fInterimChar: false.into(),
        },
    };
    let result = unsafe { context.SetSelection(cookie, std::slice::from_ref(&selection)) };
    unsafe { ManuallyDrop::drop(&mut selection.range) };
    result
}

fn selection(context: &ITfContext, cookie: u32) -> Result<Option<ITfRange>> {
    let mut selection = TF_SELECTION::default();
    let mut count = 0;
    let result = unsafe {
        context.GetSelection(
            cookie,
            TF_DEFAULT_SELECTION,
            std::slice::from_mut(&mut selection),
            &mut count,
        )
    };
    let range = ManuallyDrop::into_inner(selection.range);
    result?;
    Ok(range.filter(|_| count == 1))
}

pub(crate) fn selection_left_composition(target: &Target, cookie: u32) -> Result<bool> {
    let composition = target.composition.borrow().as_ref().map(|c| c.handle().clone());
    let Some(composition) = composition else {
        return Ok(false);
    };
    let Some(selected) = selection(&target.context, cookie)? else {
        return Ok(false);
    };
    let range = unsafe { composition.GetRange()? };
    Ok(unsafe {
        selected.CompareStart(cookie, &range, TF_ANCHOR_START)? < 0
            || selected.CompareEnd(cookie, &range, TF_ANCHOR_END)? > 0
    })
}

fn resolve_anchor(target: &Target, cookie: u32) -> Option<Anchor> {
    let virtual_screen = virtual_screen_rect();
    let view = unsafe { target.context.GetActiveView() }.ok();

    if let Some(view) = &view
        && let Some(rect) = tsf_caret_rect(target, view, cookie, virtual_screen)
    {
        return Some(Anchor::Caret(rect));
    }
    if let Some(rect) = win32_caret_rect(virtual_screen) {
        return Some(Anchor::Caret(rect));
    }
    fallback_surface(target, view.as_ref(), virtual_screen)
        .map(|surface| Anchor::Fallback(fallback_anchor_for_surface(surface)))
}

fn tsf_caret_rect(
    target: &Target,
    view: &ITfContextView,
    cookie: u32,
    virtual_screen: Option<RECT>,
) -> Option<RECT> {
    let probe = |range: ITfRange, anchor: TfAnchor| -> Option<RECT> {
        unsafe { range.Collapse(cookie, anchor).ok()? };
        let mut rect = RECT::default();
        let mut clipped = BOOL::default();
        unsafe { view.GetTextExt(cookie, &range, &mut rect, &mut clipped).ok()? };
        is_usable_caret(rect, virtual_screen).then_some(rect)
    };
    if let Some(range) = selection(&target.context, cookie).ok().flatten()
        && let Some(rect) = probe(range, TF_ANCHOR_END)
    {
        return Some(rect);
    }
    let composition = target.composition.borrow().as_ref().map(|c| c.handle().clone());
    if let Some(composition) = composition
        && let Ok(range) = unsafe { composition.GetRange() }
        && let Some(rect) = probe(range, TF_ANCHOR_START)
    {
        return Some(rect);
    }
    None
}

fn win32_caret_rect(virtual_screen: Option<RECT>) -> Option<RECT> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info).ok()? };
    if info.hwndCaret.is_invalid() || info.rcCaret == RECT::default() {
        return None;
    }
    let mut top_left = POINT {
        x: info.rcCaret.left,
        y: info.rcCaret.top,
    };
    let mut bottom_right = POINT {
        x: info.rcCaret.right,
        y: info.rcCaret.bottom,
    };
    if !unsafe { ClientToScreen(info.hwndCaret, &mut top_left).as_bool() }
        || !unsafe { ClientToScreen(info.hwndCaret, &mut bottom_right).as_bool() }
    {
        return None;
    }
    let rect = RECT {
        left: top_left.x,
        top: top_left.y,
        right: bottom_right.x,
        bottom: bottom_right.y,
    };
    is_usable_caret(rect, virtual_screen).then_some(rect)
}

fn fallback_surface(
    target: &Target,
    view: Option<&ITfContextView>,
    virtual_screen: Option<RECT>,
) -> Option<RECT> {
    if let Some(view) = view
        && let Ok(rect) = unsafe { view.GetScreenExt() }
        && is_usable_surface(rect, virtual_screen)
    {
        return Some(rect);
    }
    if let Some(hwnd) = context_window(&target.context) {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
            && is_usable_surface(rect, virtual_screen)
        {
            return Some(rect);
        }
    }
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let primary = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    unsafe { GetMonitorInfoW(primary, &mut monitor).as_bool() }.then_some(monitor.rcWork)
}

fn context_window(context: &ITfContext) -> Option<HWND> {
    unsafe { context.GetActiveView().ok().and_then(|view| view.GetWnd().ok()) }
        .filter(|hwnd| !hwnd.is_invalid())
        .or_else(|| {
            let focus = unsafe { GetFocus() };
            (!focus.is_invalid()).then_some(focus)
        })
        .or_else(|| {
            let foreground = unsafe { GetForegroundWindow() };
            (!foreground.is_invalid()).then_some(foreground)
        })
}

fn virtual_screen_rect() -> Option<RECT> {
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    if width <= 0 || height <= 0 {
        return None;
    }
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    Some(RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

fn is_usable_caret(rect: RECT, virtual_screen: Option<RECT>) -> bool {
    if rect == RECT::default() || rect.right < rect.left || rect.bottom < rect.top {
        return false;
    }
    if let Some(screen) = virtual_screen {
        const TOLERANCE: i32 = 64;
        if rect.left < screen.left - TOLERANCE
            || rect.left > screen.right + TOLERANCE
            || rect.top < screen.top - TOLERANCE
            || rect.top > screen.bottom + TOLERANCE
        {
            return false;
        }
    }
    true
}

fn is_usable_surface(rect: RECT, virtual_screen: Option<RECT>) -> bool {
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return false;
    }
    if let Some(screen) = virtual_screen
        && (rect.right <= screen.left
            || rect.left >= screen.right
            || rect.bottom <= screen.top
            || rect.top >= screen.bottom)
    {
        return false;
    }
    true
}

fn fallback_anchor_for_surface(surface: RECT) -> RECT {
    // A small rect is a text control; anchor directly to its left edge and height.
    if surface.bottom - surface.top <= 160 {
        return RECT {
            left: surface.left,
            top: surface.top,
            right: surface.left,
            bottom: surface.bottom,
        };
    }
    // A large rect is a full app or game window; anchor cleanly near its bottom-left.
    const MARGIN: i32 = 24;
    let x = (surface.left + MARGIN).min(surface.right);
    let y = (surface.bottom - MARGIN).max(surface.top);
    RECT {
        left: x,
        top: y,
        right: x,
        bottom: y,
    }
}

pub(crate) fn reposition(target: &Rc<Target>, id: u32) -> Result<()> {
    let owner = target.clone();
    request(
        &target.context,
        id,
        TF_ES_ASYNCDONTCARE | TF_ES_READ,
        move |cookie| {
            let presentation = owner.presentation.borrow().clone();
            if let Some(presentation) = presentation {
                presentation.anchor(
                    resolve_anchor(&owner, cookie),
                    context_window(&owner.context),
                );
            }
            Ok(())
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn usable_caret_accepts_zero_height_points_and_rejects_sentinels() {
        let screen = Some(rect(-1920, 0, 2560, 1440));
        assert!(is_usable_caret(rect(400, 500, 402, 524), screen));
        assert!(is_usable_caret(rect(400, 500, 400, 500), screen));
        assert!(is_usable_caret(rect(-900, 400, -900, 400), screen));
        assert!(!is_usable_caret(rect(0, 0, 0, 0), screen));
        assert!(!is_usable_caret(rect(400, 524, 402, 500), screen));
        assert!(!is_usable_caret(rect(-32000, -32000, -31998, -31980), screen));
    }

    #[test]
    fn fallback_anchor_tracks_text_controls_and_insets_fullscreen_windows() {
        let textbox = rect(300, 900, 700, 932);
        assert_eq!(
            fallback_anchor_for_surface(textbox),
            rect(300, 900, 300, 932)
        );
        let fullscreen = rect(0, 0, 2560, 1440);
        assert_eq!(
            fallback_anchor_for_surface(fullscreen),
            rect(24, 1416, 24, 1416)
        );
    }
}
