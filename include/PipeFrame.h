#pragma once
#include <windows.h>
#include <cstring>

namespace weasel {
// Wire bodies are NUL-terminated UTF-16 lines ending in ".\n", padded with
// zeros when the old fixed-capacity writer is used. No additional wire fields.
inline bool ValidPipeBody(const char* data, size_t bytes, size_t capacity) {
  if (!bytes || bytes > capacity || bytes % sizeof(wchar_t)) return false;
  const wchar_t* text = reinterpret_cast<const wchar_t*>(data);
  const size_t count = bytes / sizeof(wchar_t);
  size_t end = 0;
  while (end < count && text[end]) ++end;
  if (end == count || end < 2 || text[end - 2] != L'.' || text[end - 1] != L'\n') return false;
  if (end > 2 && text[end - 3] != L'\n') return false;
  for (size_t i = end; i < count; ++i) if (text[i]) return false;
  return true;
}
}  // namespace weasel
