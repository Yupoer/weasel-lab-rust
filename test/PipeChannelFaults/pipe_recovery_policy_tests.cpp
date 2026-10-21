// Synthetic API adapter: no real pipe, event or thread is created by these cases.
#include <BoundedPipeClient.h>
#include <ShutdownReply.h>
#include <SessionPipeRequest.h>
#include <deque>
#include <functional>
#include <iostream>
#include <stdexcept>
#include <vector>

namespace {
HANDLE H(int n) { return reinterpret_cast<HANDLE>(static_cast<INT_PTR>(n)); }
void Check(bool good, const char* error) { if (!good) throw std::runtime_error(error); }
struct Header { DWORD command, wparam, lparam; };
struct Read { DWORD error, bytes; std::vector<char> data; DWORD elapsed = 0; };
struct State {
  ULONGLONG now = 0;
  DWORD error = 0, open_error = 0, write_error = 0, write_elapsed = 0, open_elapsed = 0, event_elapsed = 0;
  DWORD write_bytes = MAXDWORD, wake = WAIT_TIMEOUT, waited = 0;
  int opens = 0, writes = 0, waits = 0, cancels = 0, completes = 0, pipe_closes = 0;
  bool immediate_more_data = false; DWORD immediate_bytes = 0;
  std::deque<Read> reads;
  std::vector<DWORD> capacities;
  std::vector<std::string> order;
  std::vector<Header> requests;
} s;
struct Api {
  static ULONGLONG Now() { return s.now; }
  static DWORD Error() { return s.error; }
  static HANDLE Event() { s.now += s.event_elapsed; return H(2); }
  static void Close(HANDLE h) { if (h == H(1)) ++s.pipe_closes; s.order.push_back("close"); }
  static HANDLE Open(const wchar_t*) { ++s.opens; s.now += s.open_elapsed; s.error = s.open_error; return s.open_error ? INVALID_HANDLE_VALUE : H(1); }
  static BOOL MessageMode(HANDLE) { return TRUE; }
  static BOOL BusyWait(const wchar_t*, DWORD timeout) { Check(timeout != 0, "zero timeout became default wait"); s.waited = timeout; s.now += timeout; s.error = ERROR_SEM_TIMEOUT; return FALSE; }
  static DWORD Stopped(HANDLE) { return WAIT_TIMEOUT; }
  static DWORD WaitReady(HANDLE, HANDLE, DWORD timeout) {
    ++s.waits; s.waited = timeout; s.now += timeout;
    if (s.wake == WAIT_FAILED) s.error = ERROR_INVALID_HANDLE;
    return s.wake;
  }
  static void Cancel(HANDLE, OVERLAPPED*) { ++s.cancels; s.order.push_back("cancel"); s.error = ERROR_NOT_FOUND; }
  static BOOL Complete(HANDLE, OVERLAPPED*, DWORD* bytes, BOOL wait) {
    if (s.immediate_more_data) {
      // Immediate partial message: length is only in the completed OVERLAPPED.
      Check(wait == FALSE, "immediate more-data completion waited");
      s.immediate_more_data = false; *bytes = s.immediate_bytes; s.error = ERROR_MORE_DATA;
      return FALSE;
    }
    ++s.completes;
    Check((wait != FALSE) == (s.wake != WAIT_OBJECT_0 + 1), "wrong completion wait mode");
    s.order.push_back("complete"); *bytes = 4; return TRUE;
  }
  static BOOL Write(HANDLE, const void* data, DWORD size, DWORD* bytes, OVERLAPPED*) {
    ++s.writes; s.now += s.write_elapsed; s.error = s.write_error;
    if (size >= sizeof(Header)) {
      Header header{}; std::memcpy(&header, data, sizeof(header)); s.requests.push_back(header);
    }
    *bytes = s.write_bytes == MAXDWORD ? size : s.write_bytes;
    return s.write_error ? FALSE : TRUE;
  }
  static BOOL Read(HANDLE, void* data, DWORD capacity, DWORD* bytes, OVERLAPPED*) {
    s.capacities.push_back(capacity);
    if (s.reads.empty()) { *bytes = 0; s.error = ERROR_IO_PENDING; return FALSE; }
    auto read = s.reads.front(); s.reads.pop_front(); s.now += read.elapsed;
    *bytes = read.bytes; s.error = read.error;
    if (read.error == ERROR_MORE_DATA) {
      // Win32 does not fill *bytes for an immediate overlapped ERROR_MORE_DATA.
      *bytes = 0; s.immediate_more_data = true; s.immediate_bytes = read.bytes;
    }
    Check(read.data.size() <= capacity, "fake fixture exceeded read capacity");
    if (!read.data.empty()) std::memcpy(data, read.data.data(), read.data.size());
    return read.error == ERROR_SUCCESS;
  }
};
using Client = weasel::BoundedPipeClient<Header, DWORD, Api>;
void Reset() { s = State{}; }
template <class F> void Error(DWORD expected, F call) {
  bool caught = false; try { call(); } catch (DWORD error) { caught = true; Check(error == expected, "wrong error"); }
  Check(caught, "missing error");
}
std::vector<char> Bytes(const std::wstring& text) {
  std::vector<char> bytes((text.size() + 1) * sizeof(wchar_t));
  std::memcpy(bytes.data(), text.c_str(), bytes.size()); return bytes;
}
void HeaderRead(DWORD error = ERROR_SUCCESS, DWORD elapsed = 0) {
  DWORD value = 7; std::vector<char> bytes(sizeof(value)); std::memcpy(bytes.data(), &value, sizeof(value));
  s.reads.push_back({error, sizeof(value), bytes, elapsed});
}
Header Request() { return {1, 2, 3}; }
void BusyBudget() {
  Reset(); s.open_error = ERROR_PIPE_BUSY; Client c(L"unused", {40, 40, 100});
  Check(!c.Connect() && s.now == 40 && s.opens == 1 && s.writes == 0, "busy connect was unbounded");
}
void NoServerNotSent() {
  Reset(); s.open_error = ERROR_FILE_NOT_FOUND; Client c(L"unused"); auto request = Request();
  Error(ERROR_FILE_NOT_FOUND, [&] { c.Transact(request); });
  Check(c.Outcome() == weasel::PipeRequestOutcome::not_sent && !s.writes, "connect failure submitted request");
}
void LostReplyNoReplay() {
  Reset(); Client c(L"unused", {100, 100, 100}); auto request = Request();
  Error(ERROR_TIMEOUT, [&] { c.Transact(request); });
  Check(s.writes == 1 && s.opens == 1 && s.pipe_closes == 1 && !c.Connected(), "lost reply replayed or retained pipe");
  Check(c.Outcome() == weasel::PipeRequestOutcome::uncertain, "lost reply falsely classified not applied");
  Check(s.cancels == 1 && s.completes == 1, "timeout cancellation not completed");
}
void BrokenWriteNoReplay() {
  Reset(); s.write_error = ERROR_BROKEN_PIPE; Client c(L"unused"); auto request = Request();
  Error(ERROR_BROKEN_PIPE, [&] { c.Transact(request); });
  Check(s.writes == 1 && s.opens == 1 && c.Outcome() == weasel::PipeRequestOutcome::uncertain, "broken write replayed");
}
void PartialWrite() {
  Reset(); s.write_bytes = 1; Client c(L"unused"); auto request = Request();
  Error(ERROR_WRITE_FAULT, [&] { c.Transact(request); });
  Check(!c.Connected() && s.writes == 1, "partial write accepted");
}
void PendingResponseCompletes() {
  Reset(); s.wake = WAIT_OBJECT_0 + 1; Client c(L"unused", {100, 100, 100}); auto request = Request();
  Check(c.Transact(request) == 0 && c.Outcome() == weasel::PipeRequestOutcome::completed,
        "pending successful response treated as failure");
  Check(s.completes == 1 && !s.cancels, "completed operation was cancelled");
}
void WaitFailureDrains() {
  Reset(); s.wake = WAIT_FAILED; Client c(L"unused"); auto request = Request();
  Error(ERROR_INVALID_HANDLE, [&] { c.Transact(request); });
  Check(s.cancels == 1 && s.completes == 1 && s.pipe_closes == 1,
        "wait failure abandoned pending I/O");
}
void ShortHeader() {
  Reset(); s.reads.push_back({ERROR_SUCCESS, 1, {'x'}}); Client c(L"unused"); auto request = Request();
  Error(ERROR_INVALID_DATA, [&] { c.Transact(request); });
}
void BodyRoundTripAndNoStaleData() {
  Reset(); HeaderRead(ERROR_MORE_DATA); auto body = Bytes(L"action=status\nstatus.ascii_mode=0\n.\n");
  s.reads.push_back({ERROR_SUCCESS, static_cast<DWORD>(body.size()), body});
  Client c(L"unused"); auto request = Request(); Check(c.Transact(request) == 7, "valid response changed");
  std::function<bool(LPWSTR, UINT)> handler = [](LPWSTR body, UINT) { return std::wstring(body) == L"action=status\nstatus.ascii_mode=0\n.\n"; };
  Check(c.HandleResponseData(handler), "body lost"); HeaderRead(); c.Transact(request);
  Check(!c.HandleResponseData(handler), "header-only reply exposed stale prior body");
}
void MalformedBody(std::vector<char> body, DWORD error = ERROR_SUCCESS) {
  Reset(); HeaderRead(ERROR_MORE_DATA); s.reads.push_back({error, static_cast<DWORD>(body.size()), body});
  Client c(L"unused"); auto request = Request(); Error(error ? error : ERROR_INVALID_DATA, [&] { c.Transact(request); });
  Check(s.capacities.back() == 65536 - sizeof(DWORD), "body capacity allowed an extra header");
}
void OddBody() { MalformedBody({'x'}); }
void MissingTerminator() { MalformedBody(Bytes(L"status=x\n")); }
void MissingNull() { auto body = Bytes(L".\n"); body.resize(body.size() - 2); MalformedBody(body); }
void ExtraMessage() { auto body = Bytes(L".\n"); body.push_back('x'); body.push_back(0); MalformedBody(body); }
void OversizeBody() { MalformedBody(Bytes(L".\n"), ERROR_MORE_DATA); }
void CumulativeBudget() {
  Reset(); s.write_elapsed = 80; HeaderRead(ERROR_MORE_DATA, 15); Client c(L"unused", {100, 100, 100}); auto request = Request();
  Error(ERROR_TIMEOUT, [&] { c.Transact(request); });
  Check(s.waited == 5 && s.now == 100, "deadline reset between write/header/body");
}
void WriterOverflowNotSent() {
  Reset(); Client c(L"unused"); const std::wstring oversized(40000, L'x'); c << oversized.c_str(); auto request = Request();
  Error(ERROR_INVALID_DATA, [&] { c.Transact(request); }); Check(!s.writes, "oversized writer submitted data");
}
void NewRequestAfterFailureIsExplicit() {
  Reset(); Client c(L"unused", {100, 100, 100}); auto request = Request();
  Error(ERROR_TIMEOUT, [&] { c.Transact(request); });
  Error(ERROR_RETRY, [&] { c.Transact(request); });
  Check(s.opens == 1 && s.writes == 1, "cooldown retried a failed request");
  s.now += 2000; HeaderRead();
  Check(c.Transact(request) == 7 && s.writes == 2 && s.opens == 2, "explicit new request failed to reconnect");
}
void ShutdownReplyOrdering() {
  Reset();
  struct Connection {
    using ShutdownDeadline = weasel::PipeDeadline<Api>;
    std::vector<int> order;
    void Respond(DWORD, ShutdownDeadline& deadline) {
      Check(deadline.Remaining() == 2000, "shutdown budget missing");
      s.now += 1500; order.push_back(1);
    }
    bool WaitForPeerReceipt(ShutdownDeadline& deadline) {
      Check(deadline.Remaining() == 500, "shutdown budget restarted after write");
      order.push_back(2); return true;
    }
  } connection;
  Check(weasel::SendShutdownReply(connection, DWORD{0}, 2000), "receipt lost");
  connection.order.push_back(3); // caller can stop only now
  Check(connection.order == std::vector<int>({1, 2, 3}), "stop preceded reply/receipt");
}
void ShutdownBlockedWriteDeadline() {
  Reset(); s.write_error = ERROR_IO_PENDING;
  struct Connection {
    using ShutdownDeadline = weasel::PipeDeadline<Api>;
    bool receipt_called = false;
    void Respond(DWORD value, ShutdownDeadline& deadline) {
      const auto result = weasel::DeadlinePipeIo<Api>::Write(H(1), nullptr, deadline, &value, sizeof(value));
      if (result.error) throw result.error;
    }
    bool WaitForPeerReceipt(ShutdownDeadline&) { receipt_called = true; return true; }
  } connection;
  Error(ERROR_TIMEOUT, [&] { weasel::SendShutdownReply(connection, DWORD{0}, 100); });
  Check(s.now == 100 && !connection.receipt_called && s.cancels == 1 && s.completes == 1,
        "shutdown blocked write escaped shared deadline/drain");
}
void LostCancelReplyRoutesShiftUpToNewSession() {
  Reset(); Client client(L"unused", {100, 100, 100}); UINT session = 11;
  Header cancel{2, 0, session}; // synthetic idempotent prechain cancel
  Check(weasel::TrySessionPipeRequest(client, session, cancel) == 0 && session == 0 && !client.Connected(),
        "lost cancel reply retained old routable session");
  Header create{4, 0, 0};
  Check(weasel::TrySessionPipeRequest(client, session, create, true) == 0 && !session && s.writes == 1,
        "cooldown submitted create or retained session");
  s.now += 2000;
  client << L"action=session\nsession.client_app=fixture.exe\nsession.client_type=tsf\n.\n";
  DWORD new_id = 22; std::vector<char> reply(sizeof(new_id)); std::memcpy(reply.data(), &new_id, sizeof(new_id));
  s.reads.push_back({ERROR_SUCCESS, sizeof(new_id), reply});
  session = weasel::TrySessionPipeRequest(client, session, create, true);
  Check(session == new_id, "fresh session acknowledgement lost");
  Header shift_up{3, 0, session}; HeaderRead();
  weasel::TrySessionPipeRequest(client, session, shift_up);
  Check(s.requests.size() == 3 && s.requests[0].lparam == 11 && s.requests[1].lparam == 0 &&
        s.requests[2].lparam == 22 && s.requests[2].command == 3,
        "following key routed to old session or cancel replayed");
}
void QueueBody(const std::wstring& text) {
  HeaderRead(ERROR_MORE_DATA); auto body = Bytes(text);
  s.reads.push_back({ERROR_SUCCESS, static_cast<DWORD>(body.size()), body});
}
void WholeCallbackDoesNotStackManagementBudget() {
  Reset(); Client client(L"unused", {1500, 1500, 30000}); auto request = Request();
  const auto outer = client.PushRequestBudget(100);
  s.open_elapsed = 10; Check(client.Connect(), "callback connect failed");
  HeaderRead(ERROR_SUCCESS, 20); client.Transact(request); // Echo
  client << L"action=session\nsession.client_app=fixture.exe\nsession.client_type=tsf\n.\n";
  HeaderRead(ERROR_SUCCESS, 50); client.Transact(request, true); // StartSession
  HeaderRead(ERROR_SUCCESS, 15); client.Transact(request); // final Echo
  Error(ERROR_TIMEOUT, [&] { client.Transact(request); }); // key applied, reply withheld
  Check(s.now == 100 && s.waited == 5 && s.writes == 4 && s.opens == 1,
        "whole callback restarted local/management deadline");
  Check(client.Outcome() == weasel::PipeRequestOutcome::uncertain,
        "callback deadline replayed/lost uncertain classification");
  client.RestoreRequestBudget(outer);
}
void NestedDeadlineCannotExtend() {
  Reset(); Client client(L"unused", {1000, 1000, 30000}); auto request = Request();
  const auto outer = client.PushRequestBudget(100); s.now = 20;
  const auto nested = client.PushRequestBudget(500);
  Error(ERROR_TIMEOUT, [&] { client.Transact(request, true); });
  Check(s.now == 100 && s.waited == 80, "nested scope extended outer callback");
  client.RestoreRequestBudget(nested); client.RestoreRequestBudget(outer);
}
void NestedShortScopeRestoresAbsoluteOuter() {
  Reset(); Client client(L"unused", {1000, 1000, 30000}); auto request = Request();
  const auto outer = client.PushRequestBudget(100); s.now = 10;
  const auto nested = client.PushRequestBudget(20); s.now = 25;
  client.RestoreRequestBudget(nested);
  Error(ERROR_TIMEOUT, [&] { client.Transact(request); });
  Check(s.now == 100 && s.waited == 75, "scope exit reset relative allowance");
  client.RestoreRequestBudget(outer);
}
void ExpiredCallbackSubmitsNothing() {
  Reset(); Client client(L"unused"); UINT session = 11; auto request = Request();
  client.PushRequestBudget(10); s.now = 10;
  Check(weasel::TrySessionPipeRequest(client, session, request) == 0 && session == 0 &&
        !s.opens && !s.writes && client.Outcome() == weasel::PipeRequestOutcome::not_sent,
        "expired callback submitted or retained session");
}
void ScopeExitRestoresStandaloneManagementPolicy() {
  Reset(); Client client(L"unused", {1000, 1000, 30000}); auto request = Request();
  const auto outer = client.PushRequestBudget(10); HeaderRead(); client.Transact(request);
  s.now = 20; client.RestoreRequestBudget(outer);
  Error(ERROR_TIMEOUT, [&] { client.Transact(request, true); });
  Check(s.waited == 30000 && s.now == 30020, "outside maintenance retained expired callback");
}
void ControlReplyDoesNotReplacePendingNormal() {
  Reset(); Client client(L"unused"); auto request = Request();
  QueueBody(L"action=commit\ncommit=fixture-A\n.\n"); client.Transact(request);
  QueueBody(L"action=status\nstatus.ascii_mode=0\n.\n");
  client.Transact(request, false, true); // Caps control reply is intentionally discarded
  auto packet = client.TakeResponseData(); int consumed = 0;
  Check(packet.Read([&](LPWSTR body, DWORD) {
    ++consumed; return std::wstring(body) == L"action=commit\ncommit=fixture-A\n.\n";
  }), "control reply replaced pending normal commit");
  Check(!packet.Read([&](LPWSTR, DWORD) { ++consumed; return true; }) && consumed == 1,
        "owned response delivered twice");
}
void OwnedCommitSurvivesControlFaultRecoveryAndFollowingKey() {
  Reset(); Client client(L"unused", {100, 100, 100}); UINT session = 11; auto request = Request();
  QueueBody(L"action=commit\ncommit=fixture-A\n.\n"); client.Transact(request);
  auto delayed = client.TakeResponseData(); // capture before async RequestEditSession
  Check(weasel::TrySessionPipeRequest(client, session, request, false, true) == 0 && !session,
        "control fault retained routable old session");
  client.Disconnect(); s.now += 2000;
  QueueBody(L"action=status\nstatus.ascii_mode=0\n.\n"); client.Transact(request, true);
  QueueBody(L"action=commit\ncommit=fixture-B\n.\n"); client.Transact(request);
  auto following = client.TakeResponseData();
  Check(delayed.Read([](LPWSTR body, DWORD) { return std::wstring(body).find(L"fixture-A") != std::wstring::npos; }),
        "delayed normal commit changed across failure/disconnect/fresh session");
  Check(following.Read([](LPWSTR body, DWORD) { return std::wstring(body).find(L"fixture-B") != std::wstring::npos; }),
        "following normal commit replaced its predecessor ownership");
  Check(delayed.Empty() && following.Empty() && client.TakeResponseData().Empty(),
        "response remained replayable after move/consume");
}
void UnclaimedReplySurvivesControlFailureAndDisconnect() {
  Reset(); Client client(L"unused", {100, 100, 100}); UINT session = 11; auto request = Request();
  QueueBody(L"action=commit\ncommit=fixture-A\n.\n"); client.Transact(request);
  weasel::TrySessionPipeRequest(client, session, request, false, true);
  client.Disconnect(); auto delayed = client.TakeResponseData();
  Check(delayed.Read([](LPWSTR body, DWORD) { return std::wstring(body).find(L"fixture-A") != std::wstring::npos; }),
        "control error erased previously acknowledged unclaimed commit");
}
void ParserMutationCannotAlterOwnedPacket() {
  Reset(); Client client(L"unused"); auto request = Request();
  QueueBody(L"action=commit\ncommit=fixture-A\n.\n"); client.Transact(request);
  auto owned = client.TakeResponseData();
  QueueBody(L"action=commit\ncommit=fixture-B\n.\n"); client.Transact(request);
  std::function<bool(LPWSTR, UINT)> mutator = [](LPWSTR body, UINT) { body[0] = L'X'; return true; };
  Check(client.HandleResponseData(mutator), "legacy consume failed");
  Check(owned.Read([](LPWSTR body, DWORD) { return body[0] == L'a'; }), "parser mutation escaped owned packet");
}
void InvalidOwnedPacketRejected() {
  Error(ERROR_INVALID_DATA, [] { weasel::PipeResponseData invalid("x", 1); });
  Error(ERROR_INVALID_DATA, [] { weasel::PipeResponseData invalid(nullptr, 2); });
}
void DeadlineDuringSetupIsNotSubmitted() {
  Reset(); Client client(L"unused"); auto request = Request();
  client.PushRequestBudget(5); s.event_elapsed = 10;
  Error(ERROR_TIMEOUT, [&] { client.Transact(request); });
  Check(!s.writes && client.Outcome() == weasel::PipeRequestOutcome::not_sent,
        "expired event setup falsely classified/submitted a mutation");
}
void LegacyConsumeThenFailureCannotRecommit() {
  Reset(); Client client(L"unused", {100, 100, 100}); auto request = Request();
  QueueBody(L"action=commit\ncommit=fixture-A\n.\n"); client.Transact(request);
  int commits = 0;
  std::function<bool(LPWSTR, UINT)> handler = [&](LPWSTR body, UINT) {
    Check(std::wstring(body).find(L"fixture-A") != std::wstring::npos, "wrong legacy commit");
    ++commits; return true;
  };
  Check(client.HandleResponseData(handler), "first legacy commit missing");
  Error(ERROR_TIMEOUT, [&] { client.Transact(request); });
  Check(!client.HandleResponseData(handler) && commits == 1,
        "failed following key replayed previously consumed commit");
}
void RepeatedLegacyGetConsumesOnce() {
  Reset(); Client client(L"unused"); auto request = Request();
  QueueBody(L"action=commit\ncommit=fixture-A\n.\n"); client.Transact(request); int calls = 0;
  std::function<bool(LPWSTR, UINT)> handler = [&](LPWSTR, UINT) { ++calls; return true; };
  Check(client.HandleResponseData(handler) && !client.HandleResponseData(handler) && calls == 1 &&
        client.TakeResponseData().Empty(), "legacy Get left an already consumed packet replayable");
}
}  // namespace
int main() {
  try {
    BusyBudget(); NoServerNotSent(); LostReplyNoReplay(); BrokenWriteNoReplay(); PartialWrite(); ShortHeader();
    BodyRoundTripAndNoStaleData(); OddBody(); MissingTerminator(); MissingNull(); ExtraMessage(); OversizeBody();
    CumulativeBudget(); WriterOverflowNotSent(); NewRequestAfterFailureIsExplicit(); ShutdownReplyOrdering();
    ShutdownBlockedWriteDeadline();
    PendingResponseCompletes(); WaitFailureDrains();
    LostCancelReplyRoutesShiftUpToNewSession();
    WholeCallbackDoesNotStackManagementBudget(); NestedDeadlineCannotExtend();
    NestedShortScopeRestoresAbsoluteOuter(); ExpiredCallbackSubmitsNothing();
    ScopeExitRestoresStandaloneManagementPolicy(); ControlReplyDoesNotReplacePendingNormal();
    OwnedCommitSurvivesControlFaultRecoveryAndFollowingKey();
    UnclaimedReplySurvivesControlFailureAndDisconnect(); ParserMutationCannotAlterOwnedPacket();
    InvalidOwnedPacketRejected(); DeadlineDuringSetupIsNotSubmitted();
    LegacyConsumeThenFailureCannotRecommit(); RepeatedLegacyGetConsumesOnce();
    std::cout << "PASS: 33 recovery/deadline/frame/ownership policy cases; synthetic API only\n"; return 0;
  } catch (const std::exception& error) { std::cerr << "FAIL: " << error.what() << '\n'; }
    catch (DWORD error) { std::cerr << "FAIL: unexpected error " << error << '\n'; }
  return 1;
}
