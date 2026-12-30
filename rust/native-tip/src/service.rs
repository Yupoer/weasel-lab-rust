use crate::ModuleRef;
use crate::candidates::{Anchor, Panel, Presentation};
use crate::edit;
use crate::key::{KeyMessage, ObservedModifiers};
use crate::mode::ModeIndicator;
use weasel_native_client::{fault, trace};
use windows::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
use windows::Win32::UI::WindowsAndMessaging::GetMessageTime;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use weasel_native_client::{Client, RequestError};
use weasel_native_protocol::{Frame, Request};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::TextServices::*;
use windows::core::{BOOL, Error, GUID, IUnknownImpl, Interface, Ref, Result, implement};

#[implement(
    Agile = false,
    ITfTextInputProcessorEx,
    ITfKeyEventSink,
    ITfThreadMgrEventSink,
    ITfThreadFocusSink,
    ITfTextEditSink,
    ITfTextLayoutSink
)]
pub(crate) struct Tip {
    shared: Rc<Shared>,
    _module: ModuleRef,
}

pub(crate) struct Shared {
    state: RefCell<State>,
    pub(crate) pending_writes: Cell<usize>,
}

#[derive(Default)]
struct State {
    activation: Option<Activation>,
    target: Option<Rc<Target>>,
}

struct Activation {
    manager: ITfThreadMgr,
    keyboard: ITfKeystrokeMgr,
    source: ITfSource,
    document_cookie: Option<u32>,
    thread_cookie: Option<u32>,
    keyboard_advised: bool,
    foreground: bool,
    flags: u32,
    id: u32,
    client: Client,
    indicator: Option<Rc<ModeIndicator>>,
    observed_modifiers: ObservedModifiers,
    non_editable_burst: NonEditableBurst,
}

#[derive(Default)]
struct NonEditableBurst {
    window_start_ms: u64,
    count: u8,
    distinct_mask: u32,
}

impl NonEditableBurst {
    const WINDOW_MS: u64 = 2_000;
    const THRESHOLD: u8 = 4;

    fn reset(&mut self) {
        self.window_start_ms = 0;
        self.count = 0;
        self.distinct_mask = 0;
    }

    fn record(&mut self, now_ms: u64, vkey: u32, is_repeat: bool) -> bool {
        if is_repeat || !(0x41..=0x5a).contains(&vkey) {
            return false;
        }
        if self.count == 0 || now_ms.saturating_sub(self.window_start_ms) > Self::WINDOW_MS {
            self.window_start_ms = now_ms;
            self.count = 0;
            self.distinct_mask = 0;
        }
        self.count = self.count.saturating_add(1);
        self.distinct_mask |= 1u32 << (vkey - 0x41);
        if self.count >= Self::THRESHOLD && self.distinct_mask.count_ones() >= 2 {
            self.reset();
            return true;
        }
        false
    }
}

#[derive(Clone)]
pub(crate) enum Composition {
    /// Holds the preedit text, so losing it loses the user's composition.
    Inline(ITfComposition),
    /// Holds one space while Rime composes in the candidate panel. It only routes commits and
    /// the caret for IMM32 (CUAS) clients, so the application may end or refuse it freely.
    Placeholder(ITfComposition),
}

impl Composition {
    pub(crate) fn handle(&self) -> &ITfComposition {
        match self {
            Self::Inline(handle) | Self::Placeholder(handle) => handle,
        }
    }
}

pub(crate) struct Target {
    pub(crate) context: ITfContext,
    pub(crate) document: ITfDocumentMgr,
    pub(crate) composition: RefCell<Option<Composition>>,
    pub(crate) presentation: RefCell<Option<Rc<Presentation>>>,
    pub(crate) retired: Cell<bool>,
    pub(crate) revision: Cell<u64>,
    pub(crate) pending_writes: Cell<usize>,
    sinks: RefCell<Option<ContextSinks>>,
    last_test: Cell<Option<(KeyMessage, bool)>>,
}

struct ContextSinks {
    source: ITfSource,
    edit: Option<u32>,
    layout: Option<u32>,
}

impl Drop for ContextSinks {
    fn drop(&mut self) {
        for cookie in [self.edit, self.layout].into_iter().flatten() {
            let _ = unsafe { self.source.UnadviseSink(cookie) };
        }
    }
}

impl Tip {
    pub(crate) fn new() -> Self {
        Self {
            shared: Rc::new(Shared {
                state: RefCell::default(),
                pending_writes: Cell::new(0),
            }),
            _module: ModuleRef::new(),
        }
    }
}

impl Tip_Impl {
    fn activate(&self, manager: &ITfThreadMgr, id: u32, flags: u32) -> Result<()> {
        let started = std::time::Instant::now();
        // The age of the last window message shows how long Windows took between the switch
        // request and calling the TIP, which is time this code cannot spend.
        let message_age = unsafe { GetTickCount() }.wrapping_sub(unsafe { GetMessageTime() } as u32);
        trace!("activate flags={flags:#x} last_message_age={message_age}ms");
        let result = self.activate_inner(manager, id, flags);
        if let Err(ref error) = result {
            fault!("tip-activate", "TIP activate failed (flags={flags:#x}): {error}");
        }
        trace!("activate done in {:?}: {result:?}", started.elapsed());
        result
    }

    fn activate_inner(&self, manager: &ITfThreadMgr, id: u32, flags: u32) -> Result<()> {
        ITfTextInputProcessor_Impl::Deactivate(self)?;
        // A server outside this session must not see input on a secure desktop.
        if flags & TF_TMAE_SECUREMODE != 0 {
            return Err(E_FAIL.into());
        }
        let source = manager.cast::<ITfSource>()?;
        let keyboard = manager.cast::<ITfKeystrokeMgr>()?;
        let client = Client::new().map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        self.shared.state.borrow_mut().activation = Some(Activation {
            manager: manager.clone(),
            source: source.clone(),
            keyboard: keyboard.clone(),
            document_cookie: None,
            thread_cookie: None,
            keyboard_advised: false,
            foreground: true,
            flags,
            id,
            client,
            indicator: None,
            observed_modifiers: ObservedModifiers::default(),
            non_editable_burst: NonEditableBurst::default(),
        });
        let advise = (|| {
            let document_sink = self.to_interface::<ITfThreadMgrEventSink>();
            let thread_sink = self.to_interface::<ITfThreadFocusSink>();
            let key_sink = self.to_interface::<ITfKeyEventSink>();
            let cookie = unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &document_sink)? };
            if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                activation.document_cookie = Some(cookie);
            }
            let cookie = unsafe { source.AdviseSink(&ITfThreadFocusSink::IID, &thread_sink)? };
            if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                activation.thread_cookie = Some(cookie);
            }
            unsafe { keyboard.AdviseKeyEventSink(id, &key_sink, true)? };
            if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                activation.keyboard_advised = true;
            }
            Ok(())
        })();
        if advise.is_err() {
            let _ = ITfTextInputProcessor_Impl::Deactivate(self);
            return advise;
        }
        let indicator = match ModeIndicator::attach(manager) {
            Ok(indicator) => Some(Rc::new(indicator)),
            Err(error) => {
                fault!("mode-indicator", "ModeIndicator::attach failed: {error}");
                None
            }
        };
        if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
            activation.indicator = indicator;
        }
        self.refresh_focus(None);
        Ok(())
    }

    fn foreground(&self, foreground: bool) {
        if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
            activation.foreground = foreground;
            activation.observed_modifiers.clear();
            activation.non_editable_burst.reset();
        }
        if foreground {
            self.refresh_focus(None);
        } else {
            self.shared.end_target();
        }
    }

    fn refresh_focus(&self, popped_context: Option<&ITfContext>) {
        let manager = self
            .shared
            .state
            .borrow()
            .activation
            .as_ref()
            .map(|a| a.manager.clone());
        let document = manager.and_then(|manager| unsafe { manager.GetFocus().ok() });
        self.bind_document(document.as_ref(), popped_context);
    }

    fn bind_document(
        &self,
        document: Option<&ITfDocumentMgr>,
        popped_context: Option<&ITfContext>,
    ) {
        let foreground = self
            .shared
            .state
            .borrow()
            .activation
            .as_ref()
            .is_some_and(|a| a.foreground);
        let Some((document, context)) = document.filter(|_| foreground).and_then(|document| {
            let top = unsafe { document.GetTop() }.ok()?;
            (popped_context != Some(&top)).then_some((document, top))
        }) else {
            self.shared.end_target();
            return;
        };
        if self
            .shared
            .state
            .borrow()
            .target
            .as_ref()
            .is_some_and(|target| target.context == context)
        {
            return;
        }
        self.shared.end_target();
        let target = Rc::new(Target {
            context,
            document: document.clone(),
            composition: RefCell::default(),
            presentation: RefCell::default(),
            retired: Cell::new(false),
            revision: Cell::new(0),
            pending_writes: Cell::new(0),
            sinks: RefCell::default(),
            last_test: Cell::new(None),
        });
        self.shared.state.borrow_mut().target = Some(target.clone());
        if let Ok(source) = target.context.cast::<ITfSource>() {
            let edit_sink = self.to_interface::<ITfTextEditSink>();
            let layout_sink = self.to_interface::<ITfTextLayoutSink>();
            let edit = unsafe { source.AdviseSink(&ITfTextEditSink::IID, &edit_sink) }.ok();
            let layout = unsafe { source.AdviseSink(&ITfTextLayoutSink::IID, &layout_sink) }.ok();
            *target.sinks.borrow_mut() = Some(ContextSinks {
                source,
                edit,
                layout,
            });
        }
        if editable(&target.context)
            && let Some(activation) = &mut self.shared.state.borrow_mut().activation
        {
            activation.client.warm();
        }
    }

    fn key(&self, context: Ref<ITfContext>, message: KeyMessage, test: bool) -> BOOL {
        let started = std::time::Instant::now();
        let eaten = self.key_inner(context, message, test);
        trace!("key {message:?} test={test} eaten={} in {:?}", eaten.as_bool(), started.elapsed());
        eaten
    }

    fn key_inner(&self, context: Ref<ITfContext>, message: KeyMessage, test: bool) -> BOOL {
        let Some(context) = context.as_ref() else {
            trace!("key without context");
            if !message.is_release() {
                fault!(
                    "key-no-context",
                    "key bypassed TIP (class={}, test={test}): TSF passed null context",
                    message.key_class()
                );
            }
            return false.into();
        };
        let target = self.shared.target(context).or_else(|| {
            // TSF sends keys only to the keyboard TIP of the focused thread, so a key proves focus
            // even when switching programs left a blur without its refocus notification.
            if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                activation.foreground = true;
            }
            // A host may notify its context pop before the new top is visible.
            self.refresh_focus(None);
            self.shared.target(context)
        });
        let Some(target) = target else {
            trace!("key without a focused target");
            if !message.is_release() {
                let (activated, foreground, focus_diag) = {
                    let state = self.shared.state.borrow();
                    let activated = state.activation.is_some();
                    let foreground = state.activation.as_ref().is_some_and(|a| a.foreground);
                    let focus_diag = match &state.activation {
                        None => "no-activation",
                        Some(activation) => match unsafe { activation.manager.GetFocus() } {
                            Err(_) => "GetFocus-none",
                            Ok(doc) => match unsafe { doc.GetTop() } {
                                Err(_) => "GetTop-err",
                                Ok(top) if &top == context => "top-matched-but-unbound",
                                Ok(_) => "top-context-mismatch",
                            },
                        },
                    };
                    (activated, foreground, focus_diag)
                };
                fault!(
                    "key-no-target",
                    "key bypassed TIP (class={}, test={test}): no focused target (activated={activated}, foreground={foreground}, focus={focus_diag})",
                    message.key_class()
                );
            }
            return false.into();
        };
        if let Some((previous, eaten)) = target.last_test.get()
            && previous == message
        {
            if !test {
                target.last_test.set(None);
            }
            return eaten.into();
        }
        target.last_test.set(None);

        let now_ms = unsafe { GetTickCount64() };
        if let Some(bit) = message.modifier_bit()
            && let Some(activation) = &mut self.shared.state.borrow_mut().activation
        {
            activation
                .observed_modifiers
                .record(bit, message.is_release(), now_ms);
        }
        let observed = self
            .shared
            .state
            .borrow()
            .activation
            .as_ref()
            .map_or(crate::key::ModifierMask::EMPTY, |a| {
                a.observed_modifiers.fresh_mask(now_ms)
            });

        let eaten = if let Some(reason) = non_editable_reason(context) {
            trace!("key in a read-only context ({})", reason.label());
            let plain_letter = message.is_letter_down(observed);
            if reason.is_fault() && plain_letter {
                fault!(
                    "key-non-editable",
                    "letter bypassed TIP (test={test}): context not editable ({})",
                    reason.label()
                );
            } else if plain_letter {
                let burst = self
                    .shared
                    .state
                    .borrow_mut()
                    .activation
                    .as_mut()
                    .is_some_and(|a| {
                        a.non_editable_burst.record(
                            now_ms,
                            message.vkey(),
                            message.is_repeat(),
                        )
                    });
                if burst {
                    fault!(
                        "key-non-editable-burst",
                        "4+ plain letters bypassed TIP in non-editable context ({})",
                        reason.label()
                    );
                }
            }
            self.shared.abort(&target);
            false
        } else {
            if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                activation.non_editable_burst.reset();
            }
            let (request, stale) = message.request(observed);
            if !stale.is_empty() {
                if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                    activation.observed_modifiers.remove_mask(stale);
                }
                trace!(
                    "stripped stale modifier mask={:#x} after focus switch",
                    stale.bits()
                );
            }
            match request {
                Some(Request::Disarm) => {
                    if let Some(activation) = &mut self.shared.state.borrow_mut().activation {
                        activation.client.disarm();
                    }
                    false
                }
                Some(request) => self
                    .shared
                    .request(&target, request, message.is_letter_down(observed)),
                None => {
                    if message.is_letter_down(observed) {
                        fault!(
                            "key-unmapped",
                            "letter bypassed TIP (test={test}): KeyMessage::request returned None"
                        );
                    }
                    false
                }
            }
        };
        if test && !target.retired.get() {
            target.last_test.set(Some((message, eaten)));
        }
        eaten.into()
    }
}

impl Shared {
    fn target(&self, context: &ITfContext) -> Option<Rc<Target>> {
        self.state
            .borrow()
            .target
            .clone()
            .filter(|target| &target.context == context)
    }

    fn end_target(self: &Rc<Self>) {
        let target = self.state.borrow_mut().target.take();
        let Some(target) = target else { return };
        target.retired.set(true);
        self.abort(&target);
        let sinks = target.sinks.borrow_mut().take();
        drop(sinks);
    }

    pub(crate) fn abort(self: &Rc<Self>, target: &Rc<Target>) {
        target.revision.set(target.revision.get().wrapping_add(1));
        target.last_test.set(None);
        self.hide(target);
        let id = {
            let mut state = self.state.borrow_mut();
            let clear = state
                .target
                .as_ref()
                .is_none_or(|current| Rc::ptr_eq(target, current));
            let Some(activation) = &mut state.activation else {
                return;
            };
            if clear {
                activation.client.clear();
            }
            activation.id
        };
        if target.composition.borrow().is_some() || target.pending_writes.get() != 0 {
            let _ = edit::cancel(self, target, id);
        }
    }

    pub(crate) fn drop_placeholder(self: &Rc<Self>, target: &Rc<Target>) {
        let id = self.state.borrow().activation.as_ref().map(|activation| activation.id);
        if let Some(id) = id {
            let _ = edit::cancel(self, target, id);
        }
    }

    pub(crate) fn composition_lost(&self, target: &Target) {
        target.revision.set(target.revision.get().wrapping_add(1));
        target.last_test.set(None);
        self.hide(target);
        if !target.retired.get()
            && let Some(activation) = &mut self.state.borrow_mut().activation
        {
            activation.client.clear();
        }
    }

    pub(crate) fn choose(self: &Rc<Self>, target: &Rc<Target>, index: usize) {
        if !target.retired.get() && editable(&target.context) {
            self.request(target, Request::Select { index }, false);
        }
    }

    fn request(self: &Rc<Self>, target: &Rc<Target>, request: Request, plain_letter: bool) -> bool {
        let key_modifiers = match request {
            Request::Key { modifiers, .. } => Some(modifiers),
            _ => None,
        };
        let is_letter = plain_letter
            || matches!(
                request,
                Request::Key {
                    keysym,
                    modifiers: 0
                } if (0x61..=0x7a).contains(&keysym)
            );
        let (result, id, indicator) = {
            let mut state = self.state.borrow_mut();
            if target.retired.get()
                || state
                    .target
                    .as_ref()
                    .is_none_or(|current| !Rc::ptr_eq(target, current))
            {
                if is_letter {
                    fault!(
                        "request-stale-target",
                        "letter dropped: target retired={} or no longer focused",
                        target.retired.get()
                    );
                }
                return false;
            }
            let Some(activation) = &mut state.activation else {
                if is_letter {
                    fault!("request-not-activated", "letter dropped: TIP not activated");
                }
                return false;
            };
            (
                activation.client.request(request),
                activation.id,
                activation.indicator.clone(),
            )
        };
        match result {
            Ok(frame) => {
                if is_letter
                    && !frame.ascii_mode
                    && !frame.handled
                    && frame.composition.is_none()
                    && frame.commit.is_none()
                {
                    fault!(
                        "rime-unhandled-chinese",
                        "letter unhandled in Chinese mode (ascii_mode=false, handled=false, modifiers={:#x})",
                        key_modifiers.unwrap_or(0)
                    );
                }
                if let Some(indicator) = indicator {
                    indicator.update(Some(frame.ascii_mode));
                }
                self.apply(target, id, frame)
            }
            Err(RequestError::Unsent) => {
                trace!("request unsent");
                // The application gets this key, but librime never saw it. Without a disarm, the
                // release of a held Shift reads as a solo tap and switches to English.
                if let Some(activation) = &mut self.state.borrow_mut().activation {
                    activation.client.disarm();
                }
                false
            }
            Err(error @ (RequestError::Indeterminate | RequestError::Rejected(_))) => {
                trace!("request failed: {error:?}");
                if let Some(activation) = &mut self.state.borrow_mut().activation {
                    activation.client.reset();
                    activation.client.warm();
                }
                if let Some(indicator) = indicator {
                    indicator.update(None);
                }
                self.abort(target);
                true
            }
        }
    }

    fn apply(self: &Rc<Self>, target: &Rc<Target>, id: u32, frame: Frame) -> bool {
        let handled = frame.handled;
        let has_commit = frame.commit.is_some();
        let has_composition = frame.composition.is_some();
        if (has_commit
            || has_composition
            || frame.menu.is_some()
            || target.pending_writes.get() != 0
            || target.composition.borrow().is_some()
            || target.presentation.borrow().is_some())
            && let Err(error) = edit::apply(self, target, id, frame)
        {
            fault!(
                "edit-apply",
                "edit::apply failed (handled={handled}, commit={has_commit}, comp={has_composition}): {error}"
            );
            self.abort(target);
        }
        handled
    }

    pub(crate) fn show(
        self: &Rc<Self>,
        target: &Rc<Target>,
        panel: Panel,
        anchor: Option<Anchor>,
        owner: Option<HWND>,
    ) {
        if target.retired.get() {
            return;
        }
        let existing = target.presentation.borrow().clone();
        if let Some(existing) = existing {
            existing.update(panel, anchor, owner);
            return;
        }
        let manager = self
            .state
            .borrow()
            .activation
            .as_ref()
            .map(|a| (a.manager.clone(), a.flags));
        let Some((manager, flags)) = manager else {
            return;
        };
        let revision = target.revision.get();
        let presentation = Rc::new(Presentation::new(
            self, target, &manager, flags, panel, anchor, owner,
        ));
        if !target.retired.get() && target.revision.get() == revision {
            *target.presentation.borrow_mut() = Some(presentation.clone());
            presentation.publish();
        }
    }

    pub(crate) fn hide(&self, target: &Target) {
        let presentation = target.presentation.borrow_mut().take();
        if let Some(presentation) = presentation {
            presentation.close();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NonEditableReason {
    GetStatusFailed,
    ReadonlyLoading,
    Readonly,
    Loading,
    KeyboardDisabled,
    EmptyContext,
}

impl NonEditableReason {
    fn label(self) -> &'static str {
        match self {
            Self::GetStatusFailed => "GetStatus-failed",
            Self::ReadonlyLoading => "TF_SD_READONLY|TF_SD_LOADING",
            Self::Readonly => "TF_SD_READONLY",
            Self::Loading => "TF_SD_LOADING",
            Self::KeyboardDisabled => "KEYBOARD_DISABLED",
            Self::EmptyContext => "EMPTYCONTEXT",
        }
    }

    /// Browsers and Electron apps routinely keep a `TF_SD_READONLY` / `KEYBOARD_DISABLED` /
    /// `EMPTYCONTEXT` TSF document focused whenever the user is outside a text field (reading a
    /// web page, pressing Ctrl+C/Ctrl+T, or using media hotkeys). Only genuinely abnormal states
    /// belong in the always-on fault log.
    fn is_fault(self) -> bool {
        matches!(
            self,
            Self::GetStatusFailed | Self::Loading | Self::ReadonlyLoading
        )
    }
}

fn editable(context: &ITfContext) -> bool {
    non_editable_reason(context).is_none()
}

fn non_editable_reason(context: &ITfContext) -> Option<NonEditableReason> {
    let Ok(status) = (unsafe { context.GetStatus() }) else {
        return Some(NonEditableReason::GetStatusFailed);
    };
    let readonly = status.dwDynamicFlags & TF_SD_READONLY != 0;
    let loading = status.dwDynamicFlags & TF_SD_LOADING != 0;
    match (readonly, loading) {
        (true, true) => return Some(NonEditableReason::ReadonlyLoading),
        (true, false) => return Some(NonEditableReason::Readonly),
        (false, true) => return Some(NonEditableReason::Loading),
        (false, false) => {}
    }
    let Ok(compartments) = context.cast::<ITfCompartmentMgr>() else {
        return None;
    };
    for (guid, reason) in [
        (
            GUID_COMPARTMENT_KEYBOARD_DISABLED,
            NonEditableReason::KeyboardDisabled,
        ),
        (
            GUID_COMPARTMENT_EMPTYCONTEXT,
            NonEditableReason::EmptyContext,
        ),
    ] {
        if unsafe {
            compartments
                .GetCompartment(&guid)
                .and_then(|compartment| compartment.GetValue())
        }
        .ok()
        .and_then(|value| i32::try_from(&value).ok())
        .is_some_and(|disabled| disabled != 0)
        {
            return Some(reason);
        }
    }
    None
}

impl ITfTextInputProcessor_Impl for Tip_Impl {
    fn Activate(&self, manager: Ref<ITfThreadMgr>, id: u32) -> Result<()> {
        self.activate(manager.ok()?, id, 0)
    }

    fn Deactivate(&self) -> Result<()> {
        trace!("deactivate");
        self.shared.end_target();
        let activation = self.shared.state.borrow_mut().activation.take();
        if let Some(activation) = activation {
            if activation.keyboard_advised {
                let _ = unsafe { activation.keyboard.UnadviseKeyEventSink(activation.id) };
            }
            for cookie in [activation.thread_cookie, activation.document_cookie]
                .into_iter()
                .flatten()
            {
                let _ = unsafe { activation.source.UnadviseSink(cookie) };
            }
        }
        Ok(())
    }
}

impl ITfTextInputProcessorEx_Impl for Tip_Impl {
    fn ActivateEx(&self, manager: Ref<ITfThreadMgr>, id: u32, flags: u32) -> Result<()> {
        self.activate(manager.ok()?, id, flags)
    }
}

impl ITfKeyEventSink_Impl for Tip_Impl {
    fn OnSetFocus(&self, foreground: BOOL) -> Result<()> {
        trace!("key focus foreground={}", foreground.as_bool());
        self.foreground(foreground.as_bool());
        Ok(())
    }

    fn OnTestKeyDown(&self, context: Ref<ITfContext>, key: WPARAM, data: LPARAM) -> Result<BOOL> {
        Ok(self.key(context, KeyMessage::new(key, data, false), true))
    }

    fn OnTestKeyUp(&self, context: Ref<ITfContext>, key: WPARAM, data: LPARAM) -> Result<BOOL> {
        Ok(self.key(context, KeyMessage::new(key, data, true), true))
    }

    fn OnKeyDown(&self, context: Ref<ITfContext>, key: WPARAM, data: LPARAM) -> Result<BOOL> {
        Ok(self.key(context, KeyMessage::new(key, data, false), false))
    }

    fn OnKeyUp(&self, context: Ref<ITfContext>, key: WPARAM, data: LPARAM) -> Result<BOOL> {
        Ok(self.key(context, KeyMessage::new(key, data, true), false))
    }

    fn OnPreservedKey(&self, _: Ref<ITfContext>, _: *const GUID) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl ITfThreadFocusSink_Impl for Tip_Impl {
    fn OnSetThreadFocus(&self) -> Result<()> {
        trace!("thread focus set");
        self.foreground(true);
        Ok(())
    }

    fn OnKillThreadFocus(&self) -> Result<()> {
        trace!("thread focus killed");
        self.foreground(false);
        Ok(())
    }
}

impl ITfThreadMgrEventSink_Impl for Tip_Impl {
    fn OnInitDocumentMgr(&self, _: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnUninitDocumentMgr(&self, document: Ref<ITfDocumentMgr>) -> Result<()> {
        let current = self.shared.state.borrow().target.clone();
        if current.is_some_and(|target| Some(&target.document) == document.as_ref()) {
            self.shared.end_target();
        }
        Ok(())
    }

    fn OnSetFocus(&self, document: Ref<ITfDocumentMgr>, _: Ref<ITfDocumentMgr>) -> Result<()> {
        self.bind_document(document.as_ref(), None);
        Ok(())
    }

    fn OnPushContext(&self, _: Ref<ITfContext>) -> Result<()> {
        self.refresh_focus(None);
        Ok(())
    }

    fn OnPopContext(&self, context: Ref<ITfContext>) -> Result<()> {
        self.refresh_focus(context.as_ref());
        Ok(())
    }
}

impl ITfTextEditSink_Impl for Tip_Impl {
    fn OnEndEdit(
        &self,
        context: Ref<ITfContext>,
        cookie: u32,
        record: Ref<ITfEditRecord>,
    ) -> Result<()> {
        let Some(target) = context
            .as_ref()
            .and_then(|context| self.shared.target(context))
        else {
            return Ok(());
        };
        if unsafe { record.ok()?.GetSelectionStatus()? }.as_bool()
            && edit::selection_left_composition(&target, cookie)?
        {
            if matches!(*target.composition.borrow(), Some(Composition::Placeholder(_))) {
                self.shared.drop_placeholder(&target);
            } else {
                self.shared.abort(&target);
            }
        }
        Ok(())
    }
}

impl ITfTextLayoutSink_Impl for Tip_Impl {
    fn OnLayoutChange(
        &self,
        context: Ref<ITfContext>,
        code: TfLayoutCode,
        _: Ref<ITfContextView>,
    ) -> Result<()> {
        let Some(target) = context
            .as_ref()
            .and_then(|context| self.shared.target(context))
        else {
            return Ok(());
        };
        let presentation = target.presentation.borrow().clone();
        let Some(presentation) = presentation else {
            return Ok(());
        };
        if code == TF_LC_DESTROY {
            presentation.anchor(None, None);
        } else {
            let id = self
                .shared
                .state
                .borrow()
                .activation
                .as_ref()
                .map(|a| a.id)
                .ok_or(E_ABORT)?;
            edit::reposition(&target, id)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{NonEditableBurst, NonEditableReason};

    #[test]
    fn normal_readonly_contexts_are_not_faults() {
        assert!(!NonEditableReason::Readonly.is_fault());
        assert!(!NonEditableReason::KeyboardDisabled.is_fault());
        assert!(!NonEditableReason::EmptyContext.is_fault());
        assert!(NonEditableReason::GetStatusFailed.is_fault());
        assert!(NonEditableReason::Loading.is_fault());
        assert!(NonEditableReason::ReadonlyLoading.is_fault());
    }

    #[test]
    fn non_editable_burst_fires_only_for_distinct_typing_within_window() {
        let mut burst = NonEditableBurst::default();
        // Repeated same key (e.g. scrolling with j) or auto-repeat must not fire.
        for t in [100, 200, 300, 400, 500] {
            assert!(!burst.record(t, 0x4a, false));
        }
        assert!(!burst.record(550, 0x4b, true));
        burst.reset();

        // 4 distinct-enough non-repeat letters within 2s fires once and resets.
        assert!(!burst.record(1_000, 0x41, false));
        assert!(!burst.record(1_150, 0x53, false));
        assert!(!burst.record(1_300, 0x44, false));
        assert!(burst.record(1_450, 0x46, false));
        assert!(!burst.record(1_500, 0x47, false));

        // Spread wider than 2s window does not fire.
        burst.reset();
        assert!(!burst.record(1_000, 0x41, false));
        assert!(!burst.record(2_000, 0x53, false));
        assert!(!burst.record(4_500, 0x44, false));
        assert!(!burst.record(5_000, 0x46, false));
    }
}
