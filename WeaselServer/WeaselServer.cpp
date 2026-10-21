// WeaselServer.cpp : main source file for WeaselLabServer.exe
//
//	WTL MessageLoop 封装了消息循环. 实现了 getmessage/dispatchmessage....

#include "stdafx.h"
#include "resource.h"
#include "WeaselService.h"
#include <WeaselIPC.h>
#include <WeaselUI.h>
#include <RimeWithWeasel.h>
#include <WeaselUtility.h>
#include <winsparkle.h>
#include <functional>
#include <ShellScalingApi.h>
#include <WinUser.h>
#include <memory>
#include <WeaselLabMarker.h>
#include <atlstr.h>
#pragma comment(lib, "Shcore.lib")
CAppModule _Module;

namespace {
struct StartupCleanup {
  bool com_initialized = false;
  bool module_initialized = false;
  ~StartupCleanup() noexcept {
    if (module_initialized) _Module.Term();
    if (com_initialized) ::CoUninitialize();
  }
};

void ReportLabStartupFailure(const weasel_lab::MarkerResult* marker) noexcept {
  // Only our fixed path/marker diagnostics may reach the log. Never log an
  // arbitrary exception message that could contain dictionary/input content.
  OutputDebugStringA("Weasel Lab startup failed.\r\n");
  try {
    const std::string detail = marker
        ? std::string("ownership marker stage=") +
              weasel_lab::MarkerStageName(marker->stage) +
              " error=" + std::to_string(marker->error)
        : "unhandled C++ startup exception";
    const std::string line = "Weasel Lab startup failed: " + detail + "\r\n";
    OutputDebugStringA(line.c_str());
    const auto path = WeaselLogPath() / L"startup-error.log";
    const HANDLE file = CreateFileW(path.c_str(), FILE_APPEND_DATA,
                                   FILE_SHARE_READ, nullptr, OPEN_ALWAYS,
                                   FILE_ATTRIBUTE_NORMAL |
                                       FILE_FLAG_OPEN_REPARSE_POINT,
                                   nullptr);
    if (file == INVALID_HANDLE_VALUE) return;
    BY_HANDLE_FILE_INFORMATION info{};
    if (GetFileType(file) == FILE_TYPE_DISK &&
        GetFileInformationByHandle(file, &info) &&
        !(info.dwFileAttributes &
          (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) {
      DWORD written = 0;
      WriteFile(file, line.data(), static_cast<DWORD>(line.size()), &written,
                nullptr);
    }
    CloseHandle(file);
  } catch (...) {
    // OutputDebugString above still identifies a failed startup if logging is
    // unavailable. No alternate data root, repair, restart or policy change.
  }
}
}  // namespace

static int RunServer(HINSTANCE hInstance,
                     HINSTANCE /*hPrevInstance*/,
                     LPTSTR lpstrCmdLine,
                     int nCmdShow) {
  StartupCleanup cleanup;
  LANGID langId = get_language_id();
  SetThreadUILanguage(langId);
  SetThreadLocale(langId);

  if (!IsWindowsBlueOrLaterEx()) {
    CString info, cap;
    info.LoadStringW(IDS_STR_SYSTEM_VERSION_WARNING);
    cap.LoadStringW(IDS_STR_SYSTEM_VERSION_WARNING_CAPTION);
    MessageBoxExW(NULL, info, cap, MB_ICONERROR, langId);
    return 0;
  }
  SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);

  // 防止服务进程开启输入法
  ImmDisableIME(-1);

  WCHAR user_name[20] = {0};
  DWORD size = _countof(user_name);
  GetUserName(user_name, &size);
  if (!_wcsicmp(user_name, L"SYSTEM")) {
    return 1;
  }

  HRESULT hRes = ::CoInitialize(NULL);
  cleanup.com_initialized = SUCCEEDED(hRes);
  // If you are running on NT 4.0 or higher you can use the following call
  // instead to make the EXE free threaded. This means that calls come in on a
  // random RPC thread.
  // HRESULT hRes = ::CoInitializeEx(NULL, COINIT_MULTITHREADED);
  ATLASSERT(SUCCEEDED(hRes));

  // this resolves ATL window thunking problem when Microsoft Layer for Unicode
  // (MSLU) is used
  ::DefWindowProc(NULL, 0, 0, 0L);

  AtlInitCommonControls(
      ICC_BAR_CLASSES);  // add flags to support other controls

  hRes = _Module.Init(NULL, hInstance);
  cleanup.module_initialized = SUCCEEDED(hRes);
  ATLASSERT(SUCCEEDED(hRes));

  if (!wcscmp(L"/userdir", lpstrCmdLine)) {
    CreateDirectory(WeaselUserDataPath().c_str(), NULL);
    WeaselServerApp::explore(WeaselUserDataPath());
    return 0;
  }
  if (!wcscmp(L"/weaseldir", lpstrCmdLine)) {
    WeaselServerApp::explore(WeaselServerApp::install_dir());
    return 0;
  }
  if (!wcscmp(L"/ascii", lpstrCmdLine) || !wcscmp(L"/nascii", lpstrCmdLine)) {
    weasel::Client client;
    bool ascii = !wcscmp(L"/ascii", lpstrCmdLine);
    if (client.Connect())  // try to connect to running server
    {
      if (ascii)
        client.TrayCommand(ID_WEASELTRAY_ENABLE_ASCII);
      else
        client.TrayCommand(ID_WEASELTRAY_DISABLE_ASCII);
    }
    return 0;
  }

  // command line option /q stops the running server
  bool quit = !wcscmp(L"/q", lpstrCmdLine) || !wcscmp(L"/quit", lpstrCmdLine);
  // restart if already running
  {
    weasel::Client client;
    if (client.Connect())  // try to connect to running server
    {
      client.ShutdownServer();
      if (quit)
        return 0;
      int retry = 0;
      while (client.Connect() && retry < 10) {
        client.ShutdownServer();
        retry++;
        Sleep(50);
      }
      if (retry >= 10)
        return 0;
    } else if (quit)
      return 0;
  }

  bool check_updates = !wcscmp(L"/update", lpstrCmdLine);
  if (check_updates) {
    WeaselServerApp::check_update();
  }

  CreateDirectory(WeaselUserDataPath().c_str(), NULL);

  int nRet = 0;
  try {
    WeaselServerApp app;
    RegisterApplicationRestart(NULL, 0);
    nRet = app.Run();
  } catch (const weasel_lab::MarkerError& error) {
    ReportLabStartupFailure(&error.result());
    nRet = -1;
  } catch (...) {
    ReportLabStartupFailure(nullptr);
    nRet = -1;
  }

  return nRet;
}

int WINAPI _tWinMain(HINSTANCE hInstance, HINSTANCE previous,
                    LPTSTR command_line, int show) {
  // Path ownership validation and all command-line branches are inside this
  // boundary; a rejected Lab path must fail closed without calling terminate.
  try {
    return RunServer(hInstance, previous, command_line, show);
  } catch (const weasel_lab::MarkerError& error) {
    ReportLabStartupFailure(&error.result());
  } catch (...) {
    ReportLabStartupFailure(nullptr);
  }
  return -1;
}
