#pragma once

#include <WeaselIPC.h>

namespace weasel {
struct RustTransport;

class RustTsfClient {
 public:
  RustTsfClient();
  ~RustTsfClient();
  RustTsfClient(const RustTsfClient&) = delete;
  RustTsfClient& operator=(const RustTsfClient&) = delete;

  void Prepare();
  void EndSession();
  bool ProcessKeyEvent(KeyEvent const& event);
  void ProcessControlKeyEvent(KeyEvent const& event);
  void FocusIn();
  void FocusOut();
  void ClearComposition();
  void UpdateInputPosition(RECT const& rect);
  void TrayCommand(UINT menuId);
  bool SelectCandidateOnCurrentPage(size_t index);
  bool HighlightCandidateOnCurrentPage(size_t index);
  bool ChangePage(bool backward);

  PipeResponseData TakeInitialResponseData() { return std::move(initial_); }
  PipeResponseData TakeResponseData() { return std::move(response_); }
  bool GetResponseData(const ResponseHandler& handler) {
    return response_.Read(handler);
  }

 private:
  bool Ask(WEASEL_IPC_COMMAND command, DWORD parameter);
  RustTransport* client_;
  PipeResponseData initial_;
  PipeResponseData response_;
};
}  // namespace weasel
