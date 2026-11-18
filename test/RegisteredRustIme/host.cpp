#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>
#include <wrl/implements.h>

#include <charconv>
#include <iostream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <system_error>

#ifndef _M_X64
#error Build this probe with the x64 MSVC tools.
#endif

namespace {
using Microsoft::WRL::ComPtr;
using ClassicCom = Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>;

constexpr CLSID kTip{0x60d6a742, 0xde98, 0x458d, {0x97, 0x9a, 0xdc, 0xef, 0xf2, 0x20, 0x7b, 0x8d}};
constexpr GUID kProfile{0x588ffc69, 0x1e4c, 0x4e11, {0x91, 0x42, 0x82, 0xc6, 0x59, 0x4d, 0x10, 0x51}};
constexpr GUID kInputModeItem{0x2c77a81e, 0x41cc, 0x4178, {0xa3, 0xa7, 0x5f, 0x8a, 0x98, 0x75, 0x68, 0xe6}};
constexpr LANGID kLanguage = 0x0404;
constexpr wchar_t kPreedit[] = L"\u3105\u311a";

void check(bool ok, const char* operation) {
  if (!ok) throw std::runtime_error(operation);
}

void require(HRESULT result, const char* operation) {
  if (result == S_OK) return;
  std::cerr << operation << " returned 0x" << std::hex << result << '\n';
  throw std::runtime_error(operation);
}

bool is_rust_keyboard(const TF_INPUTPROCESSORPROFILE& profile) {
  return profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && profile.langid == kLanguage &&
         profile.clsid == kTip && profile.guidProfile == kProfile && profile.catid == GUID_TFCAT_TIP_KEYBOARD;
}

void require_rust_route(ITfInputProcessorProfileMgr* profiles, ITfKeystrokeMgr* keys) {
  TF_INPUTPROCESSORPROFILE profile{};
  require(profiles->GetActiveProfile(GUID_TFCAT_TIP_KEYBOARD, &profile), "Get active keyboard profile");
  check(is_rust_keyboard(profile), "The Rust keyboard profile is not active in this process");
  CLSID foreground{};
  require(keys->GetForeground(&foreground), "Get foreground TSF key sink");
  check(foreground == kTip, "The foreground TSF key sink does not belong to the Rust service");
}

void verify_server(DWORD expected_pid) {
  wchar_t user[257]{};
  DWORD units = static_cast<DWORD>(std::size(user));
  DWORD session = 0;
  if (!GetUserNameW(user, &units) || !ProcessIdToSessionId(GetCurrentProcessId(), &session)) {
    throw std::system_error(GetLastError(), std::system_category(), "Identify the Windows logon");
  }
  const auto name = L"\\\\.\\pipe\\WeaselRust.v1." + std::to_wstring(session) + L"." + user;
  const HANDLE pipe = CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
  if (pipe == INVALID_HANDLE_VALUE) {
    throw std::system_error(GetLastError(), std::system_category(), "Open the Rust pipe in this logon");
  }
  ULONG pid = 0;
  const BOOL found = GetNamedPipeServerProcessId(pipe, &pid);
  const DWORD error = found ? ERROR_SUCCESS : GetLastError();
  CloseHandle(pipe);
  if (!found) throw std::system_error(error, std::system_category(), "Identify the Rust pipe owner");
  check(pid == expected_pid, "The Rust pipe does not belong to the supplied test server PID");
}

void pump_messages() {
  MSG message{};
  while (PeekMessageW(&message, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&message);
}

bool tap(ITfKeystrokeMgr* keys, WPARAM vk, UINT scan) {
  const LPARAM down = static_cast<LPARAM>((scan << 16) | 1);
  const LPARAM up = down | static_cast<LPARAM>(0xc0000000u);
  BOOL tested = FALSE;
  BOOL eaten = FALSE;
  require(keys->TestKeyDown(vk, down, &tested), "TestKeyDown through Windows TSF");
  if (tested) require(keys->KeyDown(vk, down, &eaten), "KeyDown through Windows TSF");
  BOOL tested_up = FALSE;
  require(keys->TestKeyUp(vk, up, &tested_up), "TestKeyUp through Windows TSF");
  if (tested_up) require(keys->KeyUp(vk, up, &tested_up), "KeyUp through Windows TSF");
  pump_messages();
  return eaten != FALSE;
}

class ReadDocument final : public Microsoft::WRL::RuntimeClass<ClassicCom, ITfEditSession> {
 public:
  explicit ReadDocument(ITfContext* context) : context_(context) {}

  std::wstring text;
  bool composing = false;

  STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
    ComPtr<ITfRange> range;
    HRESULT hr = context_->GetStart(cookie, &range);
    if (FAILED(hr)) return hr;
    ComPtr<ITfRange> end;
    hr = context_->GetEnd(cookie, &end);
    if (FAILED(hr)) return hr;
    hr = range->ShiftEndToRange(cookie, end.Get(), TF_ANCHOR_END);
    if (FAILED(hr)) return hr;
    wchar_t buffer[32]{};
    ULONG length = 0;
    hr = range->GetText(cookie, 0, buffer, static_cast<ULONG>(std::size(buffer)), &length);
    if (FAILED(hr)) return hr;
    text.assign(buffer, length);

    ComPtr<ITfContextComposition> composition;
    hr = context_.As(&composition);
    if (FAILED(hr)) return hr;
    ComPtr<IEnumITfCompositionView> enumerator;
    hr = composition->EnumCompositions(&enumerator);
    if (FAILED(hr)) return hr;
    ComPtr<ITfCompositionView> view;
    ULONG count = 0;
    hr = enumerator->Next(1, &view, &count);
    if (FAILED(hr)) return hr;
    composing = count == 1;
    return S_OK;
  }

 private:
  ComPtr<ITfContext> context_;
};

void assert_document(ITfContext* context, TfClientId client, std::wstring_view text, bool composing) {
  auto read = Microsoft::WRL::Make<ReadDocument>(context);
  check(read != nullptr, "Allocate read edit session");
  HRESULT result = E_PENDING;
  require(context->RequestEditSession(client, read.Get(), TF_ES_SYNC | TF_ES_READ, &result), "Request a TSF read edit session");
  require(result, "Read the text and composition from TSF");
  if (read->text == text && read->composing == composing) return;
  std::cerr << "Composing: " << std::boolalpha << read->composing << "; document UTF-16:";
  for (const wchar_t unit : read->text) std::cerr << ' ' << std::hex << static_cast<unsigned>(unit);
  std::cerr << '\n';
  throw std::runtime_error("TSF document does not match the expected text and composition");
}

void assert_mode(ITfLangBarItemButton* button, wchar_t expected) {
  BSTR text = nullptr;
  require(button->GetText(&text), "Read the Rust input mode through TSF");
  const bool matches = SysStringLen(text) == 1 && text[0] == expected;
  SysFreeString(text);
  check(matches, expected == L'\u4e2d' ? "Rust mode was not Mandarin" : "Rust mode was not ASCII");
}

void verify_keys(ITfInputProcessorProfileMgr* profiles, ITfContext* context, TfClientId client,
                 ITfKeystrokeMgr* keys, ITfLangBarItemButton* mode) {
  const auto compose = [&] {
    check(tap(keys, '1', 0x02), "The registered Rust key sink did not handle 1");
    check(tap(keys, '8', 0x09), "The registered Rust key sink did not handle 8");
    assert_document(context, client, kPreedit, true);
    assert_mode(mode, L'\u4e2d');
  };
  compose();
  check(tap(keys, VK_ESCAPE, 0x01), "The registered Rust key sink did not cancel composition");
  assert_document(context, client, L"", false);
  tap(keys, VK_SHIFT, 0x2a);
  require_rust_route(profiles, keys);
  assert_mode(mode, L'\u82f1');
  check(!tap(keys, '1', 0x02), "The Rust key sink swallowed 1 in ASCII mode");
  assert_document(context, client, L"", false);
  tap(keys, VK_SHIFT, 0x2a);
  require_rust_route(profiles, keys);
  compose();
}

void run_probe(ITfInputProcessorProfileMgr* profiles, DWORD server_pid) {
  ComPtr<ITfInputProcessorProfiles> language_profiles;
  require(profiles->QueryInterface(IID_PPV_ARGS(&language_profiles)), "Query TSF language profiles");
  LANGID current = 0;
  require(language_profiles->GetCurrentLanguage(&current), "Get current input language");
  check(current == kLanguage, "This process does not use Traditional Chinese (Taiwan); no activation attempted");
  verify_server(server_pid);

  ComPtr<ITfThreadMgrEx> manager;
  require(CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&manager)),
          "Create Windows TSF thread manager");
  TfClientId client = TF_CLIENTID_NULL;
  constexpr DWORD flags = TF_TMAE_NOACTIVATETIP | TF_TMAE_NOACTIVATEKEYBOARDLAYOUT | TF_TMAE_UIELEMENTENABLEDONLY;
  require(manager->ActivateEx(&client, flags), "Activate the probe thread without the default TIP");
  struct ThreadActivation {
    ITfThreadMgrEx* manager;
    ~ThreadActivation() { manager->Deactivate(); }
  } thread_activation{manager.Get()};

  require(profiles->ActivateProfile(TF_PROFILETYPE_INPUTPROCESSOR, kLanguage, kTip, kProfile,
                                    nullptr, TF_IPPMF_FORPROCESS), "Activate the Rust keyboard for this process");

  ComPtr<ITfDocumentMgr> document;
  require(manager->CreateDocumentMgr(&document), "Create the test TSF document manager");
  ComPtr<ITfContext> context;
  TfEditCookie cookie = 0;
  require(document->CreateContext(client, 0, nullptr, &context, &cookie), "Create a private TSF context");
  require(document->Push(context.Get()), "Push the test context");
  require(manager->SetFocus(document.Get()), "Focus the test document inside TSF");
  pump_messages();

  ComPtr<ITfKeystrokeMgr> keys;
  require(manager.As(&keys), "Query the real TSF keystroke manager");
  require_rust_route(profiles, keys.Get());
  std::cout << "registered_rust_key_sink=verified\n";

  ComPtr<ITfLangBarItemMgr> bar;
  require(manager.As(&bar), "Query the real TSF language bar manager");
  ComPtr<ITfLangBarItem> item;
  require(bar->GetItem(kInputModeItem, &item), "Get the Rust mode item from TSF");
  TF_LANGBARITEMINFO info{};
  require(item->GetInfo(&info), "Read the owner of the Rust mode item");
  check(info.clsidService == kTip, "The mode item belongs to a different service");
  ComPtr<ITfLangBarItemButton> mode;
  require(item.As(&mode), "Query the Rust mode button");

  verify_keys(profiles, context.Get(), client, keys.Get(), mode.Get());
  require(document->Pop(TF_POPF_ALL), "Pop the test context");
  std::cout << "zhuyin_preedit=verified ascii_passthrough=verified left_shift_roundtrip=verified same_profile=verified\n";
}
}  // namespace

int main(int argc, char* argv[]) {
  try {
    check(argc == 2, "Usage: weasel-registered-rust-ime.exe --inspect | <isolated-server-pid>");
    const std::string_view arg(argv[1]);
    DWORD pid = 0;
    const bool inspect = arg == "--inspect";
    if (!inspect) {
      const auto parsed = std::from_chars(arg.data(), arg.data() + arg.size(), pid);
      check(parsed.ec == std::errc{} && parsed.ptr == arg.data() + arg.size() && pid != 0,
            "Expected the isolated server's numeric PID");
    }

    const HRESULT apartment = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    if (FAILED(apartment)) require(apartment, "Initialize COM");
    struct Apartment {
      ~Apartment() { CoUninitialize(); }
    } com;
    ComPtr<ITfInputProcessorProfileMgr> profiles;
    require(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                             IID_PPV_ARGS(&profiles)), "Open Windows TSF profile catalog");
    TF_INPUTPROCESSORPROFILE installed{};
    require(profiles->GetProfile(TF_PROFILETYPE_INPUTPROCESSOR, kLanguage, kTip, kProfile, nullptr, &installed),
            "Find registered Rust keyboard in the TSF profile catalog");
    check(is_rust_keyboard(installed), "The catalog entry does not match the Rust keyboard");
    const bool enabled = (installed.dwFlags & TF_IPP_FLAG_ENABLED) != 0;
    std::cout << "registered_rust_keyboard=verified enabled=" << std::boolalpha << enabled << '\n';
    if (!inspect) {
      check(enabled, "The Rust keyboard is registered but disabled for this user; no activation attempted");
      run_probe(profiles.Get(), pid);
    }
    return 0;
  } catch (const std::exception& error) {
    std::cerr << error.what() << '\n';
    return 1;
  }
}
