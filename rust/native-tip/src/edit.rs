use crate::ModuleRef;
use crate::candidates::Panel;
use crate::service::{Composition, Shared, Target};
use weasel_native_client::{fault, trace};
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::ptr;
use std::rc::{Rc, Weak};
use weasel_native_protocol::Frame;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::TextServices::*;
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
            caret_rect(target, cookie),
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

fn caret_rect(target: &Target, cookie: u32) -> Option<RECT> {
    let range = selection(&target.context, cookie).ok()??;
    unsafe { range.Collapse(cookie, TF_ANCHOR_END).ok()? };
    let view = unsafe { target.context.GetActiveView().ok()? };
    let mut rect = RECT::default();
    let mut clipped = BOOL::default();
    unsafe {
        view.GetTextExt(cookie, &range, &mut rect, &mut clipped)
            .ok()?
    };
    (rect.bottom > rect.top).then_some(rect)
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
                presentation.anchor(caret_rect(&owner, cookie));
            }
            Ok(())
        },
    )
}
