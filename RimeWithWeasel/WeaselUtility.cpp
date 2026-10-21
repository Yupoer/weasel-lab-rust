#include "stdafx.h"
#include <filesystem>
#include <string>
#include <WeaselLabMarker.h>
#include <stdexcept>
#include <WeaselUtility.h>

namespace {
fs::path RequireLabRoot(const fs::path& root) {
  const auto result = weasel_lab::ReadOwnedMarker(root);
  if (!result.accepted())
    throw std::runtime_error(
        std::string("Weasel Lab ownership marker stage=") +
        weasel_lab::MarkerStageName(result.stage) +
        " error=" + std::to_string(result.error));
  return root;
}
}  // namespace

fs::path WeaselUserDataPath() {
  WCHAR path[MAX_PATH] = {0};
  const DWORD count = ExpandEnvironmentStringsW(
      L"%APPDATA%\\Rime-WeaselLab", path, _countof(path));
  if (count == 0 || count > _countof(path) || wcschr(path, L'%'))
    throw std::runtime_error("Cannot resolve independent Weasel Lab user data");
  // Fixed independent root, with no legacy registry or default-path fallback.
  return RequireLabRoot(fs::path(path));
}

fs::path WeaselSharedDataPath() {
  wchar_t path[MAX_PATH] = {0};
  const DWORD count = GetModuleFileNameW(NULL, path, _countof(path));
  if (count == 0 || count >= _countof(path))
    throw std::runtime_error("Cannot resolve independent Weasel Lab shared data");
  return RequireLabRoot(fs::path(path).remove_filename().append("data"));
}
std::string GetCustomResource(const char* name, const char* type) {
  const HINSTANCE module = 0;  // main executable
  HRSRC hRes = FindResourceA(module, name, type);
  if (hRes) {
    HGLOBAL hData = LoadResource(module, hRes);
    if (hData) {
      const char* data = (const char*)::LockResource(hData);
      size_t size = ::SizeofResource(module, hRes);

      if (data && size) {
        if (data[size - 1] == '\0')  // null-terminated string
          size--;
        return std::string(data, size);
      }
    }
  }

  return std::string();
}
