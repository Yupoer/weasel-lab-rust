#include "stdafx.h"
#include "WeaselTSF.h"
#include "EditSession.h"
#include "ResponseParser.h"
#include "CandidateList.h"
#include <WeaselPendingEdit.h>

/* Start Composition */
class CStartCompositionEditSession : public CEditSession {
 public:
  CStartCompositionEditSession(com_ptr<WeaselTSF> pTextService,
                               com_ptr<ITfContext> pContext,
                               BOOL fCUASWorkaroundEnabled,
                               BOOL inlinePreeditEnabled)
      : CEditSession(pTextService, pContext),
        _inlinePreeditEnabled(inlinePreeditEnabled),
        _generation(pTextService->_EditSessionGeneration()),
        _expected(pTextService->_GetComposition(pContext)) {
    _fCUASWorkaroundEnabled = fCUASWorkaroundEnabled;
  }

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  BOOL _fCUASWorkaroundEnabled;
  BOOL _inlinePreeditEnabled;
  const unsigned long long _generation;
  com_ptr<ITfComposition> _expected;
};

STDAPI CStartCompositionEditSession::DoEditSession(TfEditCookie ec) {
  if (!_pTextService->_IsEditSessionValid(_generation) ||
      !_pTextService->_IsCurrentComposition(_pContext, _expected))
    return E_ABORT;
  HRESULT hr = E_FAIL;
  com_ptr<ITfInsertAtSelection> pInsertAtSelection;
  com_ptr<ITfRange> pRangeComposition;
  if (_pContext->QueryInterface(IID_ITfInsertAtSelection,
                                (LPVOID*)&pInsertAtSelection) != S_OK)
    return hr;
  if (pInsertAtSelection->InsertTextAtSelection(ec, TF_IAS_QUERYONLY, NULL, 0,
                                                &pRangeComposition) != S_OK)
    return hr;

  com_ptr<ITfContextComposition> pContextComposition;
  com_ptr<ITfComposition> pComposition;
  if (_pContext->QueryInterface(IID_ITfContextComposition,
                                (LPVOID*)&pContextComposition) != S_OK)
    return hr;
  hr = pContextComposition->StartComposition(
      ec, pRangeComposition, _pTextService, &pComposition);
  if (FAILED(hr))
    return hr;
  if (!pComposition)
    return E_FAIL;
  {
    _pTextService->_SetComposition(pComposition, _pContext);

    /* WORKAROUND:
     *   CUAS does not provide a correct GetTextExt() position unless the
     * composition is filled with characters. So we insert a zero width space
     * here. The workaround is only needed when inline preedit is not enabled.
     *   See https://github.com/rime/weasel/pull/883#issuecomment-1567625762
     */
    if (!_inlinePreeditEnabled) {
      hr = pRangeComposition->SetText(ec, TF_ST_CORRECTION, L" ", 1);
      if (FAILED(hr))
        return hr;
    }

    /* set selection */
    TF_SELECTION tfSelection;
    hr = pRangeComposition->Collapse(
        ec, _inlinePreeditEnabled ? TF_ANCHOR_END : TF_ANCHOR_START);
    if (FAILED(hr))
      return hr;
    tfSelection.range = pRangeComposition;
    tfSelection.style.ase = TF_AE_NONE;
    tfSelection.style.fInterimChar = FALSE;
    hr = _pContext->SetSelection(ec, 1, &tfSelection);
  }

  return hr;
}

HRESULT WeaselTSF::_StartComposition(com_ptr<ITfContext> pContext,
                                  BOOL fCUASWorkaroundEnabled,
                                  const TfEditCookie* grantedCookie) {
  com_ptr<CStartCompositionEditSession> pStartCompositionEditSession;
  pStartCompositionEditSession.Attach(new CStartCompositionEditSession(
      this, pContext, fCUASWorkaroundEnabled, _cand->style().inline_preedit));
  if (_IsActiveCompositionContext(pContext))
    _cand->StartUI();
  if (pStartCompositionEditSession != nullptr) {
    HRESULT hr;
    if (grantedCookie)
      return pStartCompositionEditSession->DoEditSession(*grantedCookie);
    const HRESULT requested = pContext->RequestEditSession(_tfClientId, pStartCompositionEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
    return FAILED(requested) ? requested : hr;
  }
  return E_OUTOFMEMORY;
}

/* End Composition */
class CEndCompositionEditSession : public CEditSession {
 public:
  CEndCompositionEditSession(com_ptr<WeaselTSF> pTextService,
                             com_ptr<ITfContext> pContext,
                             com_ptr<ITfComposition> pComposition,
                             BOOL clear = TRUE)
      : CEditSession(pTextService, pContext), _clear(clear),
        _generation(pTextService->_EditSessionGeneration()) {
    _pComposition = pComposition;
  }

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  com_ptr<ITfComposition> _pComposition;
  BOOL _clear;
  const unsigned long long _generation;
};

STDAPI CEndCompositionEditSession::DoEditSession(TfEditCookie ec) {
  if (!_pTextService->_IsEditSessionValid(_generation) ||
      !_pTextService->_IsCurrentComposition(_pContext, _pComposition))
    return E_ABORT;
  /* Clear the dummy text we set before, if any. */
  if (_pComposition == nullptr)
    return S_OK;

  _pTextService->_ClearCompositionDisplayAttributes(ec, _pContext);

  com_ptr<ITfRange> pCompositionRange;
  if (_clear) {
    HRESULT result = _pComposition->GetRange(&pCompositionRange);
    if (FAILED(result))
      return result;
    result = pCompositionRange->SetText(ec, 0, L"", 0);
    if (FAILED(result))
      return result;
  }

  return _pTextService->_CompleteComposition(ec, _pContext, _pComposition);
}

HRESULT WeaselTSF::_EndComposition(com_ptr<ITfContext> pContext, BOOL clear,
                                const TfEditCookie* grantedCookie) {
  CEndCompositionEditSession* pEditSession;
  HRESULT hr;

  if (_IsActiveCompositionContext(pContext))
    _cand->EndUI();
  if ((pEditSession = new CEndCompositionEditSession(
           this, pContext, _GetComposition(pContext), clear)) != NULL) {
    HRESULT result;
    if (grantedCookie)
      result = pEditSession->DoEditSession(*grantedCookie);
    else {
      const HRESULT requested = pContext->RequestEditSession(_tfClientId, pEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
      result = FAILED(requested) ? requested : hr;
    }
    pEditSession->Release();
    return result;
  }
  return E_OUTOFMEMORY;
}

/* Get Text Extent */
class CGetTextExtentEditSession : public CEditSession {
 public:
  CGetTextExtentEditSession(com_ptr<WeaselTSF> pTextService,
                            com_ptr<ITfContext> pContext,
                            com_ptr<ITfContextView> pContextView,
                            com_ptr<ITfComposition> pComposition,
                            bool enhancedPosition)
      : CEditSession(pTextService, pContext),
        _generation(pTextService->_EditSessionGeneration()) {
    _pContextView = pContextView;
    _pComposition = pComposition;
    _enhancedPosition = enhancedPosition;
  }

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  com_ptr<ITfContextView> _pContextView;
  com_ptr<ITfComposition> _pComposition;
  bool _enhancedPosition;
  const unsigned long long _generation;
};

STDAPI CGetTextExtentEditSession::DoEditSession(TfEditCookie ec) {
  if (!_pTextService->_IsEditSessionValid(_generation) ||
      !_pTextService->_IsCurrentComposition(_pContext, _pComposition) ||
      !_pTextService->_IsActiveCompositionContext(_pContext))
    return E_ABORT;
  com_ptr<ITfInsertAtSelection> pInsertAtSelection;
  com_ptr<ITfRange> pRangeComposition;
  ITfRange* pRange;
  RECT rc;
  BOOL fClipped;
  TF_SELECTION selection;
  ULONG nSelection;

  if (FAILED(_pContext->QueryInterface(IID_ITfInsertAtSelection,
                                       (LPVOID*)&pInsertAtSelection)))
    return E_FAIL;
  if (FAILED(_pContext->GetSelection(ec, TF_DEFAULT_SELECTION, 1, &selection,
                                     &nSelection)))
    return E_FAIL;

  if (_pComposition != nullptr && _pComposition->GetRange(&pRange) == S_OK) {
    pRange->Collapse(ec, TF_ANCHOR_START);
  } else {
    // composition end
    // note: selection.range is always an empty range
    pRange = selection.range;
  }

  if ((_pContextView->GetTextExt(ec, pRange, &rc, &fClipped)) == S_OK &&
      (rc.left != 0 || rc.top != 0)) {
    // get the foreground window pos and check if rc from GetTextExt is out of
    // window
    if (_enhancedPosition) {
      HWND hwnd;
      RECT rcForegroundWindow;
      hwnd = GetForegroundWindow();
      ::GetWindowRect(hwnd, &rcForegroundWindow);

      if (rc.left < rcForegroundWindow.left ||
          rc.left > rcForegroundWindow.right ||
          rc.top < rcForegroundWindow.top ||
          rc.top > rcForegroundWindow.bottom) {
        POINT pt;
        bool hasCaret = ::GetCaretPos(&pt);
        int offsetx = rcForegroundWindow.left - rc.left + (hasCaret ? pt.x : 0);
        int offsety = rcForegroundWindow.top - rc.top + (hasCaret ? pt.y : 0);
        rc.left += offsetx;
        rc.right += offsetx;
        rc.top += offsety;
        rc.bottom += offsety;
      }
    }
    _pTextService->_SetCompositionPosition(rc);
  }
  return S_OK;
}

/* Composition Window Handling */
BOOL WeaselTSF::_UpdateCompositionWindow(com_ptr<ITfContext> pContext) {
  com_ptr<ITfContextView> pContextView;
  if (pContext->GetActiveView(&pContextView) != S_OK)
    return FALSE;
  com_ptr<CGetTextExtentEditSession> pEditSession;
  pEditSession.Attach(
      new CGetTextExtentEditSession(this, pContext, pContextView, _GetComposition(pContext),
                                    _cand->style().enhanced_position));
  if (pEditSession == NULL) {
    return FALSE;
  }
  HRESULT hr;
  pContext->RequestEditSession(_tfClientId, pEditSession,
                               TF_ES_ASYNCDONTCARE | TF_ES_READ, &hr);
  return SUCCEEDED(hr);
}

void WeaselTSF::_SetCompositionPosition(const RECT& rc) {
  /* Test if rect is valid.
   * If it is invalid during CUAS test, we need to apply CUAS workaround */
  if (!_fCUASWorkaroundTested) {
    _fCUASWorkaroundTested = TRUE;
    if (rc.top == rc.bottom) {
      _fCUASWorkaroundEnabled = TRUE;
      return;
    }
  }
  RECT _rc;
  _rc.left = _rc.right = rc.left;
  _rc.top = _rc.bottom = rc.bottom;
  m_client.UpdateInputPosition(rc);
  _cand->UpdateInputPosition(rc);
}

/* Inline Preedit */
class CInlinePreeditEditSession : public CEditSession {
 public:
  CInlinePreeditEditSession(com_ptr<WeaselTSF> pTextService,
                            com_ptr<ITfContext> pContext,
                            com_ptr<ITfComposition> pComposition,
                            const std::shared_ptr<weasel::Context> context)
      : CEditSession(pTextService, pContext),
        _pComposition(pComposition),
        _context(context), _generation(pTextService->_EditSessionGeneration()) {}

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  com_ptr<ITfComposition> _pComposition;
  const std::shared_ptr<weasel::Context> _context;
  const unsigned long long _generation;
};

STDAPI CInlinePreeditEditSession::DoEditSession(TfEditCookie ec) {
  if (!_pTextService->_IsEditSessionValid(_generation) ||
      !_pTextService->_IsCurrentComposition(_pContext, _pComposition))
    return E_ABORT;
  std::wstring preedit = _context->preedit.str;

  com_ptr<ITfRange> pRangeComposition;
  if (_pComposition == nullptr)
    return E_FAIL;
  if ((_pComposition->GetRange(&pRangeComposition)) != S_OK)
    return E_FAIL;

  if ((pRangeComposition->SetText(ec, 0, preedit.c_str(),
                                  static_cast<LONG>(preedit.length()))) != S_OK)
    return E_FAIL;

  /* TODO: Check the availability and correctness of these values */
  int sel_cursor = -1;
  for (size_t i = 0; i < _context->preedit.attributes.size(); i++) {
    if (_context->preedit.attributes.at(i).type == weasel::HIGHLIGHTED) {
      sel_cursor = _context->preedit.attributes.at(i).range.cursor;
      break;
    }
  }

  _pTextService->_SetCompositionDisplayAttributes(ec, _pContext,
                                                  pRangeComposition);

  /* Set caret */
  LONG cch;
  TF_SELECTION tfSelection;
  HRESULT selectionResult;
  if (sel_cursor < 0) {
    selectionResult = pRangeComposition->Collapse(ec, TF_ANCHOR_END);
  } else {
    selectionResult = pRangeComposition->Collapse(ec, TF_ANCHOR_START);
    if (SUCCEEDED(selectionResult))
      selectionResult = pRangeComposition->ShiftStart(ec, sel_cursor, &cch, NULL);
  }
  if (FAILED(selectionResult))
    return selectionResult;
  tfSelection.range = pRangeComposition;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;
  return _pContext->SetSelection(ec, 1, &tfSelection);
}

HRESULT WeaselTSF::_ShowInlinePreedit(
    com_ptr<ITfContext> pContext,
    const std::shared_ptr<weasel::Context> context,
    const TfEditCookie* grantedCookie) {
  com_ptr<CInlinePreeditEditSession> pEditSession;
  pEditSession.Attach(
      new CInlinePreeditEditSession(this, pContext, _GetComposition(pContext), context));
  if (pEditSession != NULL) {
    HRESULT hr;
    if (grantedCookie)
      return pEditSession->DoEditSession(*grantedCookie);
    const HRESULT requested = pContext->RequestEditSession(_tfClientId, pEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
    return FAILED(requested) ? requested : hr;
  }
  return E_OUTOFMEMORY;
}

/* Update Composition */
class CInsertTextEditSession : public CEditSession {
 public:
  CInsertTextEditSession(com_ptr<WeaselTSF> pTextService,
                         com_ptr<ITfContext> pContext,
                         com_ptr<ITfComposition> pComposition,
                         const std::wstring& text)
      : CEditSession(pTextService, pContext),
        _text(text),
        _pComposition(pComposition),
        _generation(pTextService->_EditSessionGeneration()) {}

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  std::wstring _text;
  com_ptr<ITfComposition> _pComposition;
  const unsigned long long _generation;
};

STDMETHODIMP CInsertTextEditSession::DoEditSession(TfEditCookie ec) {
  if (!_pTextService->_IsEditSessionValid(_generation) ||
      !_pTextService->_IsCurrentComposition(_pContext, _pComposition))
    return E_ABORT;
  com_ptr<ITfRange> pRange;
  TF_SELECTION tfSelection;
  HRESULT hRet = S_OK;

  if (_pComposition == nullptr)
    return E_FAIL;
  if (FAILED(_pComposition->GetRange(&pRange)))
    return E_FAIL;

  if (FAILED(pRange->SetText(ec, 0, _text.c_str(),
                             static_cast<LONG>(_text.length()))))
    return E_FAIL;

  /* update the selection to an insertion point just past the inserted text. */
  hRet = pRange->Collapse(ec, TF_ANCHOR_END);
  if (FAILED(hRet))
    return hRet;

  tfSelection.range = pRange;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;

  hRet = _pContext->SetSelection(ec, 1, &tfSelection);

  return hRet;
}

HRESULT WeaselTSF::_InsertText(com_ptr<ITfContext> pContext,
                            const std::wstring& text,
                            const TfEditCookie* grantedCookie) {
  CInsertTextEditSession* pEditSession;
  HRESULT hr;

  if ((pEditSession = new CInsertTextEditSession(this, pContext, _GetComposition(pContext),
                                                 text)) != NULL) {
    HRESULT result;
    if (grantedCookie)
      result = pEditSession->DoEditSession(*grantedCookie);
    else {
      const HRESULT requested = pContext->RequestEditSession(_tfClientId, pEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
      result = FAILED(requested) ? requested : hr;
    }
    pEditSession->Release();
    return result;
  }

  return E_OUTOFMEMORY;
}

// One response and one context belong to one edit request. A later physical key
// (including a no-op Caps control request) must never replace either association.
class CResponseEditSession : public CEditSession {
 public:
  CResponseEditSession(com_ptr<WeaselTSF> service, com_ptr<ITfContext> context,
                       weasel::Client::ResponseData response,
                       unsigned long long generation)
      : CEditSession(service, context),
        _request(context, std::move(response), generation) {}

  STDMETHODIMP DoEditSession(TfEditCookie ec) override {
    HRESULT result = S_FALSE;
    _request.Consume([&](com_ptr<ITfContext> context,
                        weasel::Client::ResponseData response,
                        unsigned long long generation) {
      result = _pTextService->_ApplyEditResponse(
          ec, context, std::move(response), generation);
    });
    return result;
  }

 private:
  weasel::PendingEditResponse<com_ptr<ITfContext>,
                              weasel::Client::ResponseData> _request;
};

void WeaselTSF::_UpdateComposition(com_ptr<ITfContext> pContext) {
  auto response = m_client.TakeResponseData();
  _async_edit = FALSE;
  if (!pContext || response.Empty())
    return;
  _pEditSessionContext = pContext;  // Only for current UI/abort operations.
  _pComposition = _GetComposition(pContext);
  com_ptr<CResponseEditSession> edit;
  edit.Attach(new CResponseEditSession(this, pContext, std::move(response),
                                       _editSessionGeneration));
  HRESULT granted = E_FAIL;
  const HRESULT requested = pContext->RequestEditSession(
      _tfClientId, edit, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &granted);
  _async_edit = SUCCEEDED(requested) && granted == TF_S_ASYNC;
  // Rejected requests release their owned response/context with 'edit'; accepted
  // asynchronous requests retain the COM reference held by TSF until completion.
  _UpdateCompositionWindow(pContext);
}

/* Composition State */
STDAPI WeaselTSF::OnCompositionTerminated(TfEditCookie ecWrite,
                                          ITfComposition* pComposition) {
  // NOTE:
  // This will be called when an edit session ended up with an empty composition
  // string, Even if it is closed normally. Silly M$.

  if (pComposition == _endingComposition) {
    _FinalizeComposition(pComposition);
    return S_OK;
  }
  const bool active = pComposition == _pComposition;
  _FinalizeComposition(pComposition);
  if (active) {
    m_client.ClearComposition();
    _committed = TRUE;
    _cand->Destroy();
  }
  return S_OK;
}

void WeaselTSF::_AbortComposition(bool clear) {
  m_client.ClearComposition();
  if (_IsComposing()) {
    _EndComposition(_pEditSessionContext, clear);
  }
  _committed = TRUE;
  _cand->Destroy();
}

namespace {
com_ptr<IUnknown> ContextIdentity(com_ptr<ITfContext> context) {
  com_ptr<IUnknown> identity;
  if (context)
    context->QueryInterface(IID_IUnknown, reinterpret_cast<void**>(&identity));
  return identity;
}
}  // namespace

void WeaselTSF::_InvalidatePendingEditSessions() {
  ++_editSessionGeneration;
  _compositionBindings.Clear();
  _pComposition.Release();
  _endingComposition.Release();
  _pEditSessionContext.Release();
}

com_ptr<ITfComposition> WeaselTSF::_GetComposition(com_ptr<ITfContext> context) const {
  const auto identity = ContextIdentity(context);
  return identity ? _compositionBindings.Get(identity) : com_ptr<ITfComposition>();
}

bool WeaselTSF::_IsActiveCompositionContext(com_ptr<ITfContext> context) const {
  const auto identity = ContextIdentity(context);
  return identity && identity == ContextIdentity(_pEditSessionContext);
}

bool WeaselTSF::_IsCurrentComposition(com_ptr<ITfContext> context,
                                      com_ptr<ITfComposition> expected) const {
  return ContextIdentity(context) && _GetComposition(context) == expected;
}

void WeaselTSF::_FinalizeComposition(com_ptr<ITfComposition> expected) {
  if (!expected)
    return;
  _compositionBindings.Remove(expected);
  if (_pComposition == expected)
    _pComposition.Release();
}

void WeaselTSF::_SetComposition(com_ptr<ITfComposition> pComposition,
                                  com_ptr<ITfContext> context) {
  auto identity = ContextIdentity(context);
  if (!identity || !pComposition)
    return;
  _compositionBindings.Set(identity, context, pComposition);
  if (_IsActiveCompositionContext(context))
    _pComposition = pComposition;
}

HRESULT WeaselTSF::_CompleteComposition(TfEditCookie ec,
                                        com_ptr<ITfContext> context,
                                        com_ptr<ITfComposition> expected) {
  if (!expected || !_IsCurrentComposition(context, expected))
    return E_ABORT;
  auto previous = _endingComposition;
  _endingComposition = expected;
  const HRESULT result = expected->EndComposition(ec);
  _endingComposition = previous;
  if (SUCCEEDED(result))
    _FinalizeComposition(expected);
  return result;
}

BOOL WeaselTSF::_IsComposing() {
  return _pComposition != NULL;
}
