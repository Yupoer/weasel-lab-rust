#pragma once
#include <CancellablePipeIo.h>
#include <algorithm>
#include <cstdint>

namespace weasel {
struct Win32DeadlinePipeIo : Win32PipeIo {
  static ULONGLONG Now() { return ::GetTickCount64(); }
  static DWORD WaitReady(HANDLE stop, HANDLE ready, DWORD timeout) {
    if (stop) {
      const HANDLE events[] = {stop, ready};
      return ::WaitForMultipleObjects(2, events, FALSE, timeout);
    }
    const DWORD result = ::WaitForSingleObject(ready, timeout);
    return result == WAIT_OBJECT_0 ? WAIT_OBJECT_0 + 1 : result;
  }
  static HANDLE Open(const wchar_t* name) {
    return ::CreateFileW(name, GENERIC_READ | GENERIC_WRITE, 0, nullptr,
                          OPEN_EXISTING, FILE_FLAG_OVERLAPPED, nullptr);
  }
  static BOOL BusyWait(const wchar_t* name, DWORD timeout) {
    return ::WaitNamedPipeW(name, timeout);
  }
  static BOOL MessageMode(HANDLE pipe) {
    DWORD mode = PIPE_READMODE_MESSAGE;
    return ::SetNamedPipeHandleState(pipe, &mode, nullptr, nullptr);
  }
};

template <class Api = Win32DeadlinePipeIo>
class PipeDeadline {
 public:
  explicit PipeDeadline(DWORD budget, ULONGLONG outer_end = ~ULONGLONG{0})
      : end_((std::min)(Api::Now() + budget, outer_end)) {}
  DWORD Remaining() const {
    const auto now = Api::Now();
    return now >= end_ ? 0 : static_cast<DWORD>((std::min)(end_ - now,
                                                        ULONGLONG(MAXDWORD - 1)));
  }
 private:
  ULONGLONG end_;
};

template <class Api = Win32DeadlinePipeIo>
class DeadlinePipeIo {
 public:
  template <class Start>
  static PipeIoResult Run(HANDLE pipe, HANDLE stop, PipeDeadline<Api>& deadline,
                          Start&& start) {
    if (stop) {
      const auto stopped = Api::Stopped(stop);
      if (stopped == WAIT_OBJECT_0) return {0, ERROR_OPERATION_ABORTED};
      if (stopped == WAIT_FAILED) return {0, Api::Error()};
    }
    if (!deadline.Remaining()) return {0, ERROR_TIMEOUT};
    struct Operation {
      OVERLAPPED value{};
      Operation() { value.hEvent = Api::Event(); if (!value.hEvent) throw Api::Error(); }
      ~Operation() { Api::Close(value.hEvent); }
    } operation;
    if (!deadline.Remaining()) return {0, ERROR_TIMEOUT};
    DWORD bytes = 0;
    if (start(&operation.value, &bytes)) return {bytes, ERROR_SUCCESS};
    const DWORD error = Api::Error();
    if (error == ERROR_MORE_DATA) {
      // An overlapped ReadFile that completes immediately with a partial
      // message leaves *bytes unset; only the OVERLAPPED holds the length.
      Api::Complete(pipe, &operation.value, &bytes, FALSE);
      return {bytes, ERROR_MORE_DATA};
    }
    if (error != ERROR_IO_PENDING) return {bytes, error};
    const DWORD wake = Api::WaitReady(stop, operation.value.hEvent, deadline.Remaining());
    if (wake != WAIT_OBJECT_0 + 1) {
      const DWORD failure = wake == WAIT_TIMEOUT ? ERROR_TIMEOUT
          : wake == WAIT_FAILED ? Api::Error() : ERROR_OPERATION_ABORTED;
      Api::Cancel(pipe, &operation.value);
      // Cancellation completion is required before freeing OVERLAPPED/buffer.
      // A broken kernel driver can exceed the policy budget during this drain;
      // do not claim a hard real-time bound or detach/free pending storage.
      Api::Complete(pipe, &operation.value, &bytes, TRUE);
      return {bytes, failure};
    }
    if (!Api::Complete(pipe, &operation.value, &bytes, FALSE)) return {bytes, Api::Error()};
    return {bytes, ERROR_SUCCESS};
  }
  static PipeIoResult Read(HANDLE pipe, HANDLE stop, PipeDeadline<Api>& deadline,
                           void* data, DWORD capacity) {
    return Run(pipe, stop, deadline, [=](OVERLAPPED* op, DWORD* bytes) {
      return Api::Read(pipe, data, capacity, bytes, op);
    });
  }
  static PipeIoResult Write(HANDLE pipe, HANDLE stop, PipeDeadline<Api>& deadline,
                            const void* data, DWORD size) {
    return Run(pipe, stop, deadline, [=](OVERLAPPED* op, DWORD* bytes) {
      return Api::Write(pipe, data, size, bytes, op);
    });
  }
};
}  // namespace weasel
