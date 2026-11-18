#include "stdafx.h"

#ifdef WEASEL_RUST_TSF
#include "RustTsfClient.h"

namespace weasel {
struct RustBuffer {
  const wchar_t* data;
  size_t size;
};

struct RustReply {
  DWORD value;
  RustBuffer initial;
  RustBuffer body;
};

extern "C" {
RustTransport* weasel_tsf_new(const wchar_t* name, size_t nameLength,
                              const wchar_t* metadata, size_t metadataLength);
void weasel_tsf_prepare(RustTransport* client);
void weasel_tsf_notify(const RustTransport* client, DWORD command, DWORD parameter);
DWORD weasel_tsf_request(RustTransport* client, DWORD command, DWORD parameter,
                         DWORD budget, RustReply* reply);
void weasel_tsf_end(RustTransport* client);
void weasel_tsf_delete(RustTransport* client);
void weasel_tsf_free_buffer(RustBuffer buffer);
}

RustTsfClient::RustTsfClient() {
  wchar_t executable[MAX_PATH] = {};
  GetModuleFileNameW(nullptr, executable, ARRAYSIZE(executable));
  std::wstring name(executable);
  const auto slash = name.find_last_of(L"\\/");
  if (slash != std::wstring::npos)
    name.erase(0, slash + 1);
  for (auto& ch : name)
    ch = ::towlower(ch);
  const std::wstring metadata = L"action=session\nsession.client_app=" + name +
      L"\nsession.client_type=tsf\n.\n";
  const auto pipe = GetPipeName();
  client_ = weasel_tsf_new(pipe.c_str(), pipe.size() + 1, metadata.c_str(),
                           metadata.size() + 1);
}

RustTsfClient::~RustTsfClient() { weasel_tsf_delete(client_); }

void RustTsfClient::Prepare() { weasel_tsf_prepare(client_); }

void RustTsfClient::EndSession() {
  weasel_tsf_end(client_);
  initial_ = {};
  response_ = {};
}

bool RustTsfClient::Ask(WEASEL_IPC_COMMAND command, DWORD parameter) {
  struct ReplyOwner {
    RustReply reply = {};
    ~ReplyOwner() {
      weasel_tsf_free_buffer(reply.initial);
      weasel_tsf_free_buffer(reply.body);
    }
  } result;
  const DWORD outcome = weasel_tsf_request(client_, command, parameter,
                                           Client::InputBudgetMs, &result.reply);
  if (outcome == 2)
    return command == WEASEL_IPC_PROCESS_KEY_EVENT;
  if (outcome == 0)
    return false;
  const RustReply& reply = result.reply;
  if (reply.initial.size)
    initial_ = PipeResponseData(reply.initial.data, reply.initial.size * sizeof(wchar_t));
  response_ = PipeResponseData(reply.body.data, reply.body.size * sizeof(wchar_t));
  return reply.value != 0;
}

bool RustTsfClient::ProcessKeyEvent(const KeyEvent& event) {
  return Ask(WEASEL_IPC_PROCESS_KEY_EVENT, event);
}

void RustTsfClient::ProcessControlKeyEvent(const KeyEvent& event) {
  weasel_tsf_notify(client_, WEASEL_IPC_PROCESS_KEY_EVENT, event);
}

void RustTsfClient::FocusIn() { weasel_tsf_notify(client_, WEASEL_IPC_FOCUS_IN, 0); }
void RustTsfClient::FocusOut() { weasel_tsf_notify(client_, WEASEL_IPC_FOCUS_OUT, 0); }
void RustTsfClient::ClearComposition() { weasel_tsf_notify(client_, WEASEL_IPC_CLEAR_COMPOSITION, 0); }
void RustTsfClient::TrayCommand(UINT menuId) { weasel_tsf_notify(client_, WEASEL_IPC_TRAY_COMMAND, menuId); }

void RustTsfClient::UpdateInputPosition(const RECT& rect) {
  const LONG height = rect.bottom - rect.top;
  const int shift = height >= 128 || rect.left < -2048 || rect.left >= 2048 ||
                    rect.top < -2048 || rect.top >= 2048;
  const DWORD packed = (static_cast<DWORD>(shift) << 31) |
      ((max(0, min(127, height >> shift)) & 0x7f) << 24) |
      ((max(-2048, min(2047, rect.top >> shift)) & 0xfff) << 12) |
      (max(-2048, min(2047, rect.left >> shift)) & 0xfff);
  weasel_tsf_notify(client_, WEASEL_IPC_UPDATE_INPUT_POS, packed);
}

bool RustTsfClient::SelectCandidateOnCurrentPage(size_t index) {
  return Ask(WEASEL_IPC_SELECT_CANDIDATE_ON_CURRENT_PAGE, static_cast<DWORD>(index));
}

bool RustTsfClient::HighlightCandidateOnCurrentPage(size_t index) {
  return Ask(WEASEL_IPC_HIGHLIGHT_CANDIDATE_ON_CURRENT_PAGE, static_cast<DWORD>(index));
}

bool RustTsfClient::ChangePage(bool backward) {
  return Ask(WEASEL_IPC_CHANGE_PAGE, backward);
}
}  // namespace weasel
#endif
