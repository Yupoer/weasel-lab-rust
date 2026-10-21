# 小狼毫 Lab（Weasel Lab）

基於小狼毫 0.17.4 / librime 1.17.0 的自用分支（分支 `local/lab-integrated`），可與原版小狼毫並存。
**私人 repo，內含個人環境路徑，請勿公開。**

## 與原版的差異

- 洋蔥注音 mixin 方案（需另行放入使用者資料夾，見下方）。
- Caps Lock 不切換中英文：按下一律回到中文模式，Windows 大寫燈照常切換；大寫燈亮時 Enter、Backspace 仍正常。
- Shift 單擊切換中英文（`Shift_L/Shift_R: commit_text`，設在 `default.custom.yaml`）。
- 修正 IPC 首次建立 session 失敗、導致只能輸出英文的問題（overlapped `ERROR_MORE_DATA` 位元數）。
- 獨立身分：`WeaselLab*.exe`、`weasellab*.dll`、獨立 CLSID／Profile、registry `Software\WeaselLab`、named pipe `WeaselLabNamedPipe`、資料夾 `%APPDATA%\Rime-WeaselLab`。
- 啟動時檢查擁有者標記檔 `.weasel-lab-owner`，不符則拒絕啟動。

## 目錄固定位置

| 用途 | 路徑 |
|---|---|
| 程式 | `C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1`（x86 DLL 在 `C:\Program Files (x86)\WeaselLab\...`） |
| 共用資料 | 程式目錄下的 `data`，內含 `.weasel-lab-owner` |
| 使用者資料 | `%APPDATA%\Rime-WeaselLab`，內含 `.weasel-lab-owner` |
| 日誌 | `%LOCALAPPDATA%\WeaselLab\logs` |

`.weasel-lab-owner` 的內容為 38 個位元組：`{8089EBCF-BBAD-4B83-B260-6230F9671D2C}`（無換行）。

## 建置

需求：Visual Studio 2022 Build Tools（v143、ATL、Windows SDK 10.0.26100）、Boost 1.89、
`rime.dll`（librime 1.17.0 加 Caps 補丁，見 [librime-caps](#librime-caps) 一節）、WinSparkle。

```powershell
# 範例：x64 後端與 Deployer
MSBuild WeaselServer\WeaselServer.vcxproj /p:Configuration=Release /p:Platform=x64 `
  /p:PlatformToolset=v143 /p:LabCapsOsPassThrough=true `
  "/p:ForceImportBeforeCppTargets=$PWD\coexistence\CompileOnly.props" ...
```

完整參數見 `coexistence\Build-Frontend.ps1`（`-Platform x64|Win32 -Stage Build -CapsOsPassThrough`）。
安裝工具需要 `/p:LabValidatedInstaller=true`（`WeaselSetup`）。

### librime-caps

`rime.dll` 來自 librime 1.17.0，加上三個 commit（分支 `local/capslock-behavior`）：
`9c924a4`、`78ba278`、`7089261`（可選的 Caps Lock 作業系統穿透政策）。該 repo 不在此處。

## 安裝（手動，每台電腦）

> 尚未提供一鍵安裝檔。`installer\` 內的 NSIS 腳本與 `Build-LabRelease.ps1` **尚未實測**，請當作草稿。

1. 以系統管理員身分把建置出的檔案放到 `C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1`：
   `WeaselLabServer.exe`、`WeaselLabDeployer.exe`、`WeaselLabSetup.exe`、`rime.dll`、`WinSparkle.dll`、
   `start_service.bat`、`x64\weasellabx64.dll`、`data\`（共用資料與標記檔）。
   x86 的 `weasellab.dll` 放到 `C:\Program Files (x86)\WeaselLab\weasel-lab-0.17.4-lab1\x86`。
2. 建立 `%APPDATA%\Rime-WeaselLab`，放入方案、字典、`lua`、`*.custom.yaml` 與 `.weasel-lab-owner`。
   **必須在一般的桌面程式（如 PowerShell／檔案總管）中建立。** 從 MSIX 套件程式（如 Codex、Microsoft Store 版 Python）建立的資料夾會被重導向到套件目錄，後端看不到，錯誤為 `ownership marker stage=ancestor-attributes error=2`。
3. 以系統管理員執行 `WeaselLabSetup.exe /t` 註冊輸入法。
4. 以一般使用者執行 `WeaselLabDeployer.exe /deploy`，完成後執行 `WeaselLabServer.exe`。
   PowerShell 5.1 的 `Start-Process` 會吃掉這些程式的參數，請用 `cmd /c` 或 `Invoke-CimMethod Win32_Process -MethodName Create`。
5. 在 Windows 設定的語言與輸入法中選擇「小狼毫 Lab」。

學習記錄（`*.userdb`）是個人資料，不在 repo 中；要帶到新電腦請用小狼毫的「用戶資料同步」。

## 移除

```powershell
WeaselLabServer.exe /q
WeaselLabSetup.exe /u        # 系統管理員
```

再刪除程式目錄。使用者資料夾保留，除非確定不再需要。

---
﻿【小狼毫】輸入法
================

基於 中州韻輸入法引擎／Rime Input Method Engine 等開源技術

式恕堂 版權所無

[![Download](https://img.shields.io/github/v/release/rime/weasel)](https://github.com/rime/weasel/releases/latest)
[![Build status](https://github.com/rime/weasel/actions/workflows/commit-ci.yml/badge.svg)](https://github.com/rime/weasel/actions/workflows/commit-ci.yml)
[![GitHub Tag](https://img.shields.io/github/tag/rime/weasel.svg)](https://github.com/rime/weasel)

授權條款：GPLv3

項目主頁：https://rime.im

您可能還需要 RIME 用於其他操作系統的發行版：

  * ibus-rime、fcitx5-rime 或 fcitx-rime 用於 Linux
  * 【鼠鬚管】用於 macOS （64位）

安裝輸入法
----------

本品適用於 Windows 8.1 ~ Windows 11

初次安裝時，安裝程序將顯示「安裝選項」對話框。

若要將【小狼毫】註冊到繁體中文（臺灣）鍵盤佈局，請在「輸入語言」欄選擇「中文（臺灣）」，再點擊「安裝」按鈕。

安裝完成後，仍可由開始菜單打開「安裝選項」更改輸入語言。

使用輸入法
----------

選取輸入法指示器菜單裏的【中】字樣圖標，開始用小狼毫寫字。

可通過快捷鍵 <kbd>Ctrl+`</kbd> 或 <kbd>F4</kbd> 呼出方案選單、切換輸入方式。

定製輸入法
----------

通過 開始菜單 » 小狼毫輸入法 訪問設定工具及常用位置。

用戶詞庫、配置文件位於 `%AppData%\Rime`，可通過菜單中的「用戶文件夾」打開。高水平玩家調教 Rime 輸入法常會用到。

修改詞庫、配置文件後，須「重新部署」方可生效。

定製 Rime 的方法，請參考 Wiki [《定製指南》](https://github.com/rime/home/wiki/CustomizationGuide)。如需定製 Weasel 獨有的樣式和行為，請參考本倉庫 [Wiki 頁面](https://github.com/rime/weasel/wiki)。

致謝
----

### 輸入方案設計：

  * 【朙月拼音】系列及【八股文】詞典
    - 部分數據來源於 CC-CEDICT、Android 拼音、新酷音、opencc 等開源項目
    - 維護者：佛振、瑾昀
  * 【注音／地球拼音】
    - 維護者：佛振、瑾昀
  * 【倉頡五代】
    - 發明人：朱邦復先生
    - 碼表源自 www.chinesecj.com
    - 構詞碼表作者：惜緣

  【五笔】【粵拼】【上海／蘇州吳語】【中古漢語拼音】【國際音標】等衆多方案
  不再以安裝包預裝形式提供。可由 <https://github.com/rime/plum> 下載安裝。

### 程序設計：

  * [佛振](https://github.com/lotem)
  * [鄒旭](https://github.com/zouxu09)
  * [Xiangyan Sun](https://github.com/wishstudio)
  * [Prcuvu](https://github.com/Prcuvu)
  * [nameoverflow](https://github.com/nameoverflow)
  * [fxliang](https://github.com/fxliang)
  * [Azuk 443](https://github.com/determ1ne)

  查看更多 [代碼貢獻者](https://github.com/rime/weasel/graphs/contributors)

### 美術：

  * 圖標設計／[Patricivs](https://github.com/Patricivs)
  * 配色方案／Aben、P1461、Patricivs、skoj、佛振、五磅兔

### 本品引用了以下開源軟件：

  * [Boost C++ Libraries](http://www.boost.org/) (Boost Software License)
  * [curl](https://curl.haxx.se/) (MIT/X derivate license)
  * [google-glog](https://github.com/google/glog) (BSD 3-Clause License)
  * [Google Test](https://github.com/google/googletest) (BSD 3-Clause License)
  * [LevelDB](https://github.com/google/leveldb) (BSD 3-Clause License)
  * [librime](https://github.com/rime/librime) (BSD 3-Clause License)
  * [marisa-trie](https://github.com/s-yata/marisa-trie) (BSD 2-Clause License, LGPL 2.1)
  * [OpenCC / 開放中文轉換](https://github.com/BYVoid/OpenCC) (Apache License 2.0)
  * [plum](https://github.com/rime/plum) (GNU Lesser General Public License v3.0)
  * [WinSparkle](https://github.com/vslavik/winsparkle) (MIT License)
  * [yaml-cpp](https://github.com/jbeder/yaml-cpp) (MIT License)
  * [7-Zip](https://www.7-zip.org) (GNU LGPLv2.1+ with unRAR restriction)

問題與反饋
----------

發現程序有 bug，請到 GitHub 反饋
<https://github.com/rime/weasel/issues>

歡迎提交 pull request
<https://github.com/rime/weasel/pulls>

Rime 輸入法（不限於 Windows 平臺）功能、使用方法與配置相關的問題，請反饋到
<https://github.com/rime/home/issues>

聯繫方式
--------

技術交流，歡迎光臨 [Rime 代碼之家](https://github.com/rime/home)，或致信 Rime 開發者 <rimeime@gmail.com>

謝謝！
