#pragma once

#define WEASEL_CODE_NAME "WeaselLab"
#define WEASEL_REG_KEY L"Software\\WeaselLab\\Frontend"
#define RIME_REG_KEY L"Software\\WeaselLab"

#define STRINGIZE(x) #x
#define VERSION_STR(x) STRINGIZE(x)
#define WEASEL_VERSION VERSION_STR(VERSION_MAJOR.VERSION_MINOR.VERSION_PATCH)
