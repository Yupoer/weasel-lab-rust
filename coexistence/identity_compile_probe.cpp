#include <windows.h>
#include <WeaselLabIdentity.h>
#include <WeaselConstants.h>
constexpr GUID lab_clsid = WEASEL_LAB_CLSID_INIT;
constexpr GUID lab_profile = WEASEL_LAB_PROFILE_INIT;
constexpr GUID lab_langbar = WEASEL_LAB_LANGBAR_INIT;
constexpr GUID lab_display = WEASEL_LAB_DISPLAY_INIT;
constexpr GUID lab_preserved = WEASEL_LAB_PRESERVED_KEY_INIT;
static_assert(lab_clsid.Data1 == 0x7ec5f598 && lab_clsid.Data1 != 0xa3f4cded);
static_assert(lab_profile.Data1 == 0x4b15104a && lab_profile.Data1 != 0x3d02cab6);
static_assert(lab_langbar.Data1 == 0x6259b82e && lab_langbar.Data1 != 0x341f9e3a);
static_assert(lab_display.Data1 == 0xee3a804d && lab_display.Data1 != 0x2ac87e79);
static_assert(lab_preserved.Data1 == 0xdabc8cd3 && lab_preserved.Data1 != 0x0bd899fc);
const wchar_t* const lab_registry = WEASEL_REG_KEY;
const wchar_t* const lab_registry_parent = RIME_REG_KEY;
// Compile-only; intentionally no main and no linked executable.
