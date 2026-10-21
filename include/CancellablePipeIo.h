#pragma once
#include <windows.h>
#include <utility>

namespace weasel {

// Only server-side handles created with FILE_FLAG_OVERLAPPED use this API.
// The client transport and wire format are unchanged. Each invocation owns
// its OVERLAPPED/event until completion, including cancellation completion.
struct Win32PipeIo {
  static HANDLE Event() { return ::CreateEventW(nullptr, TRUE, FALSE, nullptr); }
  static void Close(HANDLE handle) { ::CloseHandle(handle); }
  static DWORD Error() { return ::GetLastError(); }
  static DWORD Stopped(HANDLE stop) { return ::WaitForSingleObject(stop, 0); }
  static DWORD Wait(HANDLE stop, HANDLE ready) {
    const HANDLE handles[] = {stop, ready};
    return ::WaitForMultipleObjects(2, handles, FALSE, INFINITE);
  }
  static BOOL Complete(HANDLE pipe, OVERLAPPED* operation, DWORD* bytes, BOOL wait) {
    return ::GetOverlappedResult(pipe, operation, bytes, wait);
  }
  static void Cancel(HANDLE pipe, OVERLAPPED* operation) {
    // ERROR_NOT_FOUND is a legal completion/cancellation race. In all cases
    // Complete(..., TRUE) below observes completion before storage is freed.
    ::CancelIoEx(pipe, operation);
  }
  static BOOL Connect(HANDLE pipe, OVERLAPPED* operation, DWORD*) {
    return ::ConnectNamedPipe(pipe, operation);
  }
  static BOOL Read(HANDLE pipe, void* data, DWORD capacity, DWORD* bytes,
                   OVERLAPPED* operation) {
    return ::ReadFile(pipe, data, capacity, bytes, operation);
  }
  static BOOL Write(HANDLE pipe, const void* data, DWORD size, DWORD* bytes,
                    OVERLAPPED* operation) {
    return ::WriteFile(pipe, data, size, bytes, operation);
  }
};

struct PipeIoResult {
  DWORD bytes;
  DWORD error;
};

template <class Api = Win32PipeIo>
class CancellablePipeIo {
 public:
  template <typename Start>
  static PipeIoResult Run(HANDLE pipe, HANDLE stop, Start&& start) {
    const DWORD stopped = Api::Stopped(stop);
    if (stopped == WAIT_OBJECT_0) return {0, ERROR_OPERATION_ABORTED};
    if (stopped == WAIT_FAILED) return {0, Api::Error()};

    struct Operation {
      OVERLAPPED overlapped{};
      Operation() {
        overlapped.hEvent = Api::Event();
        if (!overlapped.hEvent) throw Api::Error();
      }
      ~Operation() { Api::Close(overlapped.hEvent); }
    } operation;
    DWORD bytes = 0;
    if (start(&operation.overlapped, &bytes)) return {bytes, ERROR_SUCCESS};
    const DWORD error = Api::Error();
    if (error == ERROR_MORE_DATA) {
      // An overlapped ReadFile that completes immediately with a partial
      // message leaves *bytes unset; only the OVERLAPPED holds the length.
      Api::Complete(pipe, &operation.overlapped, &bytes, FALSE);
      return {bytes, ERROR_MORE_DATA};
    }
    if (error != ERROR_IO_PENDING) return {bytes, error};

    const DWORD wake = Api::Wait(stop, operation.overlapped.hEvent);
    if (wake != WAIT_OBJECT_0 + 1) {
      const DWORD failure = wake == WAIT_FAILED ? Api::Error()
                                               : ERROR_OPERATION_ABORTED;
      Api::Cancel(pipe, &operation.overlapped);
      // Cancellation is a request, not completion. Never abandon the stack
      // OVERLAPPED or the caller's buffer while the kernel can still use it.
      Api::Complete(pipe, &operation.overlapped, &bytes, TRUE);
      return {bytes, failure};
    }
    if (!Api::Complete(pipe, &operation.overlapped, &bytes, FALSE))
      return {bytes, Api::Error()};
    return {bytes, ERROR_SUCCESS};
  }

  static PipeIoResult Connect(HANDLE pipe, HANDLE stop) {
    auto result = Run(pipe, stop, [pipe](OVERLAPPED* operation, DWORD* bytes) {
      return Api::Connect(pipe, operation, bytes);
    });
    if (result.error == ERROR_PIPE_CONNECTED) result.error = ERROR_SUCCESS;
    return result;
  }
  static PipeIoResult Read(HANDLE pipe, HANDLE stop, void* data, DWORD capacity) {
    return Run(pipe, stop, [=](OVERLAPPED* operation, DWORD* bytes) {
      return Api::Read(pipe, data, capacity, bytes, operation);
    });
  }
  static PipeIoResult Write(HANDLE pipe, HANDLE stop, const void* data, DWORD size) {
    return Run(pipe, stop, [=](OVERLAPPED* operation, DWORD* bytes) {
      return Api::Write(pipe, data, size, bytes, operation);
    });
  }
};

}  // namespace weasel
