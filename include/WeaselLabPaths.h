#pragma once
#include <filesystem>
#include <string>
#include <WeaselLabMarker.h>

// A registry value is not authority to launch a script or visit old user data.
// No creation, canonicalization through links, original-product fallback or IPC.
inline bool IsOwnedLabDirectory(const std::filesystem::path& root) {
  return weasel_lab::ReadOwnedMarker(root).accepted();
}

inline bool IsOwnedLabInstallDirectory(const std::filesystem::path& root) {
  // Reject empty/relative/UNC/wrong-product roots before any filesystem access.
  if (root.empty() || !root.is_absolute() ||
      root.filename() != L"weasel-lab-0.17.4-lab1" ||
      root.parent_path().filename() != L"WeaselLab" ||
      !IsOwnedLabDirectory(root / L"data")) return false;
  const auto server = root / L"WeaselLabServer.exe";
  const auto attributes = GetFileAttributesW(server.c_str());
  return attributes != INVALID_FILE_ATTRIBUTES &&
         !(attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY));
}

inline std::wstring GetOwnedLabUserDirectory() {
  wchar_t path[MAX_PATH] = {};
  const auto count = ExpandEnvironmentStringsW(
      L"%APPDATA%\\Rime-WeaselLab", path, _countof(path));
  if (count == 0 || count > _countof(path) || wcschr(path, L'%')) return {};
  return IsOwnedLabDirectory(std::filesystem::path(path)) ? path : L"";
}
