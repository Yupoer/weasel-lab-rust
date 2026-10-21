#pragma once
#include <filesystem>
#include <fstream>
#include <string>
#include <WeaselLabIdentity.h>

// A registry value is not authority to launch a script or visit old user data.
// No creation, canonicalization through links, original-product fallback or IPC.
inline bool IsOwnedLabDirectory(const std::filesystem::path& root) {
  if (root.empty() || !root.is_absolute()) return false;
  const auto drive = root.root_name().wstring();
  if (drive.size() != 2 || drive[1] != L':') return false;
  const auto normalized = root.lexically_normal();
  for (auto current = normalized; !current.empty();) {
    const auto attributes = GetFileAttributesW(current.c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES ||
        (attributes & FILE_ATTRIBUTE_REPARSE_POINT)) return false;
    const auto parent = current.parent_path();
    if (parent == current) break;
    current = parent;
  }
  const auto marker = normalized / L".weasel-lab-owner";
  const auto attributes = GetFileAttributesW(marker.c_str());
  if (attributes == INVALID_FILE_ATTRIBUTES ||
      (attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)))
    return false;
  std::ifstream input(marker);
  std::string owner;
  return std::getline(input, owner) && owner == WEASEL_LAB_INSTALL_ID;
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
