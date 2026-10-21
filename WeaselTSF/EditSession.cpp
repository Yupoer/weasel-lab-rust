#include "stdafx.h"
#include "WeaselTSF.h"
#include "CandidateList.h"
#include "ResponseParser.h"

STDAPI WeaselTSF::DoEditSession(TfEditCookie ec) {
  // _UpdateComposition uses a dedicated response-owning CResponseEditSession.
  // Reject an unassociated invocation rather than reading a mutable channel.
  return E_UNEXPECTED;
}

HRESULT WeaselTSF::_ApplyEditResponse(
    TfEditCookie ec, com_ptr<ITfContext> pContext,
    weasel::Client::ResponseData response, unsigned long long generation) {
  if (!pContext || !_pThreadMgr || generation != _editSessionGeneration)
    return E_ABORT;
  if (response.Empty())
    return S_FALSE;
  // get commit string from server
  std::wstring commit;
  weasel::Config config;
  auto context = std::make_shared<weasel::Context>();
  weasel::Status status;
  const bool active = _IsActiveCompositionContext(pContext);
  weasel::ResponseParser parser(&commit, context.get(), &status, &config,
                                active ? &_cand->style() : nullptr);

  bool ok = response.Read(std::ref(parser));
  if (!ok)
    return E_FAIL;

  if (ok) {
    if (!commit.empty()) {
      // For auto-selecting, commit and preedit can both exist.
      // Commit and close the original composition first.
      const HRESULT result = weasel::CommitComposition(
          [&]() -> HRESULT {
            return _GetComposition(pContext) ? S_OK : _StartComposition(
                pContext, _fCUASWorkaroundEnabled && !config.inline_preedit, &ec);
          },
          [&]() { return _InsertText(pContext, commit, &ec); },
          [&]() { return _EndComposition(pContext, false, &ec); },
          [](HRESULT result) { return FAILED(result); });
      if (FAILED(result))
        return result;
      if (_IsActiveCompositionContext(pContext))
        _committed = TRUE;
    } else {
      if (_IsActiveCompositionContext(pContext))
        _committed = FALSE;
    }
    if (status.composing && !_GetComposition(pContext)) {
      const HRESULT result = _StartComposition(pContext,
                        _fCUASWorkaroundEnabled && !config.inline_preedit, &ec);
      if (FAILED(result))
        return result;
    } else if (!status.composing && _GetComposition(pContext)) {
      const HRESULT result = _EndComposition(pContext, true, &ec);
      if (FAILED(result))
        return result;
    }
    if (_GetComposition(pContext) && config.inline_preedit) {
      const HRESULT result = _ShowInlinePreedit(pContext, context, &ec);
      if (FAILED(result))
        return result;
    }
    if (_IsActiveCompositionContext(pContext))
      _UpdateCompositionWindow(pContext);
  }

  if (ok && _IsActiveCompositionContext(pContext)) {
    _status = status;
    _UpdateLanguageBar(_status);
    _UpdateUI(*context, _status);
  }

  return S_OK;
}
