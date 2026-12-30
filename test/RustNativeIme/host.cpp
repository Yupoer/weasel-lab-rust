#include <windows.h>
#include <msctf.h>
#include <textstor.h>
#include <wrl/client.h>
#include <wrl/implements.h>

#include <filesystem>
#include <iostream>
#include <latch>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <system_error>
#include <thread>

namespace {
using Microsoft::WRL::ComPtr;
using Microsoft::WRL::Make;

constexpr CLSID kTipClsid{0x60d6a742, 0xde98, 0x458d, {0x97, 0x9a, 0xdc, 0xef, 0xf2, 0x20, 0x7b, 0x8d}};
constexpr GUID kInputModeItem{0x2c77a81e, 0x41cc, 0x4178, {0xa3, 0xa7, 0x5f, 0x8a, 0x98, 0x75, 0x68, 0xe6}};
constexpr wchar_t kPreedit[] = L"\u3105\u311a";
constexpr int kLongSyllables = 24;
constexpr wchar_t kLongCandidate[] = L"\u9577\u53e5\u6e2c\u8a66";
constexpr wchar_t kLuaCandidate[] = L"\u5df4";
constexpr wchar_t kDictionaryCandidate[] = L"\u516b";

void require(HRESULT result, const char* operation) {
  if (FAILED(result)) {
    std::cerr << operation << " HRESULT=0x" << std::hex << result << '\n';
    throw std::runtime_error(operation);
  }
}

void check(bool condition, const char* assertion) {
  if (!condition) throw std::runtime_error(assertion);
}

void pump_messages() {
  MSG message{};
  while (PeekMessageW(&message, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&message);
}

void verify_server(DWORD expected_pid) {
  wchar_t user[257]{};
  DWORD units = static_cast<DWORD>(std::size(user));
  DWORD session_id = 0;
  if (!GetUserNameW(user, &units) || !ProcessIdToSessionId(GetCurrentProcessId(), &session_id)) {
    throw std::system_error(GetLastError(), std::system_category(), "Identify test account");
  }
  wchar_t suffix[128]{};
  const DWORD suffix_length =
      GetEnvironmentVariableW(L"WEASEL_RUST_PIPE_SUFFIX", suffix, static_cast<DWORD>(std::size(suffix)));
  check(suffix_length > 0 && suffix_length < std::size(suffix),
        "Set WEASEL_RUST_PIPE_SUFFIX so the test never reaches the signed-in user's IME");
  std::wstring account(user);
  for (auto& unit : account) unit = static_cast<wchar_t>(towlower(unit));
  const std::wstring name = L"\\\\.\\pipe\\WeaselRust.v1." + std::to_wstring(session_id) + L"." + account + L"." + suffix;
  HANDLE pipe = CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
  if (pipe == INVALID_HANDLE_VALUE) {
    throw std::system_error(GetLastError(), std::system_category(), "Connect to the sandbox Rust pipe");
  }
  ULONG actual_pid = 0;
  const BOOL found = GetNamedPipeServerProcessId(pipe, &actual_pid);
  const DWORD error = found ? ERROR_SUCCESS : GetLastError();
  CloseHandle(pipe);
  if (!found) throw std::system_error(error, std::system_category(), "Identify Rust pipe server");
  check(expected_pid == actual_pid, "The Rust pipe belongs to a different process");
}

// TSF rejects subscription by an unregistered TIP. Capture the actual sink the
// TIP advises and leave the surrounding document and UI services with Windows.
class DirectThreadMgr final : public ITfThreadMgr, public ITfKeystrokeMgr {
  ComPtr<ITfThreadMgr> manager_;
  ULONG refs_ = 1;

 public:
  ComPtr<ITfKeyEventSink> sink;

  explicit DirectThreadMgr(ITfThreadMgr* manager) : manager_(manager) {}

  STDMETHODIMP QueryInterface(REFIID iid, void** out) override {
    if (iid == IID_IUnknown || iid == __uuidof(ITfThreadMgr)) {
      *out = static_cast<ITfThreadMgr*>(this);
    } else if (iid == __uuidof(ITfKeystrokeMgr)) {
      *out = static_cast<ITfKeystrokeMgr*>(this);
    } else {
      return manager_->QueryInterface(iid, out);
    }
    AddRef();
    return S_OK;
  }

  STDMETHODIMP_(ULONG) AddRef() override { return ++refs_; }
  STDMETHODIMP_(ULONG) Release() override {
    const ULONG remaining = --refs_;
    if (remaining == 0) delete this;
    return remaining;
  }

  STDMETHODIMP GetFocus(ITfDocumentMgr** document) override { return manager_->GetFocus(document); }
  STDMETHODIMP GetGlobalCompartment(ITfCompartmentMgr** compartment) override {
    return manager_->GetGlobalCompartment(compartment);
  }
  STDMETHODIMP AdviseKeyEventSink(TfClientId, ITfKeyEventSink* events, BOOL) override {
    sink = events;
    return S_OK;
  }
  STDMETHODIMP UnadviseKeyEventSink(TfClientId) override {
    sink.Reset();
    return S_OK;
  }

#define NOT_USED(name, ...) STDMETHODIMP name(__VA_ARGS__) override { return E_NOTIMPL; }
  NOT_USED(Activate, TfClientId*)
  NOT_USED(Deactivate)
  NOT_USED(CreateDocumentMgr, ITfDocumentMgr**)
  NOT_USED(EnumDocumentMgrs, IEnumTfDocumentMgrs**)
  NOT_USED(SetFocus, ITfDocumentMgr*)
  NOT_USED(AssociateFocus, HWND, ITfDocumentMgr*, ITfDocumentMgr**)
  NOT_USED(IsThreadFocus, BOOL*)
  NOT_USED(GetFunctionProvider, REFCLSID, ITfFunctionProvider**)
  NOT_USED(EnumFunctionProviders, IEnumTfFunctionProviders**)
  NOT_USED(GetForeground, CLSID*)
  NOT_USED(TestKeyDown, WPARAM, LPARAM, BOOL*)
  NOT_USED(TestKeyUp, WPARAM, LPARAM, BOOL*)
  NOT_USED(KeyDown, WPARAM, LPARAM, BOOL*)
  NOT_USED(KeyUp, WPARAM, LPARAM, BOOL*)
  NOT_USED(GetPreservedKey, ITfContext*, const TF_PRESERVEDKEY*, GUID*)
  NOT_USED(IsPreservedKey, REFGUID, const TF_PRESERVEDKEY*, BOOL*)
  NOT_USED(PreserveKey, TfClientId, REFGUID, const TF_PRESERVEDKEY*, const WCHAR*, ULONG)
  NOT_USED(UnpreserveKey, REFGUID, const TF_PRESERVEDKEY*)
  NOT_USED(SetPreservedKeyDescription, REFGUID, const WCHAR*, ULONG)
  NOT_USED(GetPreservedKeyDescription, REFGUID, BSTR*)
  NOT_USED(SimulatePreservedKey, ITfContext*, REFGUID, BOOL*)
#undef NOT_USED
};

using ClassicCom = Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>;

class ReadDocument final : public Microsoft::WRL::RuntimeClass<ClassicCom, ITfEditSession> {
  ComPtr<ITfContext> context_;

 public:
  wchar_t text[128]{};
  ULONG length = 0;
  bool composing = false;

  explicit ReadDocument(ITfContext* context) : context_(context) {}

  STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
    ComPtr<ITfRange> range;
    HRESULT result = context_->GetStart(cookie, &range);
    if (FAILED(result)) return result;
    ComPtr<ITfRange> end;
    result = context_->GetEnd(cookie, &end);
    if (FAILED(result)) return result;
    result = range->ShiftEndToRange(cookie, end.Get(), TF_ANCHOR_END);
    if (FAILED(result)) return result;
    result = range->GetText(cookie, 0, text, static_cast<ULONG>(std::size(text)), &length);
    if (FAILED(result)) return result;
    ComPtr<ITfContextComposition> compositions;
    result = context_.As(&compositions);
    if (FAILED(result)) return result;
    ComPtr<IEnumITfCompositionView> enumerator;
    result = compositions->EnumCompositions(&enumerator);
    if (FAILED(result)) return result;
    ComPtr<ITfCompositionView> composition;
    ULONG count = 0;
    result = enumerator->Next(1, &composition, &count);
    composing = count == 1;
    return result;
  }
};

class MoveCaretToStart final : public Microsoft::WRL::RuntimeClass<ClassicCom, ITfEditSession> {
  ComPtr<ITfContext> context_;

 public:
  explicit MoveCaretToStart(ITfContext* context) : context_(context) {}

  STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
    ComPtr<ITfRange> start;
    HRESULT result = context_->GetStart(cookie, &start);
    if (FAILED(result)) return result;
    TF_SELECTION selection{start.Get(), {TF_AE_NONE, FALSE}};
    return context_->SetSelection(cookie, 1, &selection);
  }
};

class CandidateObserver final : public Microsoft::WRL::RuntimeClass<ClassicCom, ITfUIElementSink> {
 public:
  std::optional<DWORD> element;
  bool updated = false;

  STDMETHODIMP BeginUIElement(DWORD id, BOOL* show) override {
    element = id;
    updated = false;
    *show = FALSE;
    return S_OK;
  }
  STDMETHODIMP UpdateUIElement(DWORD id) override {
    if (element == id) updated = true;
    return S_OK;
  }
  STDMETHODIMP EndUIElement(DWORD id) override {
    if (element == id) element.reset();
    return S_OK;
  }
};

struct KeyResult {
  bool tested;
  bool eaten;
};

struct Keys {
  ITfKeyEventSink* sink;
  ITfContext* context;

  KeyResult send(WPARAM key, UINT scan, bool up) const {
    const LPARAM code = static_cast<LPARAM>((up ? 0xc0000000u : 0) | (scan << 16) | 1);
    // IMM32 (CUAS) hosts test a key from ImmProcessKey and deliver it later with a rebuilt
    // lParam; the TIP must still recognize the pair and send the key to Rime only once.
    const LPARAM delivered = code & static_cast<LPARAM>(0xc0000000u);
    BOOL tested = FALSE;
    BOOL eaten = FALSE;
    if (up) {
      require(sink->OnTestKeyUp(context, key, code, &tested), "OnTestKeyUp");
      if (tested) require(sink->OnKeyUp(context, key, delivered, &eaten), "OnKeyUp");
    } else {
      require(sink->OnTestKeyDown(context, key, code, &tested), "OnTestKeyDown");
      if (tested) require(sink->OnKeyDown(context, key, delivered, &eaten), "OnKeyDown");
    }
    pump_messages();
    return {tested != FALSE, eaten != FALSE};
  }

  KeyResult tap(WPARAM key, UINT scan) const {
    const auto down = send(key, scan, false);
    send(key, scan, true);
    return down;
  }

  void assert_handled(WPARAM key, UINT scan, const char* assertion) const {
    const auto result = tap(key, scan);
    check(result.tested && result.eaten, assertion);
  }

  void compose() const {
    assert_handled('1', 0x02, "Mandarin must handle 1");
    assert_handled('8', 0x09, "Mandarin must handle 8");
  }

  void assert_passthrough(WPARAM key, UINT scan, const char* assertion) const {
    const auto down = send(key, scan, false);
    const auto up = send(key, scan, true);
    check(!down.tested && !down.eaten && !up.tested && !up.eaten, assertion);
  }
};

void assert_document(ITfContext* context, TfClientId client, std::wstring_view expected,
                     bool composing, const char* assertion) {
  auto read = Make<ReadDocument>(context);
  check(read != nullptr, "Allocate document read edit session");
  HRESULT edit = E_PENDING;
  require(context->RequestEditSession(client, read.Get(), TF_ES_SYNC | TF_ES_READ, &edit), "Request document read");
  require(edit, "Read TSF range and composition");
  if (std::wstring_view(read->text, read->length) != expected || read->composing != composing) {
    std::cerr << "Composition: " << std::boolalpha << read->composing << "; document UTF-16 ("
              << std::dec << read->length << "):";
    for (ULONG i = 0; i < read->length; ++i) std::cerr << ' ' << std::hex << static_cast<unsigned>(read->text[i]);
    std::cerr << '\n';
    throw std::runtime_error(assertion);
  }
}

std::wstring take_bstr(BSTR string) {
  std::wstring value(string, SysStringLen(string));
  SysFreeString(string);
  return value;
}

std::wstring candidate_text(ITfCandidateListUIElement* list, UINT index) {
  BSTR string = nullptr;
  require(list->GetString(index, &string), "Read candidate text via TSF UI");
  return take_bstr(string);
}

UINT candidate_count(ITfCandidateListUIElement* list) {
  UINT count = 0;
  require(list->GetCount(&count), "Count the Rime candidates");
  return count;
}

void assert_mode(ITfLangBarItemButton* button, std::wstring_view expected, const char* assertion) {
  BSTR string = nullptr;
  require(button->GetText(&string), "Read the TSF language bar mode");
  check(take_bstr(string) == expected, assertion);
}

void verify_document(IClassFactory* factory, bool inline_preedit) {
  ComPtr<ITfTextInputProcessorEx> tip;
  require(factory->CreateInstance(nullptr, IID_PPV_ARGS(&tip)), "Create Rust TIP instance");

  ComPtr<ITfThreadMgrEx> manager;
  require(CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER,
                          IID_PPV_ARGS(&manager)), "Create real Windows TSF thread manager");
  constexpr DWORD flags = TF_TMAE_NOACTIVATETIP | TF_TMAE_NOACTIVATEKEYBOARDLAYOUT | TF_TMAE_UIELEMENTENABLEDONLY;
  TfClientId client = 0;
  require(manager->ActivateEx(&client, flags), "Activate private TSF thread manager");
  ComPtr<ITfDocumentMgr> document;
  require(manager->CreateDocumentMgr(&document), "Create TSF document manager");
  ComPtr<ITfContext> context;
  TfEditCookie context_id = 0;
  require(document->CreateContext(client, 0, nullptr, &context, &context_id), "Create TSF document context");
  require(document->Push(context.Get()), "Push TSF document context");
  require(manager->SetFocus(document.Get()), "Focus TSF document context");

  ComPtr<ITfClientId> clients;
  require(manager.As(&clients), "Query ITfClientId");
  TfClientId tip_id = 0;
  require(clients->GetClientId(kTipClsid, &tip_id), "Get the unregistered TIP's process-local client ID");
  ComPtr<ITfUIElementMgr> ui;
  require(manager.As(&ui), "Query real TSF ITfUIElementMgr");
  ComPtr<ITfSource> source;
  require(manager.As(&source), "Query TSF ITfSource");
  auto observer = Make<CandidateObserver>();
  check(observer != nullptr, "Allocate candidate observer");
  DWORD ui_cookie = 0;
  require(source->AdviseSink(__uuidof(ITfUIElementSink), observer.Get(), &ui_cookie), "Observe private TSF candidate UI");

  auto* direct = new DirectThreadMgr(manager.Get());
  ComPtr<ITfThreadMgr> bridge;
  bridge.Attach(direct);
  require(tip->ActivateEx(bridge.Get(), tip_id, flags), "Activate Rust TIP without registration");
  check(direct->sink != nullptr, "Rust TIP did not advise a key event sink");
  require(direct->sink->OnSetFocus(TRUE), "Notify Rust TIP of document focus");
  const Keys keys{direct->sink.Get(), context.Get()};
  const auto candidate_list = [&] {
    check(observer->element.has_value(), "TSF did not publish the Rime candidate list");
    check(observer->updated, "TSF did not tell the host to update the candidate list");
    ComPtr<ITfUIElement> element;
    require(ui->GetUIElement(*observer->element, &element), "Read the candidate element from TSF");
    ComPtr<ITfCandidateListUIElement> list;
    require(element.As(&list), "Read the candidate list from the UI element");
    return list;
  };

  std::wstring committed;
  const auto assert_preedit = [&](std::wstring_view preedit, const char* assertion) {
    // External preedit keeps an application composition holding one placeholder space, like
    // the original Weasel, so IMM32 clients receive commits as composition results.
    auto expected = committed;
    if (inline_preedit) expected += preedit; else expected += L' ';
    assert_document(context.Get(), client, expected, true, assertion);
  };

  keys.assert_handled('1', 0x02, "Mandarin must handle the unfinished syllable");
  if (observer->element) {
    check(candidate_count(candidate_list().Get()) == 0, "The unfinished syllable must not have candidates yet");
  }
  keys.assert_handled('8', 0x09, "Mandarin must handle 8");
  std::wstring long_preedit = kPreedit;
  for (int i = 1; i < kLongSyllables; ++i) {
    keys.compose();
    long_preedit += kPreedit;
  }
  assert_preedit(long_preedit, "48 pending Zhuyin symbols did not respect the configured host preedit mode");
  {
    auto list = candidate_list();
    check(candidate_count(list.Get()) == 1 && candidate_text(list.Get(), 0) == kLongCandidate,
          "The long sequence must offer the fixture's Chinese phrase");
  }
  keys.assert_handled(VK_RETURN, 0x1c, "Enter must commit the long Chinese phrase");
  committed = kLongCandidate;
  assert_document(context.Get(), client, committed, false, "Enter did not commit the Chinese phrase exactly once");
  check(!observer->element, "Candidate UI stayed open after Enter");

  keys.compose();
  assert_preedit(kPreedit, "18 did not respect the configured host preedit mode");
  ComPtr<ITfLangBarItemMgr> language_bar;
  require(manager.As(&language_bar), "Query real TSF ITfLangBarItemMgr");
  ComPtr<ITfLangBarItem> mode_item;
  require(language_bar->GetItem(kInputModeItem, &mode_item), "Get the TIP's input mode from TSF");
  TF_LANGBARITEMINFO mode_info{};
  require(mode_item->GetInfo(&mode_info), "Read the TSF input mode owner");
  check(mode_info.clsidService == kTipClsid, "The TSF input mode belongs to a different TIP");
  ComPtr<ITfLangBarItemButton> mode;
  require(mode_item.As(&mode), "Query the TSF input mode button");
  assert_mode(mode.Get(), L"\u4e2d", "TSF input mode must read Mandarin after composition");
  keys.assert_passthrough(VK_CAPITAL, 0x3a, "Caps Lock must pass through in Mandarin mode");
  assert_preedit(kPreedit, "Caps Lock changed the active Mandarin composition");
  keys.send(VK_SHIFT, 0x2a, false);
  keys.assert_passthrough(VK_CAPITAL, 0x3a, "Caps Lock must pass through while Shift is held");
  keys.send(VK_SHIFT, 0x2a, true);
  assert_preedit(kPreedit, "Shift with Caps Lock must not switch modes or commit");
  check(!keys.send(VK_CAPITAL, 0x3a, false).tested, "Caps Lock down must pass through before Shift");
  keys.send(VK_SHIFT, 0x2a, false);
  check(!keys.send(VK_CAPITAL, 0x3a, true).tested, "Caps Lock up must pass through while Shift is held");
  keys.send(VK_SHIFT, 0x2a, true);
  assert_preedit(kPreedit, "Caps Lock release during Shift must disarm the tap");
  auto list = candidate_list();
  check(candidate_count(list.Get()) == 2, "The fixture must offer one dictionary and one Lua candidate");
  const auto first = candidate_text(list.Get(), 0);
  const auto second = candidate_text(list.Get(), 1);
  check((first == kLuaCandidate && second == kDictionaryCandidate) ||
        (first == kDictionaryCandidate && second == kLuaCandidate), "TSF candidate texts must include Lua and dictionary entries");
  UINT selected = 0;
  require(list->GetSelection(&selected), "Read Rime's active candidate");
  if (candidate_text(list.Get(), selected) != kLuaCandidate) {
    const auto next = keys.tap(VK_DOWN, 0x150);
    check(next.tested && next.eaten, "Down must move selection in the Rime candidate list");
    require(list->GetSelection(&selected), "Read Rime's selection after Down");
    check(candidate_text(list.Get(), selected) == kLuaCandidate, "Down did not select the Lua candidate");
  }
  keys.assert_handled(VK_SPACE, 0x39, "Space must commit the active candidate");
  committed += kLuaCandidate;
  assert_document(context.Get(), client, committed, false, "Space did not commit the Lua candidate exactly once");
  check(!observer->element.has_value(), "Candidate UI stayed open after commit");

  keys.tap(VK_SHIFT, 0x2a);
  assert_mode(mode.Get(), L"\u82f1", "TSF input mode must read ASCII immediately after Left Shift");
  keys.assert_passthrough('A', 0x1e, "Latin A must pass through after lone Left Shift");
  keys.assert_passthrough('1', 0x02, "1 must pass through after lone Left Shift");
  keys.assert_passthrough(VK_CAPITAL, 0x3a, "Caps Lock must pass through in ASCII mode");
  keys.assert_passthrough('1', 0x02, "Caps Lock toggled ASCII mode");
  assert_document(context.Get(), client, committed, false, "ASCII or Caps Lock unexpectedly edited the document");

  keys.tap(VK_SHIFT, 0x36);
  assert_mode(mode.Get(), L"\u4e2d", "TSF input mode must read Mandarin immediately after Right Shift");
  keys.compose();
  assert_preedit(kPreedit, "Lone Right Shift did not restore Mandarin composition");
  list = candidate_list();
  require(list->GetSelection(&selected), "Read the candidate before Shift commit_text");
  committed += candidate_text(list.Get(), selected);
  keys.tap(VK_SHIFT, 0x2a);
  assert_document(context.Get(), client, committed, false, "Shift commit_text must commit the active candidate once");
  keys.assert_passthrough('1', 0x02, "Shift commit_text must still leave the next key in ASCII mode");

  keys.tap(VK_SHIFT, 0x36);
  keys.compose();
  check(observer->element.has_value(), "TSF candidate list must be active before Escape");
  keys.assert_handled(VK_ESCAPE, 0x01, "Escape must cancel Mandarin composition");
  assert_document(context.Get(), client, committed, false, "Escape changed the committed text");
  check(!observer->element, "Candidate UI stayed open after Escape");

  if (!inline_preedit) {
    // IMM32 games and editors may end the composition through CUAS while Rime still composes
    // in the panel. Losing the placeholder must not lose what the user typed.
    keys.compose();
    assert_preedit(kPreedit, "18 did not open the placeholder before the application ended it");
    ComPtr<ITfContextOwnerCompositionServices> owner;
    require(context.As(&owner), "Query TSF composition owner services");
    require(owner->TerminateComposition(nullptr), "End the composition as the application");
    pump_messages();
    assert_document(context.Get(), client, committed, false, "The ended placeholder stayed in the document");
    check(observer->element.has_value(), "Ending the placeholder discarded the Rime composition");
    list = candidate_list();
    require(list->GetSelection(&selected), "Read the candidate after the application ended the placeholder");
    committed += candidate_text(list.Get(), selected);
    keys.assert_handled(VK_SPACE, 0x39, "Space must commit after the application ended the placeholder");
    assert_document(context.Get(), client, committed, false, "The commit after an ended placeholder was lost");

    keys.compose();
    assert_preedit(kPreedit, "18 did not open the placeholder before the caret moved");
    auto move = Make<MoveCaretToStart>(context.Get());
    check(move != nullptr, "Allocate caret move edit session");
    HRESULT moved = E_PENDING;
    require(context->RequestEditSession(client, move.Get(), TF_ES_SYNC | TF_ES_READWRITE, &moved),
            "Request the application caret move");
    require(moved, "Move the caret as the application");
    pump_messages();
    assert_document(context.Get(), client, committed, false, "The placeholder stayed behind after the caret moved");
    check(observer->element.has_value(), "Moving the caret discarded the Rime composition");
    list = candidate_list();
    require(list->GetSelection(&selected), "Read the candidate after the caret moved");
    committed = candidate_text(list.Get(), selected) + committed;
    keys.assert_handled(VK_SPACE, 0x39, "Space must commit after the caret moved");
    assert_document(context.Get(), client, committed, false, "The commit did not land at the moved caret");
    std::cout << "app_ended_placeholder=verified caret_left_placeholder=verified\n";
  }

  std::cout << "preedit=" << (inline_preedit ? "inline" : "external")
            << " long_zhuyin=verified dictionary_and_lua_candidates=verified"
               " enter_commit_once=verified space_commit_once=verified escape_cancel=verified\n";
  std::cout << "left_shift_ascii=verified right_shift_mandarin=verified caps_passthrough_both_modes=verified"
               " shift_caps_did_not_toggle=verified shift_commit_text_once=verified language_bar_mode_text=verified\n";

  // Switching programs can leave the TIP blurred with no refocus notification. A key that reaches
  // the TIP proves it has focus, so it must compose instead of leaking ASCII.
  require(direct->sink->OnSetFocus(FALSE), "Notify Rust TIP of a blur whose refocus never arrives");
  keys.compose();
  keys.assert_handled(VK_ESCAPE, 0x01, "Escape must cancel the composition typed after the missed refocus");
  std::cout << "missed_refocus_recovered=verified\n";

  // Alt+Tab or Win+D out of a fullscreen game can leave stale modifier bits set in the browser
  // thread's GetKeyboardState after the physical keys are up. Mandarin composition must still run.
  {
    BYTE saved_keyboard[256]{};
    check(GetKeyboardState(saved_keyboard) != FALSE, "Save keyboard state before stale-modifier check");
    require(direct->sink->OnSetFocus(FALSE), "Blur before simulated fullscreen return");
    require(direct->sink->OnSetFocus(TRUE), "Refocus on simulated fullscreen return");
    BYTE stale_keyboard[256]{};
    std::memcpy(stale_keyboard, saved_keyboard, sizeof(stale_keyboard));
    stale_keyboard[VK_MENU] = 0x80;
    stale_keyboard[VK_LMENU] = 0x80;
    stale_keyboard[VK_LWIN] = 0x80;
    stale_keyboard[VK_CONTROL] = 0x80;
    stale_keyboard[VK_SHIFT] = 0x80;
    check(SetKeyboardState(stale_keyboard) != FALSE, "Inject stale modifiers into thread keyboard state");
    try {
      keys.compose();
      check(observer->element.has_value(),
            "Stale modifiers after fullscreen switch must not bypass Mandarin");
      auto stale_list = candidate_list();
      check(candidate_count(stale_list.Get()) == 2,
            "Stale modifiers must still produce Mandarin candidates");
      keys.assert_handled(VK_ESCAPE, 0x01, "Escape must cancel composition after stale modifiers");
    } catch (...) {
      SetKeyboardState(saved_keyboard);
      throw;
    }
    check(SetKeyboardState(saved_keyboard) != FALSE, "Restore keyboard state after stale-modifier check");
    std::cout << "stale_fullscreen_modifiers_stripped=verified\n";
  }

  require(direct->sink->OnSetFocus(FALSE), "Notify Rust TIP of document blur");
  require(tip->Deactivate(), "Deactivate Rust TIP");
  require(source->UnadviseSink(ui_cookie), "Unadvise candidate observer");
  require(document->Pop(TF_POPF_ALL), "Pop test TSF document");
  require(manager->Deactivate(), "Deactivate private TSF thread manager");
}

enum class PopupLayoutCase {
  NoLayout,
  ZeroRect,
  ZeroHeightPoint,
  ValidCaret,
};

class PopupTextStore final : public Microsoft::WRL::RuntimeClass<ClassicCom, ITextStoreACP> {
  ComPtr<ITextStoreACPSink> sink_;
  std::wstring text_;
  LONG sel_start_ = 0;
  LONG sel_end_ = 0;
  HWND hwnd_;
  PopupLayoutCase mode_;

 public:
  PopupTextStore(HWND hwnd, PopupLayoutCase mode) : hwnd_(hwnd), mode_(mode) {}

  STDMETHODIMP AdviseSink(REFIID riid, IUnknown* punk, DWORD) override {
    if (riid != IID_ITextStoreACPSink) return E_INVALIDARG;
    return punk->QueryInterface(IID_PPV_ARGS(&sink_));
  }
  STDMETHODIMP UnadviseSink(IUnknown*) override {
    sink_.Reset();
    return S_OK;
  }
  STDMETHODIMP RequestLock(DWORD flags, HRESULT* hr_session) override {
    if (!sink_) return E_UNEXPECTED;
    *hr_session = sink_->OnLockGranted(flags & TS_LF_READWRITE);
    return S_OK;
  }
  STDMETHODIMP GetStatus(TS_STATUS* status) override {
    status->dwDynamicFlags = 0;
    status->dwStaticFlags = 0;
    return S_OK;
  }
  STDMETHODIMP QueryInsert(LONG start, LONG end, ULONG, LONG* res_start, LONG* res_end) override {
    *res_start = start;
    *res_end = end;
    return S_OK;
  }
  STDMETHODIMP GetSelection(ULONG index, ULONG count, TS_SELECTION_ACP* sel, ULONG* fetched) override {
    if (index != TF_DEFAULT_SELECTION && index != 0) return TS_E_NOSELECTION;
    if (count == 0) {
      *fetched = 0;
      return S_OK;
    }
    sel[0].acpStart = sel_start_;
    sel[0].acpEnd = sel_end_;
    sel[0].style.ase = TS_AE_END;
    sel[0].style.fInterimChar = FALSE;
    *fetched = 1;
    return S_OK;
  }
  STDMETHODIMP SetSelection(ULONG count, const TS_SELECTION_ACP* sel) override {
    if (count > 0) {
      sel_start_ = sel[0].acpStart;
      sel_end_ = sel[0].acpEnd;
    }
    return S_OK;
  }
  STDMETHODIMP GetText(LONG start, LONG end, WCHAR* plain, ULONG req, ULONG* plain_ret,
                       TS_RUNINFO* runs, ULONG run_req, ULONG* run_ret, LONG* next) override {
    const LONG len = static_cast<LONG>(text_.size());
    if (end == -1 || end > len) end = len;
    if (start < 0) start = 0;
    if (start > end) start = end;
    ULONG copy = static_cast<ULONG>(end - start);
    if (req > 0 && copy > req) copy = req;
    if (plain && copy > 0) std::memcpy(plain, text_.data() + start, copy * sizeof(WCHAR));
    if (plain_ret) *plain_ret = copy;
    if (runs && run_req > 0) {
      runs[0].uCount = copy;
      runs[0].type = TS_RT_PLAIN;
      if (run_ret) *run_ret = 1;
    } else if (run_ret) {
      *run_ret = 0;
    }
    if (next) *next = start + static_cast<LONG>(copy);
    return S_OK;
  }
  STDMETHODIMP SetText(DWORD, LONG start, LONG end, const WCHAR* pch, ULONG cch, TS_TEXTCHANGE* change) override {
    const LONG len = static_cast<LONG>(text_.size());
    if (start < 0) start = 0;
    if (end > len) end = len;
    text_.replace(static_cast<size_t>(start), static_cast<size_t>(end - start), pch, cch);
    if (change) {
      change->acpStart = start;
      change->acpOldEnd = end;
      change->acpNewEnd = start + static_cast<LONG>(cch);
    }
    return S_OK;
  }
  STDMETHODIMP GetFormattedText(LONG, LONG, IDataObject**) override { return E_NOTIMPL; }
  STDMETHODIMP GetEmbedded(LONG, REFGUID, REFIID, IUnknown**) override { return E_NOTIMPL; }
  STDMETHODIMP QueryInsertEmbedded(const GUID*, const FORMATETC*, BOOL* pf) override {
    *pf = FALSE;
    return S_OK;
  }
  STDMETHODIMP InsertEmbedded(DWORD, LONG, LONG, IDataObject*, TS_TEXTCHANGE*) override { return E_NOTIMPL; }
  STDMETHODIMP RequestSupportedAttrs(DWORD, ULONG, const TS_ATTRID*) override { return S_OK; }
  STDMETHODIMP RequestAttrsAtPosition(LONG, ULONG, const TS_ATTRID*, DWORD) override { return S_OK; }
  STDMETHODIMP RequestAttrsTransitioningAtPosition(LONG, ULONG, const TS_ATTRID*, DWORD) override { return S_OK; }
  STDMETHODIMP FindNextAttrTransition(LONG, LONG, ULONG, const TS_ATTRID*, DWORD, LONG* next, BOOL* found,
                                      LONG* opt) override {
    *next = 0;
    *found = FALSE;
    *opt = 0;
    return S_OK;
  }
  STDMETHODIMP RetrieveRequestedAttrs(ULONG, TS_ATTRVAL*, ULONG* fetched) override {
    *fetched = 0;
    return S_OK;
  }
  STDMETHODIMP GetEndACP(LONG* acp) override {
    *acp = static_cast<LONG>(text_.size());
    return S_OK;
  }
  STDMETHODIMP GetActiveView(TsViewCookie* vc) override {
    *vc = 1;
    return S_OK;
  }
  STDMETHODIMP GetACPFromPoint(TsViewCookie, const POINT*, DWORD, LONG*) override { return E_NOTIMPL; }
  STDMETHODIMP GetTextExt(TsViewCookie, LONG, LONG, RECT* prc, BOOL* clipped) override {
    *clipped = FALSE;
    switch (mode_) {
      case PopupLayoutCase::NoLayout:
        return TS_E_NOLAYOUT;
      case PopupLayoutCase::ZeroRect:
        *prc = {0, 0, 0, 0};
        return S_OK;
      case PopupLayoutCase::ZeroHeightPoint:
        *prc = {400, 500, 400, 500};
        return S_OK;
      case PopupLayoutCase::ValidCaret:
        *prc = {400, 500, 402, 524};
        return S_OK;
    }
    return E_FAIL;
  }
  STDMETHODIMP GetScreenExt(TsViewCookie, RECT* prc) override {
    return (hwnd_ && GetWindowRect(hwnd_, prc)) ? S_OK : E_FAIL;
  }
  STDMETHODIMP GetWnd(TsViewCookie, HWND* phwnd) override {
    *phwnd = hwnd_;
    return S_OK;
  }
  STDMETHODIMP InsertTextAtSelection(DWORD flags, const WCHAR* pch, ULONG cch, LONG* start, LONG* end,
                                     TS_TEXTCHANGE* change) override {
    if (flags & TF_IAS_QUERYONLY) {
      if (start) *start = sel_start_;
      if (end) *end = sel_end_;
      return S_OK;
    }
    const LONG s = sel_start_;
    const LONG e = sel_end_;
    text_.replace(static_cast<size_t>(s), static_cast<size_t>(e - s), pch ? pch : L"", cch);
    sel_start_ = s;
    sel_end_ = s + static_cast<LONG>(cch);
    if (start) *start = sel_start_;
    if (end) *end = sel_end_;
    if (change) {
      change->acpStart = s;
      change->acpOldEnd = e;
      change->acpNewEnd = sel_end_;
    }
    return S_OK;
  }
  STDMETHODIMP InsertEmbeddedAtSelection(DWORD, IDataObject*, LONG*, LONG*, TS_TEXTCHANGE*) override {
    return E_NOTIMPL;
  }
};

HWND find_candidate_popup() {
  HWND found = nullptr;
  EnumThreadWindows(
      GetCurrentThreadId(),
      [](HWND hwnd, LPARAM lparam) -> BOOL {
        wchar_t title[128]{};
        GetWindowTextW(hwnd, title, static_cast<int>(std::size(title)));
        if (std::wstring_view(title) == L"Weasel Rust Candidates") {
          *reinterpret_cast<HWND*>(lparam) = hwnd;
          return FALSE;
        }
        return TRUE;
      },
      reinterpret_cast<LPARAM>(&found));
  return found;
}

bool is_window_above(HWND upper, HWND lower) {
  for (HWND current = GetWindow(upper, GW_HWNDNEXT); current != nullptr; current = GetWindow(current, GW_HWNDNEXT)) {
    if (current == lower) return true;
  }
  return false;
}

void verify_popup_visibility(IClassFactory* factory) {
  WNDCLASSW wc{};
  wc.lpfnWndProc = DefWindowProcW;
  wc.hInstance = GetModuleHandleW(nullptr);
  wc.lpszClassName = L"WeaselVerifyFullscreenHost";
  RegisterClassW(&wc);
  MONITORINFO mi{sizeof(mi)};
  check(GetMonitorInfoW(MonitorFromPoint({0, 0}, MONITOR_DEFAULTTOPRIMARY), &mi) != FALSE,
        "Read primary monitor info for popup check");
  HWND game = CreateWindowExW(
      WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
      wc.lpszClassName, L"BorderlessFullscreenHost", WS_POPUP | WS_VISIBLE,
      mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right - mi.rcMonitor.left,
      mi.rcMonitor.bottom - mi.rcMonitor.top, nullptr, nullptr, wc.hInstance, nullptr);
  check(game != nullptr, "Create borderless fullscreen host window");
  SetLayeredWindowAttributes(game, 0, 0, LWA_ALPHA);

  const PopupLayoutCase cases[] = {
      PopupLayoutCase::NoLayout,
      PopupLayoutCase::ZeroRect,
      PopupLayoutCase::ZeroHeightPoint,
      PopupLayoutCase::ValidCaret,
  };
  for (const PopupLayoutCase mode : cases) {
    ComPtr<ITfTextInputProcessorEx> tip;
    require(factory->CreateInstance(nullptr, IID_PPV_ARGS(&tip)), "Create Rust TIP for popup check");
    ComPtr<ITfThreadMgrEx> manager;
    require(CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&manager)),
            "Create TSF thread manager for popup check");
    constexpr DWORD flags = TF_TMAE_NOACTIVATETIP | TF_TMAE_NOACTIVATEKEYBOARDLAYOUT;
    TfClientId client = 0;
    require(manager->ActivateEx(&client, flags), "Activate TSF thread manager for popup check");
    ComPtr<ITfDocumentMgr> document;
    require(manager->CreateDocumentMgr(&document), "Create TSF document manager for popup check");
    auto store = Make<PopupTextStore>(game, mode);
    ComPtr<ITfContext> context;
    TfEditCookie cookie = 0;
    require(document->CreateContext(client, 0, static_cast<ITextStoreACP*>(store.Get()), &context, &cookie),
            "Create TSF context for popup check");
    require(document->Push(context.Get()), "Push TSF context for popup check");
    require(manager->SetFocus(document.Get()), "Focus TSF document for popup check");

    ComPtr<ITfClientId> clients;
    require(manager.As(&clients), "Query ITfClientId for popup check");
    TfClientId tip_id = 0;
    require(clients->GetClientId(kTipClsid, &tip_id), "Get TIP client ID for popup check");
    auto* direct = new DirectThreadMgr(manager.Get());
    ComPtr<ITfThreadMgr> bridge;
    bridge.Attach(direct);
    require(tip->ActivateEx(bridge.Get(), tip_id, flags), "Activate Rust TIP for popup check");
    require(direct->sink->OnSetFocus(TRUE), "Focus Rust TIP for popup check");
    const Keys keys{direct->sink.Get(), context.Get()};
    keys.compose();

    HWND popup = find_candidate_popup();
    check(popup != nullptr && IsWindowVisible(popup),
          "Candidate popup must appear even without valid GetTextExt caret height");
    check(GetWindow(popup, GW_OWNER) == game, "Candidate popup must be owned by the active host window");
    SetWindowPos(game, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    pump_messages();
    check(is_window_above(popup, game),
          "Candidate popup must stay above a topmost borderless fullscreen host");

    keys.assert_handled(VK_ESCAPE, 0x01, "Escape must dismiss the candidate popup");
    require(direct->sink->OnSetFocus(FALSE), "Blur Rust TIP after popup check");
    require(tip->Deactivate(), "Deactivate Rust TIP after popup check");
    require(document->Pop(TF_POPF_ALL), "Pop TSF context after popup check");
    require(manager->Deactivate(), "Deactivate TSF thread manager after popup check");
  }

  DestroyWindow(game);
  UnregisterClassW(wc.lpszClassName, wc.hInstance);
  std::cout << "popup_fallback_and_topmost=verified\n";
}

void verify_ime(const std::filesystem::path& path, bool inline_preedit) {
  check(path.is_absolute(), "Pass an absolute Rust TIP DLL path");
  const HMODULE module = LoadLibraryExW(path.c_str(), nullptr,
      LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (!module) throw std::system_error(GetLastError(), std::system_category(), "Load exact Rust TIP DLL");
  using ClassObject = HRESULT(STDAPICALLTYPE*)(REFCLSID, REFIID, void**);
  using CanUnload = HRESULT(STDAPICALLTYPE*)();
  const auto get_factory = reinterpret_cast<ClassObject>(GetProcAddress(module, "DllGetClassObject"));
  const auto can_unload = reinterpret_cast<CanUnload>(GetProcAddress(module, "DllCanUnloadNow"));
  check(get_factory != nullptr && can_unload != nullptr, "Find the Rust TIP COM exports");
  check(can_unload() == S_OK, "An unused Rust TIP must be unloadable");
  ComPtr<IClassFactory> factory;
  require(get_factory(kTipClsid, IID_PPV_ARGS(&factory)), "Get Rust TIP class factory");
  check(can_unload() == S_FALSE, "Holding the Rust TIP factory must block unload");
  verify_document(factory.Get(), inline_preedit);
  verify_popup_visibility(factory.Get());
  factory.Reset();

  const auto deadline = GetTickCount64() + 2000;
  auto status = can_unload();
  while (status == S_FALSE && GetTickCount64() < deadline) {
    Sleep(10);
    pump_messages();
    status = can_unload();
  }
  check(status == S_OK, "The deactivated Rust TIP must become unloadable");
  check(FreeLibrary(module) != FALSE, "Unload the test's Rust TIP DLL");
  std::cout << "com_unload_lifecycle=verified\n";
}
}

int wmain(int argc, wchar_t** argv) {
  SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
  if (argc != 4 && argc != 5) {
    std::cerr << "Usage: weasel_rust_native_ime_host <absolute TIP DLL path> <owned server PID> <inline|external> [single-CPU affinity mask]\n";
    return 2;
  }
  if (FAILED(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED))) return 1;
  int result = 1;
  try {
    const std::wstring_view preedit = argv[3];
    check(preedit == L"inline" || preedit == L"external", "Expected preedit must be inline or external");
    verify_server(std::stoul(argv[2]));
    std::latch running(1);
    std::jthread spinner;
    if (argc == 5) {
      const auto mask = static_cast<DWORD_PTR>(std::stoull(argv[4]));
      if (!SetProcessAffinityMask(GetCurrentProcess(), mask)) {
        throw std::system_error(GetLastError(), std::system_category(), "Pin the TSF test host");
      }
      spinner = std::jthread([&running](std::stop_token stop) {
        running.count_down();
        while (!stop.stop_requested()) YieldProcessor();
      });
      running.wait();
      std::cout << "contention_affinity_mask=0x" << std::hex << mask << '\n';
    }
    verify_ime(argv[1], preedit == L"inline");
    result = 0;
  } catch (const std::exception& error) {
    std::cerr << error.what() << '\n';
  }
  CoUninitialize();
  return result;
}
