#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>
#include <wrl/implements.h>

#include <array>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <thread>

#include "WeaselLabIdentity.h"

namespace {
using Microsoft::WRL::ComPtr;

constexpr GUID kClsid = WEASEL_LAB_CLSID_INIT;
constexpr DWORD kEcho = WM_APP + 1;
constexpr DWORD kStartSession = WM_APP + 2;
constexpr DWORD kEndSession = WM_APP + 3;
constexpr DWORD kKey = WM_APP + 4;
constexpr DWORD kFocusIn = WM_APP + 6;
constexpr DWORD kSession = 0x5a;
constexpr DWORD kHoldMs = 750;
constexpr DWORD kIbusReturn = 0xff0d;
constexpr wchar_t kCommitText[] = L"\u4e2d\u6587";
constexpr wchar_t kCommitResponse[] = L"action=commit\ncommit=\u4e2d\u6587\n.\n";

enum class Gate { Factory, StartSession, FocusIn, Key };

void require(HRESULT result, const char* operation) {
  if (FAILED(result)) {
    std::cerr << operation << " HRESULT=0x" << std::hex << result << '\n';
    throw std::runtime_error(operation);
  }
}

struct Handle {
  HANDLE value;
  explicit Handle(HANDLE handle) : value(handle) {
    if (!value || value == INVALID_HANDLE_VALUE) {
      throw std::system_error(GetLastError(), std::system_category());
    }
  }
  ~Handle() { CloseHandle(value); }
  Handle(const Handle&) = delete;
  Handle& operator=(const Handle&) = delete;
  operator HANDLE() const { return value; }
};

// An unregistered service ID is rejected by the real AdviseKeyEventSink. Use
// explicit calls to the DLL's sink and leave the document and other TSF access
// with the real Windows manager.
class DirectThreadMgr final : public ITfThreadMgr, public ITfKeystrokeMgr {
  ComPtr<ITfThreadMgr> manager_;
  ULONG refs_ = 1;

 public:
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
  STDMETHODIMP AdviseKeyEventSink(TfClientId, ITfKeyEventSink*, BOOL) override { return S_OK; }
  STDMETHODIMP UnadviseKeyEventSink(TfClientId) override { return S_OK; }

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
  NOT_USED(GetGlobalCompartment, ITfCompartmentMgr**)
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

class ReadDocument final : public Microsoft::WRL::RuntimeClass<
    Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>, ITfEditSession> {
  ComPtr<ITfContext> context_;

 public:
  wchar_t text[8]{};
  ULONG length = 0;
  explicit ReadDocument(ITfContext* context) : context_(context) {}

  STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
    ComPtr<ITfRange> range;
    HRESULT result = context_->GetStart(cookie, &range);
    if (FAILED(result)) return result;
    LONG shifted = 0;
    result = range->ShiftEnd(cookie, static_cast<LONG>(std::size(text)), &shifted, nullptr);
    if (FAILED(result)) return result;
    return range->GetText(cookie, 0, text, static_cast<ULONG>(std::size(text)), &length);
  }
};

std::wstring sandbox_pipe() {
  wchar_t user[256]{};
  DWORD size = static_cast<DWORD>(std::size(user));
  if (!GetUserNameW(user, &size) || _wcsicmp(user, L"CodexSandboxOffline") != 0) {
    throw std::runtime_error("Pipe tests require the isolated CodexSandboxOffline account");
  }
  return L"\\\\.\\pipe\\" + std::wstring(user) + L"\\WeaselLabNamedPipe";
}

struct Peer {
  Handle pipe;
  Handle stop{CreateEventW(nullptr, TRUE, FALSE, nullptr)};
  Handle callback_returned{CreateEventW(nullptr, TRUE, FALSE, nullptr)};
  Handle reply_sent{CreateEventW(nullptr, TRUE, FALSE, nullptr)};
  Handle session_ready{CreateEventW(nullptr, TRUE, FALSE, nullptr)};
  bool start_seen = false;
  bool focus_seen = false;
  bool key_seen = false;
  bool returned_during_hold = false;
  std::string error;
  std::thread worker;

  explicit Peer(Gate gate)
      : pipe(CreateNamedPipeW(
            sandbox_pipe().c_str(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, 65536, 65536, 0, nullptr)),
        worker([this, gate] {
          try {
            serve(gate);
          } catch (const std::exception& e) {
            error = e.what();
            SetEvent(reply_sent);
            SetEvent(session_ready);
          }
        }) {}

  ~Peer() { finish(); }

  void finish() {
    if (worker.joinable()) {
      SetEvent(stop);
      worker.join();
    }
  }

  bool finish_io(OVERLAPPED& operation, DWORD& bytes) const {
    const HANDLE events[]{stop, operation.hEvent};
    if (WaitForMultipleObjects(2, events, FALSE, INFINITE) != WAIT_OBJECT_0 + 1) {
      CancelIoEx(pipe, &operation);
      GetOverlappedResult(pipe, &operation, &bytes, TRUE);
      return false;
    }
    if (GetOverlappedResult(pipe, &operation, &bytes, FALSE)) return true;
    const DWORD failure = GetLastError();
    if (failure == ERROR_BROKEN_PIPE || failure == ERROR_NO_DATA) return false;
    throw std::system_error(failure, std::system_category());
  }

  void serve(Gate gate) {
    Handle ready(CreateEventW(nullptr, TRUE, FALSE, nullptr));
    OVERLAPPED operation{};
    operation.hEvent = ready;
    DWORD bytes = 0;
    if (!ConnectNamedPipe(pipe, &operation)) {
      const DWORD failure = GetLastError();
      if (failure == ERROR_IO_PENDING) {
        if (!finish_io(operation, bytes)) return;
      } else if (failure != ERROR_PIPE_CONNECTED) {
        throw std::system_error(failure, std::system_category());
      }
    }
    ULONG client_pid = 0;
    if (!GetNamedPipeClientProcessId(pipe, &client_pid) || client_pid != GetCurrentProcessId()) {
      throw std::runtime_error("Synthetic peer refused a connection from a different process");
    }

    std::array<DWORD, 65536 / sizeof(DWORD)> frame{};
    for (;;) {
      ResetEvent(ready);
      bytes = 0;
      if (!ReadFile(pipe, frame.data(), sizeof(frame), &bytes, &operation)) {
        const DWORD failure = GetLastError();
        if (failure == ERROR_BROKEN_PIPE || failure == ERROR_NO_DATA) return;
        if (failure != ERROR_IO_PENDING) throw std::system_error(failure, std::system_category());
        if (!finish_io(operation, bytes)) return;
      }
      if (bytes < 3 * sizeof(DWORD)) throw std::runtime_error("Short request header");
      const DWORD command = frame[0];
      DWORD reply = 0;
      const bool key = gate == Gate::Key && command == kKey;
      if (command == kStartSession) {
        const size_t metadata_bytes = bytes - 3 * sizeof(DWORD);
        if (start_seen || metadata_bytes % sizeof(wchar_t) != 0) {
          throw std::runtime_error("Invalid StartSession frame");
        }
        std::wstring metadata(metadata_bytes / sizeof(wchar_t), L'\0');
        std::memcpy(metadata.data(), frame.data() + 3, metadata_bytes);
        const auto end = metadata.find(L'\0');
        const std::wstring_view text(metadata.data(), end == std::wstring::npos ? metadata.size() : end);
        if (end == std::wstring::npos || text != L"action=session\nsession.client_app=weasel_rust_tsf_host.exe\nsession.client_type=tsf\n.\n") {
          throw std::runtime_error("Invalid test session metadata");
        }
        start_seen = true;
        reply = kSession;
      } else {
        if (!start_seen || bytes != 3 * sizeof(DWORD) || frame[2] != kSession) {
          throw std::runtime_error("Unexpected session request");
        }
        switch (command) {
          case kEcho: reply = kSession; break;
          case kFocusIn: focus_seen = true; break;
          case kKey:
            if (!key || key_seen || frame[1] != kIbusReturn) throw std::runtime_error("Unexpected test key");
            key_seen = true;
            reply = 1;
            break;
          case kEndSession: break;
          default: throw std::runtime_error("Unexpected command on synthetic pipe");
        }
      }

      const bool gated = (gate == Gate::StartSession && command == kStartSession) ||
                         (gate == Gate::FocusIn && command == kFocusIn);
      if (gated) {
        const HANDLE events[]{stop, callback_returned};
        const DWORD waited = WaitForMultipleObjects(2, events, FALSE, kHoldMs);
        if (waited == WAIT_OBJECT_0) return;
        returned_during_hold = waited == WAIT_OBJECT_0 + 1;
      }

      ResetEvent(ready);
      std::array<unsigned char, sizeof(DWORD) + sizeof(kCommitResponse)> response{};
      DWORD response_bytes = sizeof(reply);
      std::memcpy(response.data(), &reply, sizeof(reply));
      if (key) {
        std::memcpy(response.data() + sizeof(reply), kCommitResponse, sizeof(kCommitResponse));
        response_bytes += sizeof(kCommitResponse);
      }
      if (!WriteFile(pipe, response.data(), response_bytes, &bytes, &operation)) {
        if (GetLastError() != ERROR_IO_PENDING) throw std::system_error(GetLastError(), std::system_category());
        if (!finish_io(operation, bytes)) return;
      }
      if (bytes != response_bytes) throw std::runtime_error("Short synthetic reply");
      if (command == kStartSession) SetEvent(session_ready);
      if (gated || key) SetEvent(reply_sent);
      if (command == kEndSession) return;
    }
  }
};

int run(const std::filesystem::path& path, Gate gate) {
  if (!path.is_absolute()) throw std::runtime_error("Pass an absolute DLL path");
  const HMODULE module = LoadLibraryExW(path.c_str(), nullptr,
      LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (!module) throw std::system_error(GetLastError(), std::system_category(), "LoadLibraryExW");
  // The baseline installs an exception handler from inside the DLL. Keep this
  // module loaded until the dedicated host process exits.
  using ClassObject = HRESULT(STDAPICALLTYPE*)(REFCLSID, REFIID, void**);
  const auto get_factory = reinterpret_cast<ClassObject>(GetProcAddress(module, "DllGetClassObject"));
  if (!get_factory) throw std::runtime_error("Missing DllGetClassObject");

  ComPtr<IClassFactory> factory;
  require(get_factory(kClsid, IID_PPV_ARGS(&factory)), "DllGetClassObject");
  ComPtr<ITfTextInputProcessorEx> processor;
  require(factory->CreateInstance(nullptr, IID_PPV_ARGS(&processor)), "IClassFactory::CreateInstance");
  ComPtr<ITfKeyEventSink> key_sink;
  require(processor.As(&key_sink), "QueryInterface(ITfKeyEventSink)");
  std::cout << "factory=ok\n" << std::flush;
  if (gate == Gate::Factory) return 0;

  Peer peer(gate);
  ComPtr<ITfThreadMgrEx> manager;
  require(CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER,
                          IID_PPV_ARGS(&manager)), "CoCreateInstance(CLSID_TF_ThreadMgr)");
  constexpr DWORD flags = TF_TMAE_NOACTIVATETIP | TF_TMAE_NOACTIVATEKEYBOARDLAYOUT;
  TfClientId client_id = 0;
  require(manager->ActivateEx(&client_id, flags), "ITfThreadMgrEx::ActivateEx");
  ComPtr<ITfDocumentMgr> document;
  require(manager->CreateDocumentMgr(&document), "ITfThreadMgr::CreateDocumentMgr");
  ComPtr<ITfContext> context;
  TfEditCookie context_id = 0;
  require(document->CreateContext(client_id, 0, nullptr, &context, &context_id), "ITfDocumentMgr::CreateContext");
  require(document->Push(context.Get()), "ITfDocumentMgr::Push");
  require(manager->SetFocus(document.Get()), "ITfThreadMgr::SetFocus");

  ComPtr<ITfClientId> clients;
  require(manager.As(&clients), "QueryInterface(ITfClientId)");
  TfClientId processor_id = 0;
  require(clients->GetClientId(kClsid, &processor_id), "ITfClientId::GetClientId");
  ComPtr<ITfThreadMgr> direct;
  direct.Attach(new DirectThreadMgr(manager.Get()));
  require(processor->ActivateEx(direct.Get(), processor_id, flags), "ITfTextInputProcessorEx::ActivateEx");
  if (gate == Gate::FocusIn) require(key_sink->OnSetFocus(TRUE), "ITfKeyEventSink::OnSetFocus");
  BOOL key_eaten = FALSE;
  ComPtr<ReadDocument> read;
  HRESULT document_request = E_PENDING;
  HRESULT document_read = E_PENDING;
  if (gate == Gate::Key) {
    if (WaitForSingleObject(peer.session_ready, 5000) != WAIT_OBJECT_0) {
      throw std::runtime_error("No initial session reply before the key probe");
    }
    require(key_sink->OnKeyDown(context.Get(), VK_RETURN, 0x001c0001, &key_eaten), "ITfKeyEventSink::OnKeyDown");
    MSG msg{};
    while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
    read = Microsoft::WRL::Make<ReadDocument>(context.Get());
    document_request = context->RequestEditSession(client_id, read.Get(), TF_ES_SYNC | TF_ES_READ, &document_read);
  }
  SetEvent(peer.callback_returned);
  const bool observed = WaitForSingleObject(peer.reply_sent, 5000) == WAIT_OBJECT_0;
  require(processor->Deactivate(), "ITfTextInputProcessor::Deactivate");
  require(document->Pop(TF_POPF_ALL), "ITfDocumentMgr::Pop");
  require(manager->Deactivate(), "ITfThreadMgr::Deactivate");
  peer.finish();

  if (!peer.error.empty()) throw std::runtime_error(peer.error);
  const bool expected_request = gate == Gate::StartSession ? peer.start_seen :
                                gate == Gate::Key ? peer.key_seen : peer.focus_seen;
  if (!observed || !expected_request) throw std::runtime_error("Callback ran but the gated pipe reply was not observed");
  if (gate == Gate::Key) {
    if (!key_eaten) throw std::runtime_error("The exact test key was not consumed");
    require(document_request, "ITfContext::RequestEditSession for document read");
    require(document_read, "ITfRange::GetText");
    if (std::wstring_view(read->text, read->length) != kCommitText) {
      throw std::runtime_error("Expected the synthetic Chinese commit in the TSF document");
    }
    std::cout << "key_frame=ok reply=ok eaten=true commit=verified\n";
    return 0;
  }
  std::cout << std::boolalpha << "start_seen=" << peer.start_seen << " focus_seen=" << peer.focus_seen
            << " callback_returned_before_reply=" << peer.returned_during_hold << '\n';
  return 0;
}
}

int wmain(int argc, wchar_t** argv) {
  if (argc != 3) {
    std::cerr << "Usage: weasel_rust_tsf_host <absolute DLL path> <factory|activation|focus|key>\n";
    return 2;
  }
  const std::wstring mode(argv[2]);
  if (mode != L"factory" && mode != L"activation" && mode != L"focus" && mode != L"key") return 2;
  const Gate gate = mode == L"activation" ? Gate::StartSession :
                    mode == L"focus" ? Gate::FocusIn :
                    mode == L"key" ? Gate::Key : Gate::Factory;
  if (FAILED(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED))) return 1;
  int code = 1;
  try {
    code = run(argv[1], gate);
  } catch (const std::exception& e) {
    std::cerr << e.what() << '\n';
  }
  CoUninitialize();
  return code;
}
