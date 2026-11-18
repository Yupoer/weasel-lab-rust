#include "stdafx.h"
#include "WeaselServerImpl.h"
#include <mutex>
#include <Windows.h>
#include <resource.h>
#include <WeaselUtility.h>
#include <OverlappedPipeConnection.h>
#include <PipeThreadDrain.h>
#include <ShutdownReply.h>
#include <atomic>
#include <list>
#include <thread>

namespace weasel {
class PipeServer : public PipeChannel<DWORD, PipeMessage> {
 public:
  using Connection = OverlappedPipeConnection<DWORD, PipeMessage>;
  using ServerHandler = std::function<DWORD(PipeMessage, Connection&)>;

  PipeServer(std::wstring&& pn_cmd, SECURITY_ATTRIBUTES* s);
  ~PipeServer();

 public:
  void Start(ServerHandler handler, std::function<void()> stopped);
  void RequestStop();
  bool Stopping() const;
  void Drain();

 private:
  void Listen(ServerHandler const& handler);
  void ReapFinished();
  static bool Process(Connection& connection, HANDLE stop,
                       ServerHandler const& handler);
  struct Worker {
    std::thread thread;
    std::atomic<bool> done{false};
  };
  SECURITY_ATTRIBUTES* security_;
  HANDLE stop_;
  std::thread listener_;
  // Only the listener mutates this list. Drain reads it after listener join.
  std::list<std::unique_ptr<Worker>> workers_;
  std::function<void()> stopped_;
};
}  // namespace weasel

using namespace weasel;

extern CAppModule _Module;

ServerImpl::ServerImpl()
    : m_pRequestHandler(NULL),
      m_darkMode(IsUserDarkMode()),
      channel(std::make_unique<PipeServer>(GetPipeName(), sa.get_attr())) {
  m_hUser32Module = GetModuleHandle(_T("user32.dll"));
}

ServerImpl::~ServerImpl() {
  _Finailize();
}

void ServerImpl::_Finailize() {
  channel->Drain();

  if (IsWindow()) {
    DestroyWindow();
  }
}

LRESULT ServerImpl::OnColorChange(UINT uMsg,
                                  WPARAM wParam,
                                  LPARAM lParam,
                                  BOOL& bHandled) {
  if (channel->Stopping()) return 0;
  if (IsUserDarkMode() != m_darkMode) {
    m_darkMode = IsUserDarkMode();
    m_pRequestHandler->UpdateColorTheme(m_darkMode);
  }
  return 0;
}

LRESULT ServerImpl::OnCreate(UINT uMsg,
                             WPARAM wParam,
                             LPARAM lParam,
                             BOOL& bHandled) {
  // not neccessary...
  ::SetWindowText(m_hWnd, WEASEL_IPC_WINDOW);
  return 0;
}

LRESULT ServerImpl::OnClose(UINT uMsg,
                            WPARAM wParam,
                            LPARAM lParam,
                            BOOL& bHandled) {
  Stop();
  return 0;
}

LRESULT ServerImpl::OnDestroy(UINT uMsg,
                              WPARAM wParam,
                              LPARAM lParam,
                              BOOL& bHandled) {
  bHandled = FALSE;
  return 1;
}

LRESULT ServerImpl::OnQueryEndSystemSession(UINT uMsg,
                                            WPARAM wParam,
                                            LPARAM lParam,
                                            BOOL& bHandled) {
  return TRUE;
}

LRESULT ServerImpl::OnEndSystemSession(UINT uMsg,
                                       WPARAM wParam,
                                       LPARAM lParam,
                                       BOOL& bHandled) {
  // The application finalizes Rime only after Run drains every worker. A
  // cancelled end-session notification must not finalize a running handler.
  if (wParam) Stop();
  return 0;
}

LRESULT ServerImpl::OnCommand(UINT uMsg,
                              WPARAM wParam,
                              LPARAM lParam,
                              BOOL& bHandled) {
  if (channel->Stopping()) return 0;
  UINT uID = LOWORD(wParam);
  switch (uID) {
    case ID_WEASELTRAY_ENABLE_ASCII:
      m_pRequestHandler->SetOption(lParam, "ascii_mode", true);
      return 0;
    case ID_WEASELTRAY_DISABLE_ASCII:
      m_pRequestHandler->SetOption(lParam, "ascii_mode", false);
      return 0;
    default:;
  }

  std::map<UINT, CommandHandler>::iterator it = m_MenuHandlers.find(uID);
  if (it == m_MenuHandlers.end()) {
    bHandled = FALSE;
    return 0;
  }
  it->second();  // execute command
  return 0;
}

DWORD ServerImpl::OnCommand(WEASEL_IPC_COMMAND uMsg,
                            DWORD wParam,
                            DWORD lParam) {
  BOOL handled = TRUE;
  OnCommand(uMsg, wParam, lParam, handled);
  return handled;
}

int ServerImpl::Start() {
  std::wstring instanceName = L"(WEASEL-LAB)Furandoru-";
  instanceName += getUsername();
  HANDLE hMutexOneInstance = ::CreateMutex(NULL, FALSE, instanceName.c_str());
  bool areYouOK = (::GetLastError() == ERROR_ALREADY_EXISTS ||
                   ::GetLastError() == ERROR_ACCESS_DENIED);

  if (areYouOK) {
    return 0;  // assure single instance
  }

  HWND hwnd = Create(NULL);

  return (int)hwnd;
}

int ServerImpl::Stop() {
  // DO NOT exit process or finalize here
  // Let WeaselServer handle this
  channel->RequestStop();
  PostMessage(WM_QUIT);
  return 0;
}

static std::mutex g_api_mutex;

int ServerImpl::Run() {
  // This workaround causes a VC internal error:
  // void PipeServer::Listen(ServerHandler handler);
  //
  // auto handler = boost::bind(&ServerImpl::HandlePipeMessage, this);
  // auto listener = boost::bind(&PipeServer::Listen, channel.get(), handler);
  //
  auto listener = [this](PipeMessage msg,
                         PipeServer::Connection& connection) -> DWORD {
    std::lock_guard guard(g_api_mutex);
    if (channel->Stopping()) throw DWORD(ERROR_OPERATION_ABORTED);
    if (msg.Msg < WEASEL_IPC_ECHO || msg.Msg >= WEASEL_IPC_LAST_COMMAND ||
        (connection.HasRequestBody() != (msg.Msg == WEASEL_IPC_START_SESSION)))
      throw DWORD(ERROR_INVALID_DATA);
    m_requestChannel = &connection;
    struct ResetChannel {
      PipeChannel<DWORD, PipeMessage>*& current;
      ~ResetChannel() { current = nullptr; }
    } reset{m_requestChannel};
    return HandlePipeMessage(msg);
  };
  CMessageLoop theLoop;
  _Module.AddMessageLoop(&theLoop);
  struct RemoveLoopOnExit {
    ~RemoveLoopOnExit() { _Module.RemoveMessageLoop(); }
  } remove_loop;
  channel->Start(listener, [this] { Stop(); });
  struct DrainOnExit {
    PipeServer& server;
    ~DrainOnExit() { server.Drain(); }
  } drain{*channel};

  int nRet = theLoop.Run();
  // Keep the UI and handler alive while workers finish. Never hold the API
  // mutex here: an active handler may be waiting for synchronous UI messages.
  channel->Drain();
  return nRet;
}

DWORD ServerImpl::OnEcho(WEASEL_IPC_COMMAND uMsg, DWORD wParam, DWORD lParam) {
  if (!m_pRequestHandler)
    return 0;
  return m_pRequestHandler->FindSession(lParam);
}

DWORD ServerImpl::OnStartSession(WEASEL_IPC_COMMAND uMsg,
                                 DWORD wParam,
                                 DWORD lParam) {
  if (!m_pRequestHandler)
    return 0;
  return m_pRequestHandler->AddSession(
      reinterpret_cast<LPWSTR>(m_requestChannel->ReceiveBuffer()),
      [this](std::wstring& msg) -> bool {
        *m_requestChannel << msg;
        return true;
      }, wParam == kBackgroundSessionStart);
}

DWORD ServerImpl::OnEndSession(WEASEL_IPC_COMMAND uMsg,
                               DWORD wParam,
                               DWORD lParam) {
  if (!m_pRequestHandler)
    return 0;
  return m_pRequestHandler->RemoveSession(lParam);
}

DWORD ServerImpl::OnKeyEvent(WEASEL_IPC_COMMAND uMsg,
                             DWORD wParam,
                             DWORD lParam) {
  if (!m_pRequestHandler /* || !m_pSharedMemory*/)
    return 0;

  auto eat = [this](std::wstring& msg) -> bool {
    *m_requestChannel << msg;
    return true;
  };
  return m_pRequestHandler->ProcessKeyEvent(KeyEvent(wParam), lParam, eat);
}

DWORD ServerImpl::OnShutdownServer(WEASEL_IPC_COMMAND uMsg,
                                   DWORD wParam,
                                   DWORD lParam) {
  // The worker attempts reply + peer finish within one grace deadline before
  // global stop. Do not cancel our own reply here; delivery may remain uncertain.
  return 0;
}

DWORD ServerImpl::OnFocusIn(WEASEL_IPC_COMMAND uMsg,
                            DWORD wParam,
                            DWORD lParam) {
  if (!m_pRequestHandler)
    return 0;
  m_pRequestHandler->FocusIn(wParam, lParam);
  return 0;
}

DWORD ServerImpl::OnFocusOut(WEASEL_IPC_COMMAND uMsg,
                             DWORD wParam,
                             DWORD lParam) {
  if (!m_pRequestHandler)
    return 0;
  m_pRequestHandler->FocusOut(wParam, lParam);
  return 0;
}

DWORD ServerImpl::OnUpdateInputPosition(WEASEL_IPC_COMMAND uMsg,
                                        DWORD wParam,
                                        DWORD lParam) {
  if (!m_pRequestHandler)
    return 0;
  /*
   * 移位标志 = 1bit == 0
   * height: 0~127 = 7bit
   * top:-2048~2047 = 12bit（有符号）
   * left:-2048~2047 = 12bit（有符号）
   *
   * 高解析度下：
   * 移位标志 = 1bit == 1
   * height: 0~254 = 7bit（舍弃低1位）
   * top: -4096~4094 = 12bit（有符号，舍弃低1位）
   * left: -4096~4094 = 12bit（有符号，舍弃低1位）
   */
  RECT rc;
  int hi_res = (wParam >> 31) & 0x01;
  rc.left = ((wParam & 0x7ff) - (wParam & 0x800)) << hi_res;
  rc.top = (((wParam >> 12) & 0x7ff) - ((wParam >> 12) & 0x800)) << hi_res;
  const int width = 6;
  int height = ((wParam >> 24) & 0x7f) << hi_res;
  rc.right = rc.left + width;
  rc.bottom = rc.top + height;

  {
    using PPTLPFPMDPI = BOOL(WINAPI*)(HWND, LPPOINT);
    PPTLPFPMDPI PhysicalToLogicalPointForPerMonitorDPI =
        (PPTLPFPMDPI)::GetProcAddress(m_hUser32Module,
                                      "PhysicalToLogicalPointForPerMonitorDPI");
    POINT lt = {rc.left, rc.top};
    POINT rb = {rc.right, rc.bottom};
    PhysicalToLogicalPointForPerMonitorDPI(NULL, &lt);
    PhysicalToLogicalPointForPerMonitorDPI(NULL, &rb);
    rc = {lt.x, lt.y, rb.x, rb.y};
  }

  m_pRequestHandler->UpdateInputPosition(rc, lParam);
  return 0;
}

DWORD ServerImpl::OnStartMaintenance(WEASEL_IPC_COMMAND uMsg,
                                     DWORD wParam,
                                     DWORD lParam) {
  if (m_pRequestHandler)
    m_pRequestHandler->StartMaintenance();
  return 0;
}

DWORD ServerImpl::OnEndMaintenance(WEASEL_IPC_COMMAND uMsg,
                                   DWORD wParam,
                                   DWORD lParam) {
  if (m_pRequestHandler)
    m_pRequestHandler->EndMaintenance();
  return 0;
}

DWORD ServerImpl::OnCommitComposition(WEASEL_IPC_COMMAND uMsg,
                                      DWORD wParam,
                                      DWORD lParam) {
  if (m_pRequestHandler)
    m_pRequestHandler->CommitComposition(lParam);
  return 0;
}

DWORD ServerImpl::OnClearComposition(WEASEL_IPC_COMMAND uMsg,
                                     DWORD wParam,
                                     DWORD lParam) {
  if (m_pRequestHandler)
    m_pRequestHandler->ClearComposition(lParam);
  return 0;
}

DWORD ServerImpl::OnSelectCandidateOnCurrentPage(WEASEL_IPC_COMMAND uMsg,
                                                 DWORD wParam,
                                                 DWORD lParam) {
  if (m_pRequestHandler)
    m_pRequestHandler->SelectCandidateOnCurrentPage(wParam, lParam);
  return 0;
}

DWORD ServerImpl::OnHighlightCandidateOnCurrentPage(WEASEL_IPC_COMMAND uMsg,
                                                    DWORD wParam,
                                                    DWORD lParam) {
  if (m_pRequestHandler) {
    auto eat = [this](std::wstring& msg) -> bool {
      *m_requestChannel << msg;
      return true;
    };
    m_pRequestHandler->HighlightCandidateOnCurrentPage(wParam, lParam, eat);
  }
  return 0;
}

DWORD ServerImpl::OnChangePage(WEASEL_IPC_COMMAND uMsg,
                               DWORD wParam,
                               DWORD lParam) {
  if (m_pRequestHandler) {
    auto eat = [this](std::wstring& msg) -> bool {
      *m_requestChannel << msg;
      return true;
    };
    m_pRequestHandler->ChangePage(wParam, lParam, eat);
  }
  return 0;
}

#define MAP_PIPE_MSG_HANDLE(__msg, __wParam, __lParam) \
  {                                                    \
    auto lParam = __lParam;                            \
    auto wParam = __wParam;                            \
    LRESULT _result = 0;                               \
    switch (__msg) {
#define PIPE_MSG_HANDLE(__msg, __func)       \
  case __msg:                                \
    _result = __func(__msg, wParam, lParam); \
    break;

#define END_MAP_PIPE_MSG_HANDLE(__result) \
  }                                       \
  __result = _result;                     \
  }

DWORD ServerImpl::HandlePipeMessage(PipeMessage pipe_msg) {
  DWORD result;

  MAP_PIPE_MSG_HANDLE(pipe_msg.Msg, pipe_msg.wParam, pipe_msg.lParam)
  PIPE_MSG_HANDLE(WEASEL_IPC_ECHO, OnEcho)
  PIPE_MSG_HANDLE(WEASEL_IPC_START_SESSION, OnStartSession)
  PIPE_MSG_HANDLE(WEASEL_IPC_END_SESSION, OnEndSession)
  PIPE_MSG_HANDLE(WEASEL_IPC_PROCESS_KEY_EVENT, OnKeyEvent)
  PIPE_MSG_HANDLE(WEASEL_IPC_SHUTDOWN_SERVER, OnShutdownServer)
  PIPE_MSG_HANDLE(WEASEL_IPC_FOCUS_IN, OnFocusIn)
  PIPE_MSG_HANDLE(WEASEL_IPC_FOCUS_OUT, OnFocusOut)
  PIPE_MSG_HANDLE(WEASEL_IPC_UPDATE_INPUT_POS, OnUpdateInputPosition)
  PIPE_MSG_HANDLE(WEASEL_IPC_START_MAINTENANCE, OnStartMaintenance)
  PIPE_MSG_HANDLE(WEASEL_IPC_END_MAINTENANCE, OnEndMaintenance)
  PIPE_MSG_HANDLE(WEASEL_IPC_COMMIT_COMPOSITION, OnCommitComposition)
  PIPE_MSG_HANDLE(WEASEL_IPC_CLEAR_COMPOSITION, OnClearComposition);
  PIPE_MSG_HANDLE(WEASEL_IPC_SELECT_CANDIDATE_ON_CURRENT_PAGE,
                  OnSelectCandidateOnCurrentPage);
  PIPE_MSG_HANDLE(WEASEL_IPC_HIGHLIGHT_CANDIDATE_ON_CURRENT_PAGE,
                  OnHighlightCandidateOnCurrentPage);
  PIPE_MSG_HANDLE(WEASEL_IPC_CHANGE_PAGE, OnChangePage);
  PIPE_MSG_HANDLE(WEASEL_IPC_TRAY_COMMAND, OnCommand);
  END_MAP_PIPE_MSG_HANDLE(result);

  return result;
}

PipeServer::PipeServer(std::wstring&& pn_cmd, SECURITY_ATTRIBUTES* s)
    : PipeChannel(std::move(pn_cmd), s), security_(s),
      stop_(::CreateEventW(nullptr, TRUE, FALSE, nullptr)) {
  if (!stop_) throw DWORD(::GetLastError());
}

PipeServer::~PipeServer() {
  Drain();
  ::CloseHandle(stop_);
}

bool PipeServer::Stopping() const {
  return ::WaitForSingleObject(stop_, 0) == WAIT_OBJECT_0;
}

void PipeServer::RequestStop() {
  ::SetEvent(stop_);
}

void PipeServer::Start(ServerHandler handler, std::function<void()> stopped) {
  // This server instance has one run lifetime. Stop is deliberately sticky.
  stopped_ = std::move(stopped);
  listener_ = std::thread([this, handler = std::move(handler)] {
    Listen(handler);
    // If resource exhaustion stops accepting, let the UI loop leave too.
    // This callback's owner remains alive until Drain joins the listener.
    stopped_();
  });
}

void PipeServer::Drain() {
  RequestStop();
  DrainPipeThread(listener_);
  for (auto& worker : workers_) DrainPipeThread(worker->thread);
  workers_.clear();
}

void PipeServer::ReapFinished() {
  for (auto current = workers_.begin(); current != workers_.end();) {
    if ((*current)->done.load(std::memory_order_acquire)) {
      (*current)->thread.join();
      current = workers_.erase(current);
    } else {
      ++current;
    }
  }
}

void PipeServer::Listen(ServerHandler const& handler) {
  while (!Stopping()) {
    HANDLE pipe = INVALID_HANDLE_VALUE;
    try {
      ReapFinished();
      pipe = ::CreateNamedPipeW(
          pname.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
          PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
          PIPE_UNLIMITED_INSTANCES, static_cast<DWORD>(buff_size),
          static_cast<DWORD>(buff_size), 0, security_);
      if (pipe == INVALID_HANDLE_VALUE) throw DWORD(::GetLastError());
      const auto accepted = CancellablePipeIo<>::Connect(pipe, stop_);
      if (accepted.error != ERROR_SUCCESS) throw accepted.error;
      if (Stopping()) throw DWORD(ERROR_OPERATION_ABORTED);

      auto connection = std::make_shared<Connection>(pipe, stop_, std::wstring(pname));
      pipe = INVALID_HANDLE_VALUE;
      // Allocate/list the worker before creating a joinable thread. A failed
      // allocation cannot destroy a temporary joinable thread or leak a pipe.
      workers_.push_back(std::make_unique<Worker>());
      Worker* worker = workers_.back().get();
      try {
        worker->thread = std::thread([this, handler, connection, worker] {
          if (Process(*connection, stop_, handler)) {
            RequestStop();
            stopped_();
          }
          worker->done.store(true, std::memory_order_release);
        });
      } catch (...) {
        workers_.pop_back();
        throw;
      }
    } catch (DWORD) {
      _FinalizePipe(pipe);
      // A persistent resource failure must not busy-spin the accept loop.
      if (::WaitForSingleObject(stop_, 25) == WAIT_OBJECT_0) return;
    } catch (...) {
      _FinalizePipe(pipe);
      RequestStop();
      return;
    }
  }
}

bool PipeServer::Process(Connection& connection, HANDLE stop,
                         ServerHandler const& handler) {
  bool shutdown_requested = false;
  try {
    while (::WaitForSingleObject(stop, 0) != WAIT_OBJECT_0) {
      const Res msg = connection.Receive();
      if (::WaitForSingleObject(stop, 0) == WAIT_OBJECT_0) return false;
      const Msg response = handler(msg, connection);
      shutdown_requested = msg.Msg == WEASEL_IPC_SHUTDOWN_SERVER;
      // Never replay after a handler may have applied a commit. Stop cancels
      // transport only; an in-flight Rime/Lua handler must return normally.
      if (shutdown_requested) {
        // A finite graceful-delivery window; an unresponsive peer cannot keep
        // shutdown pending indefinitely. Timeout is not confirmed delivery.
        SendShutdownReply(connection, response, 2000);
        return true;
      }
      connection.Respond(response);
    }
  } catch (...) {
    // Connection ownership survives until this worker releases its capture.
  }
  return shutdown_requested;
}

// weasel::Server

Server::Server() : m_pImpl(new ServerImpl) {}

Server::~Server() {
  if (m_pImpl)
    delete m_pImpl;
}

int Server::Start() {
  return m_pImpl->Start();
}

int Server::Stop() {
  return m_pImpl->Stop();
}

int Server::Run() {
  return m_pImpl->Run();
}

void Server::SetRequestHandler(RequestHandler* pHandler) {
  m_pImpl->SetRequestHandler(pHandler);
}

void Server::AddMenuHandler(UINT uID, CommandHandler handler) {
  m_pImpl->AddMenuHandler(uID, handler);
}

HWND Server::GetHWnd() {
  return m_pImpl->m_hWnd;
}
