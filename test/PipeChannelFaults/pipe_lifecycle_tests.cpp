// Deterministic lifecycle policy tests only. No thread, event or pipe is
// created: the template APIs below replace the transport and thread waits.
#include <CancellablePipeIo.h>
#include <PipeThreadDrain.h>
#include <algorithm>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
HANDLE Handle(int value) {
  return reinterpret_cast<HANDLE>(static_cast<INT_PTR>(value));
}
void Check(bool value, const char* message) {
  if (!value) throw std::runtime_error(message);
}
struct State {
  DWORD stopped = WAIT_TIMEOUT;
  BOOL submitted = FALSE;
  DWORD start_error = ERROR_IO_PENDING;
  DWORD start_bytes = 0;
  DWORD wake = WAIT_OBJECT_0 + 1;
  BOOL completed = TRUE;
  DWORD complete_error = ERROR_SUCCESS;
  DWORD complete_bytes = 4;
  DWORD last_error = ERROR_SUCCESS;
  int starts = 0;
  int events = 0;
  int waits = 0;
  int cancels = 0;
  int completions = 0;
  bool waited_for_completion = false;
  std::vector<std::string> order;
} state;
struct FakeIo {
  static HANDLE Event() { ++state.events; return Handle(3); }
  static void Close(HANDLE) { state.order.push_back("close"); }
  static DWORD Error() { return state.last_error; }
  static DWORD Stopped(HANDLE) { return state.stopped; }
  static DWORD Wait(HANDLE, HANDLE) {
    ++state.waits;
    if (state.wake == WAIT_FAILED) state.last_error = ERROR_INVALID_HANDLE;
    return state.wake;
  }
  static BOOL Complete(HANDLE, OVERLAPPED*, DWORD* bytes, BOOL wait) {
    ++state.completions;
    state.waited_for_completion = wait != FALSE;
    state.order.push_back("complete");
    *bytes = state.complete_bytes;
    state.last_error = state.complete_error;
    return state.completed;
  }
  static void Cancel(HANDLE, OVERLAPPED*) {
    ++state.cancels;
    state.order.push_back("cancel");
    state.last_error = ERROR_NOT_FOUND;  // completion may have won the race
  }
  static BOOL Start(DWORD* bytes) {
    ++state.starts;
    *bytes = state.start_bytes;
    state.last_error = state.start_error;
    return state.submitted;
  }
  static BOOL Connect(HANDLE, OVERLAPPED*, DWORD* bytes) { return Start(bytes); }
  static BOOL Read(HANDLE, void*, DWORD, DWORD* bytes, OVERLAPPED*) { return Start(bytes); }
  static BOOL Write(HANDLE, const void*, DWORD, DWORD* bytes, OVERLAPPED*) { return Start(bytes); }
};
using Io = weasel::CancellablePipeIo<FakeIo>;
void Reset() { state = State{}; }
weasel::PipeIoResult Read() {
  DWORD data = 0;
  return Io::Read(Handle(1), Handle(2), &data, sizeof(data));
}
void StopBeforeSubmit() {
  Reset(); state.stopped = WAIT_OBJECT_0;
  Check(Read().error == ERROR_OPERATION_ABORTED, "stopped request not aborted");
  Check(state.starts == 0 && state.events == 0, "stopped request submitted I/O");
}
void ImmediateCompletion() {
  Reset(); state.submitted = TRUE; state.start_bytes = 4;
  const auto result = Read();
  Check(result.error == ERROR_SUCCESS && result.bytes == 4, "immediate result changed");
  Check(state.waits == 0 && state.completions == 0, "immediate I/O unnecessarily awaited");
  Check(state.order == std::vector<std::string>{"close"}, "event not closed exactly once");
}
void EarlyConnect() {
  Reset(); state.start_error = ERROR_PIPE_CONNECTED;
  Check(Io::Connect(Handle(1), Handle(2)).error == ERROR_SUCCESS, "early connection rejected");
}
void PendingCompletion() {
  Reset();
  const auto result = Read();
  Check(result.error == ERROR_SUCCESS && result.bytes == 4, "pending result changed");
  Check(state.waits == 1 && state.completions == 1 && !state.waited_for_completion,
        "signalled operation completion not observed");
}
void CancelAndDrainBeforeFree() {
  Reset(); state.wake = WAIT_OBJECT_0;
  state.completed = FALSE; state.complete_error = ERROR_OPERATION_ABORTED;
  Check(Read().error == ERROR_OPERATION_ABORTED, "cancel not reported");
  Check(state.waited_for_completion, "cancelled I/O storage freed before completion wait");
  Check(state.order == std::vector<std::string>{"cancel", "complete", "close"},
        "cancellation/drain/event lifetime order changed");
}
void CompletionWinsCancellationRace() {
  Reset(); state.wake = WAIT_OBJECT_0;
  Check(Read().error == ERROR_OPERATION_ABORTED,
        "stop race allowed a newly completed request to dispatch");
  Check(state.cancels == 1 && state.completions == 1 && state.waited_for_completion,
        "completion/cancel race skipped drain");
}
void WaitErrorStillDrains() {
  Reset(); state.wake = WAIT_FAILED;
  Check(Read().error == ERROR_INVALID_HANDLE, "wait failure overwritten by cancellation");
  Check(state.cancels == 1 && state.waited_for_completion, "wait failure leaked pending I/O");
}
void ImmediateMoreData() {
  // Win32: an immediate overlapped ERROR_MORE_DATA leaves *bytes at 0; the
  // completed OVERLAPPED (GetOverlappedResult) reports the header length.
  Reset(); state.start_error = ERROR_MORE_DATA; state.start_bytes = 0;
  state.completed = FALSE; state.complete_error = ERROR_MORE_DATA;
  state.complete_bytes = 12;
  const auto result = Read();
  Check(result.error == ERROR_MORE_DATA && result.bytes == 12, "header remainder status lost");
  Check(state.waits == 0 && state.completions == 1 && !state.waited_for_completion,
        "immediate more-data length not taken from completed operation");
}
void PendingMoreData() {
  Reset(); state.completed = FALSE; state.complete_error = ERROR_MORE_DATA;
  state.complete_bytes = 12;
  const auto result = Read();
  Check(result.error == ERROR_MORE_DATA && result.bytes == 12, "pending remainder status lost");
}
void FailedWriteDoesNotReplay() {
  Reset(); state.start_error = ERROR_BROKEN_PIPE;
  DWORD data = 1;
  const auto result = Io::Write(Handle(1), Handle(2), &data, sizeof(data));
  Check(result.error == ERROR_BROKEN_PIPE && state.starts == 1,
        "failed write was retried/replayed");
}
void PendingWriteIsCancellable() {
  Reset(); state.wake = WAIT_OBJECT_0;
  DWORD data = 1;
  Check(Io::Write(Handle(1), Handle(2), &data, sizeof(data)).error == ERROR_OPERATION_ABORTED,
        "write ignored stop");
  Check(state.cancels == 1 && state.waited_for_completion, "write cancellation not drained");
}
struct FakeThread {
  bool joined = false;
  bool joinable() const { return !joined; }
  HANDLE native_handle() { return Handle(4); }
  void join() { joined = true; state.order.push_back("join"); }
};
struct FakeThreadWait {
  static DWORD Wait(HANDLE) {
    state.order.push_back("wait");
    return ++state.waits == 1 ? WAIT_OBJECT_0 + 1 : WAIT_OBJECT_0;
  }
  static void PumpSentMessages() { state.order.push_back("pump-sent"); }
  static void FailedWaitPause() { throw std::runtime_error("unexpected wait failure"); }
};
void UiDrainPumpsBeforeJoin() {
  Reset(); FakeThread worker;
  weasel::DrainPipeThread<FakeThreadWait>(worker);
  Check(worker.joined, "worker detached or left unjoined");
  Check(state.order == std::vector<std::string>{"wait", "pump-sent", "wait", "join"},
        "UI synchronous messages not serviced before join");
  weasel::DrainPipeThread<FakeThreadWait>(worker);
  Check(state.waits == 2, "second drain attempted to join again");
}
}  // namespace

int main() {
  try {
    StopBeforeSubmit(); ImmediateCompletion(); EarlyConnect(); PendingCompletion();
    CancelAndDrainBeforeFree(); CompletionWinsCancellationRace(); WaitErrorStillDrains();
    ImmediateMoreData(); PendingMoreData(); FailedWriteDoesNotReplay();
    PendingWriteIsCancellable(); UiDrainPumpsBeforeJoin();
    std::cout << "PASS: 12 lifecycle policy cases; fake I/O and fake thread waits only\n";
    return 0;
  } catch (const std::exception& error) {
    std::cerr << "FAIL: " << error.what() << '\n';
    return 1;
  }
}
