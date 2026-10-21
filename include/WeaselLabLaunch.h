#pragma once
#include <windows.h>
#include <shellapi.h>
#include <memory>
#include <string>
#include <WeaselLabPaths.h>

namespace weasel_lab {
struct LaunchRequest {
  HMODULE module;
  HANDLE startup_gate;
  std::wstring directory;
};

inline DWORD WINAPI LaunchWorker(void* opaque) {
  HMODULE module = nullptr;
  DWORD status = ERROR_GEN_FAILURE;
  {
    // Finish every C++ destructor before the atomic module-release/thread-exit.
    std::unique_ptr<LaunchRequest> request(static_cast<LaunchRequest*>(opaque));
    module = request->module;
    try {
      if (IsOwnedLabInstallDirectory(std::filesystem::path(request->directory))) {
        const auto helper = request->directory + L"\\start_service.bat";
        const auto result = reinterpret_cast<INT_PTR>(ShellExecuteW(
            nullptr, L"open", helper.c_str(), nullptr,
            request->directory.c_str(), SW_HIDE));
        status = result > 32 ? ERROR_SUCCESS : ERROR_GEN_FAILURE;
      }
    } catch (...) {
      status = ERROR_GEN_FAILURE;
    }
    ReleaseSemaphore(request->startup_gate, 1, nullptr);
    CloseHandle(request->startup_gate);
  }
  // Separate FreeLibrary + return/ExitThread would race DLL unmapping.
  FreeLibraryAndExitThread(module, status);
}

inline bool LaunchOwnedServer(const std::wstring& directory) {
  if (!IsOwnedLabInstallDirectory(std::filesystem::path(directory))) return false;
  HANDLE gate = CreateSemaphoreW(nullptr, 1, 1, L"Local\\WeaselLabStartupGate");
  if (!gate) return false;
  if (WaitForSingleObject(gate, 0) != WAIT_OBJECT_0) {
    CloseHandle(gate);
    return false;
  }
  HMODULE module = nullptr;
  // FROM_ADDRESS increments a normal loader reference, not a permanent PIN.
  if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                         reinterpret_cast<LPCWSTR>(&LaunchWorker), &module)) {
    ReleaseSemaphore(gate, 1, nullptr);
    CloseHandle(gate);
    return false;
  }
  LaunchRequest* request = nullptr;
  try {
    request = new LaunchRequest{module, gate, directory};
  } catch (...) {
    ReleaseSemaphore(gate, 1, nullptr);
    CloseHandle(gate);
    FreeLibrary(module);
    return false;
  }
  HANDLE thread = CreateThread(nullptr, 0, &LaunchWorker, request, 0, nullptr);
  if (!thread) {
    delete request;
    ReleaseSemaphore(gate, 1, nullptr);
    CloseHandle(gate);
    FreeLibrary(module);
    return false;
  }
  CloseHandle(thread);
  return true;
}
}  // namespace weasel_lab
