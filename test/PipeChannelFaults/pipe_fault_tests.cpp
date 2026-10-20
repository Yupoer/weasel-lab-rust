// No real pipe calls: every Win32 pipe API used by the production translation
// unit below is redirected to a deterministic fake before that unit is included.
// Source only until the required execution review is complete.
#include <windows.h>
#include <PipeChannel.h>
#include <algorithm>
#include <cstring>
#include <deque>
#include <functional>
#include <iostream>
#include <stdexcept>
#include <utility>
#include <vector>

namespace {
HANDLE Handle(int value) {
  return reinterpret_cast<HANDLE>(static_cast<INT_PTR>(value));
}
struct ReadResult {
  BOOL ok;
  DWORD bytes;
  DWORD error;
  std::vector<char> data;
};
struct FakeState {
  DWORD error = ERROR_SUCCESS;
  HANDLE created = Handle(42);
  HANDLE connected_client = Handle(43);
  BOOL connect_ok = TRUE;
  DWORD connect_error = ERROR_SUCCESS;
  BOOL mode_ok = TRUE;
  DWORD mode_error = ERROR_SUCCESS;
  BOOL write_ok = TRUE;
  DWORD write_error = ERROR_SUCCESS;
  int client_connects = 0;
  struct Write {
    HANDLE handle;
    DWORD size;
    std::vector<char> data;
  };
  std::vector<Write> writes;
  int disconnects = 0;
  std::vector<HANDLE> closed;
  std::deque<ReadResult> reads;
} api;

DWORD WINAPI FakeGetLastError() { return api.error; }
HANDLE WINAPI FakeCreateNamedPipe(LPCWSTR, DWORD, DWORD, DWORD, DWORD, DWORD,
                                 DWORD, LPSECURITY_ATTRIBUTES) {
  return api.created;
}
BOOL WINAPI FakeConnectNamedPipe(HANDLE, LPOVERLAPPED) {
  api.error = api.connect_error;
  return api.connect_ok;
}
BOOL WINAPI FakeCloseHandle(HANDLE handle) {
  api.closed.push_back(handle);
  // Cleanup is allowed to replace the last-error slot; callers must save it.
  api.error = ERROR_INVALID_HANDLE;
  return TRUE;
}
BOOL WINAPI FakeDisconnectNamedPipe(HANDLE) {
  ++api.disconnects;
  return TRUE;
}
HANDLE WINAPI FakeCreateFile(LPCWSTR, DWORD, DWORD, LPSECURITY_ATTRIBUTES,
                            DWORD, DWORD, HANDLE) {
  ++api.client_connects;
  return api.connected_client;
}
BOOL WINAPI FakeWaitNamedPipe(LPCWSTR, DWORD) { return FALSE; }
BOOL WINAPI FakeSetNamedPipeHandleState(HANDLE, LPDWORD, LPDWORD, LPDWORD) {
  api.error = api.mode_error;
  return api.mode_ok;
}
BOOL WINAPI FakeWriteFile(HANDLE handle, LPCVOID input, DWORD size, LPDWORD written,
                         LPOVERLAPPED) {
  const char* bytes = static_cast<const char*>(input);
  api.writes.push_back({handle, size, std::vector<char>(bytes, bytes + size)});
  *written = api.write_ok ? size : 0;
  api.error = api.write_error;
  return api.write_ok;
}
BOOL WINAPI FakeFlushFileBuffers(HANDLE) { return TRUE; }
BOOL WINAPI FakeReadFile(HANDLE, LPVOID output, DWORD capacity, LPDWORD count,
                        LPOVERLAPPED) {
  if (api.reads.empty()) {
    *count = 0;
    api.error = ERROR_BROKEN_PIPE;
    return FALSE;
  }
  ReadResult next = std::move(api.reads.front());
  api.reads.pop_front();
  *count = next.bytes;
  const size_t copied =
      (std::min)(static_cast<size_t>(capacity), next.data.size());
  if (copied != 0) std::memcpy(output, next.data.data(), copied);
  api.error = next.error;
  return next.ok;
}
}  // namespace

#undef CreateFile
#undef CreateNamedPipe
#undef WaitNamedPipe
#define GetLastError FakeGetLastError
#define CreateNamedPipe FakeCreateNamedPipe
#define ConnectNamedPipe FakeConnectNamedPipe
#define CloseHandle FakeCloseHandle
#define DisconnectNamedPipe FakeDisconnectNamedPipe
#define CreateFile FakeCreateFile
#define WaitNamedPipe FakeWaitNamedPipe
#define SetNamedPipeHandleState FakeSetNamedPipeHandleState
#define WriteFile FakeWriteFile
#define FlushFileBuffers FakeFlushFileBuffers
#define ReadFile FakeReadFile
#define WEASEL_PIPECHANNEL_STANDALONE_TEST
#include "PipeChannel.cpp"
#include <PipeConnection.h>

namespace {
class Probe : public weasel::PipeChannelBase {
 public:
  Probe() : PipeChannelBase(L"unused-fake-pipe", 256, nullptr) {}
  Probe(Probe&& other) : PipeChannelBase(std::move(other)) {}
  using PipeChannelBase::_Connect;
  using PipeChannelBase::_ConnectServerPipe;
  using PipeChannelBase::_FinalizePipe;
  using PipeChannelBase::_Receive;
  void Attach(HANDLE handle) { hpipe = handle; }
  bool OwnsHandle() const { return !_Invalid(hpipe); }
  const char* Buffer() const { return buffer.get(); }
};

void Check(bool value, const char* message) {
  if (!value) throw std::runtime_error(message);
}
template <typename F>
void ExpectError(DWORD expected, F&& function) {
  bool caught = false;
  try {
    function();
  } catch (DWORD actual) {
    caught = true;
    Check(actual == expected, "wrong error code");
  }
  Check(caught, "expected error was not raised");
}
void Reset() { api = FakeState{}; }

void AcceptAlreadyConnected() {
  Reset();
  api.connect_ok = FALSE;
  api.connect_error = ERROR_PIPE_CONNECTED;
  Probe channel;
  std::wstring name = L"unused-fake-pipe";
  HANDLE accepted = channel._ConnectServerPipe(name);
  Check(accepted == Handle(42), "early connected client was dropped");
  Check(api.closed.empty(), "accepted pipe was prematurely closed");
  channel._FinalizePipe(accepted);
  Check(api.closed.size() == 1, "accepted handle cleanup count");
}
void FailedAcceptClosesAndPreservesError() {
  Reset();
  api.connect_ok = FALSE;
  api.connect_error = ERROR_ACCESS_DENIED;
  Probe channel;
  std::wstring name = L"unused-fake-pipe";
  ExpectError(ERROR_ACCESS_DENIED, [&] { channel._ConnectServerPipe(name); });
  Check(api.closed.size() == 1 && api.closed[0] == Handle(42),
        "failed accept leaked handle");
}
void FailedCreationDoesNotCloseInvalidHandle() {
  Reset();
  api.created = INVALID_HANDLE_VALUE;
  api.error = ERROR_NOT_ENOUGH_MEMORY;
  Probe channel;
  std::wstring name = L"unused-fake-pipe";
  ExpectError(ERROR_NOT_ENOUGH_MEMORY,
              [&] { channel._ConnectServerPipe(name); });
  Check(api.closed.empty(), "invalid handle should not be closed");
}
void FailedModeClosesAndPreservesError() {
  Reset();
  api.mode_ok = FALSE;
  api.mode_error = ERROR_INVALID_PARAMETER;
  Probe channel;
  ExpectError(ERROR_INVALID_PARAMETER,
              [&] { channel._Connect(L"unused-fake-pipe"); });
  Check(api.closed.size() == 1 && api.closed[0] == Handle(43),
        "mode setup failure leaked client handle");
}
void MoveTransfersOwnershipOnce() {
  Reset();
  {
    Probe first;
    first.Attach(Handle(99));
    {
      Probe second(std::move(first));
      Check(!first.OwnsHandle() && second.OwnsHandle(),
            "move did not transfer ownership");
    }
    Check(api.closed.size() == 1, "moved-to cleanup should close once");
  }
  Check(api.closed.size() == 1 && api.closed[0] == Handle(99),
        "moved-from destructor double closed the pipe");
}
void RejectShortHeader() {
  Reset();
  api.reads.push_back({TRUE, 1, ERROR_SUCCESS, {'x'}});
  Probe channel;
  DWORD header = 0;
  ExpectError(ERROR_INVALID_DATA,
              [&] { channel._Receive(Handle(42), &header, sizeof(header)); });
}
void PreserveTransportError() {
  Reset();
  api.reads.push_back({FALSE, 0, ERROR_BROKEN_PIPE, {}});
  Probe channel;
  DWORD header = 0;
  ExpectError(ERROR_BROKEN_PIPE,
              [&] { channel._Receive(Handle(42), &header, sizeof(header)); });
}
void ReadHeaderAndRemainingBody() {
  Reset();
  DWORD expected = 0x12345678;
  std::vector<char> header(sizeof(expected));
  std::memcpy(header.data(), &expected, sizeof(expected));
  api.reads.push_back({FALSE, sizeof(expected), ERROR_MORE_DATA, header});
  api.reads.push_back({TRUE, 4, ERROR_SUCCESS, {'a', 'b', 'c', '\0'}});
  Probe channel;
  DWORD actual = 0;
  channel._Receive(Handle(42), &actual, sizeof(actual));
  Check(actual == expected, "valid header was changed");
  Check(std::memcmp(channel.Buffer(), "abc", 4) == 0,
        "valid remainder was changed");
}
void ConnectionReadDoesNotResetAnotherResponse() {
  Reset();
  weasel::PipeConnection<DWORD, DWORD> first(Handle(42), L"unused-first");
  weasel::PipeConnection<DWORD, DWORD> second(Handle(43), L"unused-second");
  first << L"response-first\n";
  DWORD request = 7;
  std::vector<char> header(sizeof(request));
  std::memcpy(header.data(), &request, sizeof(request));
  api.reads.push_back({FALSE, sizeof(request), ERROR_MORE_DATA, header});
  api.reads.push_back({TRUE, 4, ERROR_SUCCESS, {'b', 'b', 'b', '\0'}});
  Check(second.Receive() == request, "second request header changed");
  first.Respond(11);
  Check(api.writes.size() == 1 && api.writes[0].handle == Handle(42),
        "response sent on wrong connection");
  Check(api.writes[0].size == 64 * 1024,
        "other receive cleared response body flag");
  const wchar_t expected[] = L"response-first\n";
  Check(std::memcmp(api.writes[0].data.data() + sizeof(DWORD), expected,
                    sizeof(expected) - sizeof(wchar_t)) == 0,
        "other receive overwrote response body");
}
void FailedResponseNeverConnectsToListener() {
  Reset();
  api.write_ok = FALSE;
  api.write_error = ERROR_BROKEN_PIPE;
  {
    weasel::PipeConnection<DWORD, DWORD> connection(Handle(42), L"unused-fake-pipe");
    ExpectError(ERROR_BROKEN_PIPE, [&] { connection.Respond(11); });
    Check(api.client_connects == 0, "server response reconnected to listener");
    Check(api.writes.size() == 1, "server response was replayed");
  }
  Check(api.closed.size() == 1, "failed response did not close its owner handle");
}

// The production PipeMessage is three 32-bit fields. Avoid including the
// full TSF/utility frontend in this transport-only test.
struct RequestHeader {
  DWORD command;
  DWORD wparam;
  DWORD lparam;
};
static_assert(sizeof(RequestHeader) == 12, "request wire header must be 12 bytes");
static_assert(sizeof(wchar_t) == 2, "Windows wire text is UTF-16");

template <typename Header>
std::vector<char> Frame(const Header& header, const std::wstring& body) {
  std::vector<char> frame(sizeof(header) + (body.size() + 1) * sizeof(wchar_t));
  std::memcpy(frame.data(), &header, sizeof(header));
  std::memcpy(frame.data() + sizeof(header), body.c_str(),
              (body.size() + 1) * sizeof(wchar_t));
  return frame;
}
template <typename Header>
void QueueFrame(const std::vector<char>& frame) {
  Check(frame.size() > sizeof(Header), "fixture must contain a body");
  const auto body = frame.begin() + sizeof(Header);
  api.reads.push_back({FALSE, static_cast<DWORD>(sizeof(Header)), ERROR_MORE_DATA,
                       std::vector<char>(frame.begin(), body)});
  api.reads.push_back({TRUE, static_cast<DWORD>(frame.size() - sizeof(Header)),
                       ERROR_SUCCESS, std::vector<char>(body, frame.end())});
}
std::wstring ClientMetadata(const std::wstring& app, const std::wstring& type) {
  return L"action=session\nsession.client_app=" + app +
         L"\nsession.client_type=" + type + L"\n.\n";
}
std::vector<char> WriteClientRequest(const std::wstring& app,
                                    const std::wstring& type) {
  Reset();
  weasel::PipeChannel<RequestHeader, DWORD> client(L"unused-client-metadata");
  // Use the actual packet writer and exact _WriteClientInfo text layout.
  client << L"action=session\n";
  client << L"session.client_app=" << app.c_str() << L"\n";
  client << L"session.client_type=" << type.c_str() << L"\n";
  client << L".\n";
  const DWORD response = 1;
  std::vector<char> response_bytes(sizeof(response));
  std::memcpy(response_bytes.data(), &response, sizeof(response));
  api.reads.push_back({TRUE, sizeof(response), ERROR_SUCCESS, response_bytes});
  RequestHeader request{WM_APP + 2, 0, 0};
  Check(client.Transact(request) == 1, "fixture client response failed");
  Check(api.writes.size() == 1 && api.writes[0].size == 64 * 1024,
        "production metadata writer must preserve fixed-size wire frame");
  return api.writes[0].data;
}
void StartSessionMetadataRoundTrip(const std::wstring& app,
                                  const std::wstring& type) {
  const auto frame = WriteClientRequest(app, type);
  Reset();
  QueueFrame<RequestHeader>(frame);
  weasel::PipeConnection<DWORD, RequestHeader> server(Handle(42), L"unused-metadata");
  const auto request = server.Receive();
  Check(request.command == WM_APP + 2, "request command header changed");
  // This is the exact pointer passed by OnStartSession into AddSession.
  const std::wstring received(
      reinterpret_cast<const wchar_t*>(server.ReceiveBuffer()));
  Check(received == ClientMetadata(app, type),
        "AddSession body pointer skipped or damaged metadata bytes");
  Check(received.find(L"\nsession.client_app=" + app + L"\n") != std::wstring::npos,
        "client_app line was not preserved");
  Check(received.find(L"\nsession.client_type=" + type + L"\n") != std::wstring::npos,
        "client_type line was not preserved");
}
void ShortBodyIsNotSkipped() {
  Reset();
  const RequestHeader header{WM_APP + 2, 0, 0};
  QueueFrame<RequestHeader>(Frame(header, L".\n"));
  weasel::PipeConnection<DWORD, RequestHeader> server(Handle(42), L"unused-short-body");
  server.Receive();
  Check(std::wstring(reinterpret_cast<const wchar_t*>(server.ReceiveBuffer())) == L".\n",
        "short body was skipped by an extra header offset");
}
void ClientResponseBodyRemainsUnshifted() {
  Reset();
  const std::wstring expected =
      L"action=status,context\nstatus.ascii_mode=0\ncontext.preedit=fixture\n.\n";
  QueueFrame<DWORD>(Frame(DWORD{1}, expected));
  weasel::PipeChannel<RequestHeader, DWORD> client(L"unused-client-response");
  RequestHeader request{WM_APP + 4, 1, 1};
  Check(client.Transact(request) == 1, "response header changed");
  const std::function<bool(LPWSTR, UINT)> handler = [&](LPWSTR body, UINT length) {
    return length == 32 * 1024 && std::wstring(body) == expected;
  };
  Check(client.HandleResponseData(handler), "client HandleResponseData body layout changed");
}
}  // namespace

int main() {
  try {
    AcceptAlreadyConnected();
    FailedAcceptClosesAndPreservesError();
    FailedCreationDoesNotCloseInvalidHandle();
    FailedModeClosesAndPreservesError();
    MoveTransfersOwnershipOnce();
    RejectShortHeader();
    PreserveTransportError();
    ReadHeaderAndRemainingBody();
    ConnectionReadDoesNotResetAnotherResponse();
    FailedResponseNeverConnectsToListener();
    StartSessionMetadataRoundTrip(L"fixture.exe", L"tsf");
    StartSessionMetadataRoundTrip(L"long_" + std::wstring(240, L'x') + L".exe", L"ime");
    ShortBodyIsNotSkipped();
    ClientResponseBodyRemainsUnshifted();
    std::cout << "PASS: 14 production pipe fault/ownership/isolation/framing cases; mocked Win32 only\n";
    return 0;
  } catch (const std::exception& error) {
    std::cerr << "FAIL: " << error.what() << '\n';
  } catch (DWORD error) {
    std::cerr << "FAIL: unexpected Win32 error " << error << '\n';
  }
  return 1;
}
