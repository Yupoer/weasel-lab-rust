#pragma once
#include <windows.h>
#include <cstring>
#include <filesystem>
#include <exception>
#include <new>
#include <WeaselLabIdentity.h>

namespace weasel_lab {
enum class MarkerStage {
  Accepted, Root, AncestorAttributes, AncestorType, AncestorReparse,
  Open, FileType, HandleInformation, HandleAttributes, SizeQuery,
  SizeMismatch, Read, ReadLength, ContentMismatch
};

struct MarkerResult {
  MarkerStage stage;
  DWORD error;
  bool accepted() const noexcept { return stage == MarkerStage::Accepted; }
};

class MarkerError : public std::exception {
 public:
  explicit MarkerError(MarkerResult result) noexcept : result_(result) {}
  const char* what() const noexcept override {
    return "Weasel Lab ownership marker rejected";
  }
  const MarkerResult& result() const noexcept { return result_; }
 private:
  MarkerResult result_;
};

inline const char* MarkerStageName(MarkerStage stage) noexcept {
  switch (stage) {
    case MarkerStage::Accepted: return "accepted";
    case MarkerStage::Root: return "root";
    case MarkerStage::AncestorAttributes: return "ancestor-attributes";
    case MarkerStage::AncestorType: return "ancestor-type";
    case MarkerStage::AncestorReparse: return "ancestor-reparse";
    case MarkerStage::Open: return "open";
    case MarkerStage::FileType: return "file-type";
    case MarkerStage::HandleInformation: return "handle-information";
    case MarkerStage::HandleAttributes: return "handle-attributes";
    case MarkerStage::SizeQuery: return "size-query";
    case MarkerStage::SizeMismatch: return "size-mismatch";
    case MarkerStage::Read: return "read";
    case MarkerStage::ReadLength: return "read-length";
    case MarkerStage::ContentMismatch: return "content-mismatch";
  }
  return "unknown";
}

class MarkerHandle {
 public:
  explicit MarkerHandle(HANDLE handle) noexcept : handle_(handle) {}
  MarkerHandle(const MarkerHandle&) = delete;
  MarkerHandle& operator=(const MarkerHandle&) = delete;
  ~MarkerHandle() noexcept {
    if (handle_ != INVALID_HANDLE_VALUE && !::CloseHandle(handle_)) {
      const DWORD close_error = ::GetLastError();
      (void)close_error; // Preserve the already captured primary result.
    }
  }
  HANDLE get() const noexcept { return handle_; }
 private:
  HANDLE handle_;
};

// Read exactly the private GUID bytes. No CRT stream, BOM/line trimming,
// creation, fallback, write sharing, directory or reparse-point acceptance.
inline MarkerResult ReadOwnedMarker(const std::filesystem::path& root) noexcept {
  try {
    if (root.empty() || !root.is_absolute())
      return {MarkerStage::Root, ERROR_INVALID_NAME};
    const auto drive = root.root_name().wstring();
    if (drive.size() != 2 || drive[1] != L':')
      return {MarkerStage::Root, ERROR_INVALID_NAME};
    const auto normalized = root.lexically_normal();
    for (auto current = normalized; !current.empty();) {
      const DWORD attributes = ::GetFileAttributesW(current.c_str());
      if (attributes == INVALID_FILE_ATTRIBUTES) {
        const DWORD error = ::GetLastError();
        return {MarkerStage::AncestorAttributes, error};
      }
      if (attributes & FILE_ATTRIBUTE_REPARSE_POINT)
        return {MarkerStage::AncestorReparse, ERROR_REPARSE_TAG_INVALID};
      if (!(attributes & FILE_ATTRIBUTE_DIRECTORY))
        return {MarkerStage::AncestorType, ERROR_DIRECTORY};
      const auto parent = current.parent_path();
      if (parent == current) break;
      current = parent;
    }
    const auto marker = normalized / L".weasel-lab-owner";
    const HANDLE raw = ::CreateFileW(
        marker.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
        FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
    if (raw == INVALID_HANDLE_VALUE) {
      const DWORD error = ::GetLastError();
      return {MarkerStage::Open, error};
    }
    MarkerHandle file(raw);
    ::SetLastError(ERROR_SUCCESS);
    const DWORD type = ::GetFileType(file.get());
    const DWORD type_error = ::GetLastError();
    if (type != FILE_TYPE_DISK)
      return {MarkerStage::FileType,
              type == FILE_TYPE_UNKNOWN && type_error != ERROR_SUCCESS
                  ? type_error : ERROR_INVALID_HANDLE};
    BY_HANDLE_FILE_INFORMATION info{};
    if (!::GetFileInformationByHandle(file.get(), &info)) {
      const DWORD error = ::GetLastError();
      return {MarkerStage::HandleInformation, error};
    }
    if (info.dwFileAttributes &
        (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))
      return {MarkerStage::HandleAttributes, ERROR_INVALID_DATA};
    LARGE_INTEGER size{};
    if (!::GetFileSizeEx(file.get(), &size)) {
      const DWORD error = ::GetLastError();
      return {MarkerStage::SizeQuery, error};
    }
    static_assert(sizeof(WEASEL_LAB_INSTALL_ID) - 1 == 38,
                  "Lab ownership GUID must contain exactly 38 bytes");
    constexpr DWORD expected_size = 38;
    if (size.QuadPart != expected_size)
      return {MarkerStage::SizeMismatch, ERROR_INVALID_DATA};
    char bytes[expected_size]{};
    DWORD read = 0;
    if (!::ReadFile(file.get(), bytes, expected_size, &read, nullptr)) {
      const DWORD error = ::GetLastError();
      return {MarkerStage::Read, error};
    }
    if (read != expected_size)
      return {MarkerStage::ReadLength, ERROR_HANDLE_EOF};
    if (std::memcmp(bytes, WEASEL_LAB_INSTALL_ID, expected_size) != 0)
      return {MarkerStage::ContentMismatch, ERROR_INVALID_DATA};
    return {MarkerStage::Accepted, ERROR_SUCCESS};
  } catch (const std::bad_alloc&) {
    return {MarkerStage::Root, ERROR_NOT_ENOUGH_MEMORY};
  } catch (...) {
    return {MarkerStage::Root, ERROR_INVALID_NAME};
  }
}
} // namespace weasel_lab
