// REVIEW GATE: compile only until the root reviews the exact binary/effects.
// This is a transport test process, not WeaselServer or a TSF/IME component.
// No registry, DLL registration, user data, network or existing pipe names.
#include <BoundedPipeClient.h>
#include <OverlappedPipeConnection.h>
#include <ShutdownReply.h>
#include <objbase.h>
#include <atomic>
#include <iostream>
#include <stdexcept>
#include <thread>
#include <vector>

namespace {
void Check(bool good, const char* error) { if (!good) throw std::runtime_error(error); }
struct Header { DWORD command, wparam, lparam; };
static_assert(sizeof(Header) == 12, "synthetic request header layout");
using Client = weasel::BoundedPipeClient<Header>;
using Connection = weasel::OverlappedPipeConnection<DWORD, Header>;
struct Event {
  HANDLE value = ::CreateEventW(nullptr, TRUE, FALSE, nullptr);
  Event() { if (!value) throw DWORD(::GetLastError()); }
  ~Event() { ::CloseHandle(value); }
  Event(const Event&) = delete;
  void Signal() { Check(::SetEvent(value) != FALSE, "SetEvent failed"); }
  bool Wait(DWORD ms = 3000) { return ::WaitForSingleObject(value, ms) == WAIT_OBJECT_0; }
};
std::wstring NewName() {
  GUID guid{}; Check(SUCCEEDED(::CoCreateGuid(&guid)), "GUID creation failed");
  wchar_t text[40]{}; Check(::StringFromGUID2(guid, text, 40) != 0, "GUID formatting failed");
  const std::wstring prefix = L"\\\\.\\pipe\\Codex.Weasel.Isolated.Recovery.20261021.";
  std::wstring result = prefix + std::to_wstring(::GetCurrentProcessId()) + L"." + text;
  Check(result.compare(0, prefix.size(), prefix) == 0, "unsafe pipe namespace");
  return result;
}
enum class Mode { normal, no_reply, close_after_apply, short_header, odd_body,
                  oversized_body, shutdown_reply, blocked_write };
class Server {
 public:
  const std::wstring name;
  Event stop, accepted, applied_event, pending_write, done;
  std::atomic<int> applied{0};
  std::atomic<DWORD> error{ERROR_SUCCESS};
  std::atomic<bool> receipt{false};
  explicit Server(Mode mode, std::wstring owned_name = NewName()) : name(std::move(owned_name)) {
    const std::wstring prefix = L"\\\\.\\pipe\\Codex.Weasel.Isolated.Recovery.20261021.";
    Check(name.compare(0, prefix.size(), prefix) == 0, "unsafe replacement namespace");
    // FIRST_PIPE_INSTANCE prevents silently attaching to someone else's pipe.
    pipe_ = ::CreateNamedPipeW(name.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED |
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE |
        PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 4096, 4096, 0, nullptr);
    if (pipe_ == INVALID_HANDLE_VALUE) throw DWORD(::GetLastError());
    try { thread_ = std::thread([this, mode] { Run(mode); }); }
    catch (...) { ::CloseHandle(pipe_); pipe_ = INVALID_HANDLE_VALUE; throw; }
  }
  ~Server() { StopAndJoin(); if (pipe_ != INVALID_HANDLE_VALUE) ::CloseHandle(pipe_); }
  void StopAndJoin() { stop.Signal(); if (thread_.joinable()) thread_.join(); }
 private:
  HANDLE pipe_ = INVALID_HANDLE_VALUE;
  std::thread thread_;
  void RawWrite(HANDLE pipe, const std::vector<char>& bytes) {
    weasel::PipeDeadline<> deadline(2000);
    const auto result = weasel::DeadlinePipeIo<>::Write(pipe, stop.value, deadline,
        bytes.data(), static_cast<DWORD>(bytes.size()));
    if (result.error != ERROR_SUCCESS) throw result.error;
  }
  void Run(Mode mode) {
    try {
      const auto connected = weasel::CancellablePipeIo<>::Connect(pipe_, stop.value);
      if (connected.error) throw connected.error;
      const HANDLE raw = pipe_;
      Connection connection(raw, stop.value, std::wstring(name));
      pipe_ = INVALID_HANDLE_VALUE; // transferred only after construction
      accepted.Signal();
      connection.Receive();
      ++applied;
      applied_event.Signal();
      switch (mode) {
        case Mode::no_reply: stop.Wait(INFINITE); break;
        case Mode::close_after_apply: break;
        case Mode::short_header: RawWrite(raw, {'x'}); connection.WaitForPeerReceipt(2000); break;
        case Mode::odd_body: {
          std::vector<char> bytes(sizeof(DWORD) + 1, 0); bytes.back() = 'x'; RawWrite(raw, bytes);
          connection.WaitForPeerReceipt(2000); break;
        }
        case Mode::oversized_body: {
          std::vector<char> bytes(sizeof(DWORD) + 65536, 0);
          const wchar_t body[] = L".\n"; std::memcpy(bytes.data() + sizeof(DWORD), body, sizeof(body));
          RawWrite(raw, bytes); connection.WaitForPeerReceipt(2000); break;
        }
        case Mode::shutdown_reply:
          receipt = weasel::SendShutdownReply(connection, DWORD{0}, 2000); break;
        case Mode::blocked_write: {
          // One synthetic 2 MiB transfer creates backpressure on this owned
          // 4 KiB pipe. An explicit barrier confirms ERROR_IO_PENDING first.
          std::vector<char> bytes(2 * 1024 * 1024, 0);
          const auto result = weasel::CancellablePipeIo<>::Run(raw, stop.value,
              [&](OVERLAPPED* operation, DWORD* count) {
                const BOOL ok = ::WriteFile(raw, bytes.data(), static_cast<DWORD>(bytes.size()), count, operation);
                const DWORD saved = ok ? ERROR_SUCCESS : ::GetLastError();
                if (saved == ERROR_IO_PENDING) pending_write.Signal();
                ::SetLastError(saved); return ok;
              });
          if (result.error) throw result.error;
          break;
        }
        case Mode::normal:
          connection.Respond(7);
          // Keep the queued response alive until the client reads and closes.
          connection.WaitForPeerReceipt(2000); break;
      }
    } catch (DWORD result) { error = result; }
      catch (...) { error = ERROR_UNHANDLED_EXCEPTION; }
    done.Signal();
  }
};
Header Request() { return {1, 0, 0}; }
template <class F> void ExpectError(DWORD expected, F call) {
  bool caught = false;
  try { call(); } catch (DWORD actual) { caught = true; Check(actual == expected, "unexpected transport error"); }
  Check(caught, "missing transport failure");
}
void AcceptCancellation() {
  Server server(Mode::normal); server.StopAndJoin();
  Check(server.error == ERROR_OPERATION_ABORTED && !server.applied, "accept cancellation failed");
}
void ReadCancellation() {
  Server server(Mode::normal); Client client(std::wstring(server.name)); Check(client.Connect(), "connect failed");
  Check(server.accepted.Wait(), "accept barrier timed out"); server.StopAndJoin();
  Check(server.error == ERROR_OPERATION_ABORTED && !server.applied, "read cancellation failed");
}
void NoReplyDeadline() {
  Server server(Mode::no_reply); Client client(std::wstring(server.name), {300, 300, 300}); auto request = Request();
  const auto start = ::GetTickCount64(); ExpectError(ERROR_TIMEOUT, [&] { client.Transact(request); });
  Check(::GetTickCount64() - start < 3000, "deadline/cancellation excessively delayed");
  Check(server.applied == 1 && client.Outcome() == weasel::PipeRequestOutcome::uncertain && !client.Connected(),
        "applied request replayed or falsely resolved");
}
void DisconnectedMutation() {
  Server server(Mode::close_after_apply); Client client(std::wstring(server.name)); auto request = Request();
  ExpectError(ERROR_BROKEN_PIPE, [&] { client.Transact(request); });
  Check(server.applied == 1 && client.Outcome() == weasel::PipeRequestOutcome::uncertain, "disconnected mutation replayed");
}
void Malformed(Mode mode, DWORD expected) {
  Server server(mode); Client client(std::wstring(server.name)); auto request = Request();
  ExpectError(expected, [&] { client.Transact(request); });
  Check(server.applied == 1 && !client.Connected(), "malformed frame retained connection");
}
void GracefulReply() {
  Server server(Mode::shutdown_reply); Client client(std::wstring(server.name)); auto request = Request();
  Check(client.Transact(request) == 0, "shutdown acknowledgement lost");
  client.Disconnect(); Check(server.done.Wait(), "shutdown receipt wait did not finish");
  Check(server.receipt && server.error == ERROR_SUCCESS, "peer receipt not observed before stop");
}
void RecoveryOnNewEndpoint() {
  DisconnectedMutation();
  Server server(Mode::normal); Client client(std::wstring(server.name)); auto request = Request();
  Check(client.Transact(request) == 7, "new endpoint recovery failed"); client.Disconnect();
  Check(server.done.Wait() && server.applied == 1, "new endpoint applied count changed");
}
void RetainedClientRecoversOnOwnedEndpoint() {
  const std::wstring name = NewName();
  Client client(std::wstring(name), {300, 300, 300, 2000});
  auto request = Request();
  {
    Server first(Mode::close_after_apply, name);
    ExpectError(ERROR_BROKEN_PIPE, [&] { client.Transact(request); });
    Check(first.done.Wait() && first.applied == 1 && !client.Connected() &&
          client.Outcome() == weasel::PipeRequestOutcome::uncertain,
          "first mutation replayed or not invalidated");
  } // old worker drained and owned pipe closed before replacement
  Server replacement(Mode::normal, name);
  Check(replacement.applied == 0, "request replayed without explicit submission");
  // Cooldown policy itself has deterministic fake-clock coverage. Wait past
  // its endpoint here rather than asserting host scheduling finishes inside it.
  Check(!replacement.stop.Wait(2100), "replacement unexpectedly stopped");
  Check(client.Transact(request) == 7, "retained client failed on replaced owned endpoint");
  client.Disconnect();
  Check(replacement.done.Wait() && replacement.applied == 1 && replacement.error == ERROR_SUCCESS,
        "retained client recovery duplicated/lost explicit new mutation");
}
void BlockedWriteCancellation() {
  Server server(Mode::blocked_write);
  HANDLE pipe = weasel::Win32DeadlinePipeIo::Open(server.name.c_str());
  Check(pipe != INVALID_HANDLE_VALUE, "slow reader client failed to connect");
  struct Close { HANDLE pipe; ~Close() { ::CloseHandle(pipe); } } close{pipe};
  Check(weasel::Win32DeadlinePipeIo::MessageMode(pipe), "message mode failed");
  auto request = Request(); weasel::PipeDeadline<> deadline(1000);
  const auto written = weasel::DeadlinePipeIo<>::Write(pipe, nullptr, deadline, &request, sizeof(request));
  Check(!written.error && server.pending_write.Wait(), "backpressure did not reach pending-write barrier");
  server.StopAndJoin(); Check(server.error == ERROR_OPERATION_ABORTED, "pending write not cancelled/drained");
}
}  // namespace

int main(int argc, char** argv) {
  if (argc != 2 || std::string(argv[1]) != "--run-reviewed-isolated-tests") {
    std::cerr << "Review required: pass --run-reviewed-isolated-tests only after exact artifact approval.\n";
    return 2;
  }
  try {
    AcceptCancellation(); ReadCancellation(); NoReplyDeadline(); DisconnectedMutation();
    Malformed(Mode::short_header, ERROR_INVALID_DATA); Malformed(Mode::odd_body, ERROR_INVALID_DATA);
    Malformed(Mode::oversized_body, ERROR_MORE_DATA); GracefulReply(); RecoveryOnNewEndpoint(); BlockedWriteCancellation();
    RetainedClientRecoversOnOwnedEndpoint();
    std::cout << "PASS: 11 isolated real-pipe fault/recovery cases; private GUID namespaces only\n"; return 0;
  } catch (DWORD error) { std::cerr << "FAIL: Win32 error " << error << '\n'; }
    catch (const std::exception& error) { std::cerr << "FAIL: " << error.what() << '\n'; }
  return 1;
}
