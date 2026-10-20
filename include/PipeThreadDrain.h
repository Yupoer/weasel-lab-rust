#pragma once
#include <windows.h>
#include <thread>

namespace weasel {

struct Win32PipeThreadWait {
  static DWORD Wait(HANDLE thread) {
    return ::MsgWaitForMultipleObjectsEx(1, &thread, INFINITE, QS_SENDMESSAGE,
                                         MWMO_INPUTAVAILABLE);
  }
  static void PumpSentMessages() {
    // PeekMessage dispatches pending nonqueued SendMessage calls. Do not
    // dispatch queued commands, timers, input or WM_QUIT during shutdown.
    MSG message;
    ::PeekMessage(&message, nullptr, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
  }
  static void FailedWaitPause() { ::Sleep(1); }
};

template <class Api = Win32PipeThreadWait, class Thread>
void DrainPipeThread(Thread& thread) {
  if (!thread.joinable()) return;
  for (;;) {
    const DWORD result = Api::Wait(thread.native_handle());
    if (result == WAIT_OBJECT_0) break;
    Api::PumpSentMessages();
    // A valid owned thread HANDLE should not fail. Preserve its owner and
    // continue pumping rather than detach/free captured state on wait error.
    if (result == WAIT_FAILED) Api::FailedWaitPause();
  }
  thread.join();
}

}  // namespace weasel
