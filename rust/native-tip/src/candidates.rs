use crate::ModuleRef;
use crate::service::{Shared, Target};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use weasel_native_protocol::{Composition, Menu, PROFILE_NAME, PanelColors};
use weasel_native_ui::CandidateWindow;
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, RECT};
use windows::Win32::UI::TextServices::*;
use windows::core::{BOOL, BSTR, GUID, Interface, Result, implement};

pub(crate) struct Presentation {
    state: Rc<CandidateState>,
    registration: RefCell<Option<(ITfUIElementMgr, u32)>>,
}

#[derive(Clone)]
pub(crate) struct Panel {
    pub(crate) composition: Option<Composition>,
    pub(crate) menu: Option<Menu>,
    pub(crate) colors: PanelColors,
}

struct CandidateState {
    service: Weak<Shared>,
    target: Weak<Target>,
    document: ITfDocumentMgr,
    panel: RefCell<Panel>,
    selection: Cell<Option<usize>>,
    anchor: Cell<Option<RECT>>,
    popup: RefCell<Option<Rc<CandidateWindow>>>,
    active: Cell<bool>,
    allowed: Cell<bool>,
    requested: Cell<bool>,
    shown: Cell<bool>,
}

impl Presentation {
    pub(crate) fn new(
        service: &Rc<Shared>,
        target: &Rc<Target>,
        thread: &ITfThreadMgr,
        flags: u32,
        panel: Panel,
        anchor: Option<RECT>,
    ) -> Self {
        let state = Rc::new(CandidateState {
            service: Rc::downgrade(service),
            target: Rc::downgrade(target),
            document: target.document.clone(),
            panel: RefCell::new(panel),
            selection: Cell::new(None),
            anchor: Cell::new(anchor),
            popup: RefCell::default(),
            active: Cell::new(true),
            allowed: Cell::new(false),
            requested: Cell::new(true),
            shown: Cell::new(false),
        });
        let mut allow = BOOL::from(flags & TF_TMAE_UIELEMENTENABLEDONLY == 0);
        let registration = thread.cast::<ITfUIElementMgr>().ok().and_then(|manager| {
            let element: ITfCandidateListUIElementBehavior = CandidateElement {
                state: state.clone(),
                _module: ModuleRef::new(),
            }
            .into();
            let mut id = 0;
            unsafe { manager.BeginUIElement(&element, &mut allow, &mut id).ok()? };
            Some((manager, id))
        });
        state
            .allowed
            .set(allow.as_bool() && flags & TF_TMAE_UIELEMENTENABLEDONLY == 0);
        Self {
            state,
            registration: RefCell::new(registration),
        }
    }

    pub(crate) fn publish(&self) {
        self.notify_host();
        self.state.refresh_window();
    }

    pub(crate) fn update(&self, panel: Panel, anchor: Option<RECT>) {
        self.state.anchor.set(anchor);
        let changed = self.state.panel.borrow().menu != panel.menu;
        *self.state.panel.borrow_mut() = panel;
        if changed {
            self.state.selection.set(None);
            self.notify_host();
        }
        self.state.refresh_window();
    }

    pub(crate) fn anchor(&self, anchor: Option<RECT>) {
        self.state.anchor.set(anchor);
        self.state.refresh_window();
    }

    fn notify_host(&self) {
        let registration = self.registration.borrow().clone();
        if let Some((manager, id)) = registration {
            let _ = unsafe { manager.UpdateUIElement(id) };
        }
    }

    pub(crate) fn close(&self) {
        if !self.state.active.replace(false) {
            return;
        }
        self.state.refresh_window();
        let popup = self.state.popup.borrow_mut().take();
        drop(popup);
        let registration = self.registration.borrow_mut().take();
        if let Some((manager, id)) = registration {
            let _ = unsafe { manager.EndUIElement(id) };
        }
    }
}

impl Drop for Presentation {
    fn drop(&mut self) {
        self.close();
    }
}

impl CandidateState {
    fn refresh_window(&self) {
        let popup = self.popup.borrow().clone();
        let target_live = self
            .target
            .upgrade()
            .is_some_and(|target| !target.retired.get());
        let anchor = self.anchor.get().filter(|_| {
            self.active.get() && self.requested.get() && self.allowed.get() && target_live
        });
        let Some(anchor) = anchor else {
            if let Some(popup) = popup {
                popup.hide();
            }
            self.shown.set(false);
            return;
        };
        let popup = match popup {
            Some(popup) => popup,
            None => {
                let service = self.service.clone();
                let target = self.target.clone();
                let Ok(popup) = CandidateWindow::new(Rc::new(move |index| {
                    if let (Some(service), Some(target)) = (service.upgrade(), target.upgrade()) {
                        service.choose(&target, index);
                    }
                })) else {
                    return;
                };
                let popup = Rc::new(popup);
                *self.popup.borrow_mut() = Some(popup.clone());
                popup
            }
        };
        let mut panel = self.panel.borrow().clone();
        if let Some(menu) = &mut panel.menu
            && let Some(selection) = self.selection.get()
        {
            menu.highlight = selection;
        }
        self.shown.set(
            popup
                .show(
                    panel.composition.as_ref(),
                    panel.menu.as_ref(),
                    &panel.colors,
                    anchor,
                )
                .is_ok(),
        );
    }
}

#[implement(ITfCandidateListUIElementBehavior, Agile = false)]
struct CandidateElement {
    state: Rc<CandidateState>,
    _module: ModuleRef,
}

impl ITfUIElement_Impl for CandidateElement_Impl {
    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::from(PROFILE_NAME))
    }

    fn GetGUID(&self) -> Result<GUID> {
        Ok(GUID::from_u128(0xf2a7192a_93d1_4c70_a7fa_fda07a918c44))
    }

    fn Show(&self, show: BOOL) -> Result<()> {
        self.state.requested.set(show.as_bool());
        self.state.refresh_window();
        Ok(())
    }

    fn IsShown(&self) -> Result<BOOL> {
        Ok(self.state.shown.get().into())
    }
}

impl ITfCandidateListUIElement_Impl for CandidateElement_Impl {
    fn GetUpdatedFlags(&self) -> Result<u32> {
        Ok(TF_CLUIE_DOCUMENTMGR
            | TF_CLUIE_COUNT
            | TF_CLUIE_SELECTION
            | TF_CLUIE_STRING
            | TF_CLUIE_PAGEINDEX
            | TF_CLUIE_CURRENTPAGE)
    }

    fn GetDocumentMgr(&self) -> Result<ITfDocumentMgr> {
        Ok(self.state.document.clone())
    }

    fn GetCount(&self) -> Result<u32> {
        let panel = self.state.panel.borrow();
        Ok(panel
            .menu
            .as_ref()
            .map_or(0, |menu| menu.candidates.len() as u32))
    }

    fn GetSelection(&self) -> Result<u32> {
        let panel = self.state.panel.borrow();
        let highlight = panel.menu.as_ref().map_or(0, |menu| {
            self.state.selection.get().unwrap_or(menu.highlight)
        });
        Ok(highlight as u32)
    }

    fn GetString(&self, index: u32) -> Result<BSTR> {
        let panel = self.state.panel.borrow();
        let candidate = panel
            .menu
            .as_ref()
            .and_then(|menu| menu.candidates.get(index as usize))
            .ok_or(E_INVALIDARG)?;
        Ok(BSTR::from(candidate.text.as_str()))
    }

    fn GetPageIndex(&self, indices: *mut u32, length: u32, count: *mut u32) -> Result<()> {
        if count.is_null() {
            return Err(E_POINTER.into());
        }
        // librime provides a single page of candidates per reply.
        let has_menu = self.state.panel.borrow().menu.is_some();
        unsafe { count.write(u32::from(has_menu)) };
        if has_menu && !indices.is_null() && length != 0 {
            unsafe { indices.write(0) };
        }
        Ok(())
    }

    fn SetPageIndex(&self, _: *const u32, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCurrentPage(&self) -> Result<u32> {
        Ok(0)
    }
}

impl ITfCandidateListUIElementBehavior_Impl for CandidateElement_Impl {
    fn SetSelection(&self, index: u32) -> Result<()> {
        if index >= self.GetCount()? {
            return Err(E_INVALIDARG.into());
        }
        self.state.selection.set(Some(index as usize));
        self.state.refresh_window();
        Ok(())
    }

    fn Finalize(&self) -> Result<()> {
        if self.state.active.get()
            && self.state.panel.borrow().menu.is_some()
            && let (Some(service), Some(target)) =
                (self.state.service.upgrade(), self.state.target.upgrade())
        {
            service.choose(&target, self.GetSelection()? as usize);
        }
        Ok(())
    }

    fn Abort(&self) -> Result<()> {
        if self.state.active.get()
            && let (Some(service), Some(target)) =
                (self.state.service.upgrade(), self.state.target.upgrade())
            && !target.retired.get()
        {
            service.abort(&target);
        }
        Ok(())
    }
}
