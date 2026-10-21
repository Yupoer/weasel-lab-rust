#pragma once
#include <windows.h>
#include <cstring>
#include <functional>
#include <utility>
#include <vector>

namespace weasel {
// Owned response snapshot. Move it into the edit-session/context that will
// consume it BEFORE requesting an asynchronous TSF edit. No channel pointer
// or mutable wire buffer is retained. Read consumes the packet once.
class PipeResponseData {
 public:
  PipeResponseData() = default;
  PipeResponseData(const void* bytes, size_t count) {
    if (count % sizeof(wchar_t) || (count && !bytes)) throw DWORD(ERROR_INVALID_DATA);
    data_.resize(count / sizeof(wchar_t));
    if (count) std::memcpy(data_.data(), bytes, count);
  }
  PipeResponseData(PipeResponseData&&) = default;
  PipeResponseData& operator=(PipeResponseData&&) = default;
  PipeResponseData(const PipeResponseData&) = delete;
  PipeResponseData& operator=(const PipeResponseData&) = delete;
  bool Empty() const { return data_.empty(); }
  using Handler = std::function<bool(LPWSTR, DWORD)>;
  bool Read(const Handler& handler) {
    if (!handler || data_.empty()) return false;
    auto owned = std::move(data_);
    data_.clear();
    return handler(owned.data(), static_cast<UINT>(owned.size()));
  }
  // Compatibility for synchronous legacy callers. New asynchronous edits
  // must use TakeResponseData/Read, not repeated peeks at a client's state.
  bool Peek(const Handler& handler) const {
    if (!handler || data_.empty()) return false;
    auto owned = data_;
    return handler(owned.data(), static_cast<UINT>(owned.size()));
  }
 private:
  std::vector<wchar_t> data_;
};
}  // namespace weasel
