# 小狼毫 Lab（Weasel Lab）

基於小狼毫 0.17.4 / librime 1.17.0 的自用分支（分支 `local/lab-integrated`），可與原版小狼毫並存。
**私人 repo，內含個人環境路徑，請勿公開。**

## Rust 版 Release（其他電腦安裝）

推 `v*` tag 會觸發 `.github/workflows/release.yml`：在 GitHub 上建置 Rust 版，把安裝檔 `weasel-rust-lab-<tag>-setup.exe`（含 `.sha256`）發布到該 tag 的 Release。每個 tag 都會固定附上，使用者不需要安裝 Rust 或 C++。

```powershell
git tag v0.1.1; git push origin v0.1.1   # 發布新版
```

安裝（Windows 10 1709+／11 x64，需已加入「中文（台灣）」語言）：從 Release 下載 `setup.exe`，直接雙擊，約一分鐘，中途會跳一次 Windows 權限確認。完成後登出再登入，Win+Space 選「Weasel Rust」。目前只支援首次安裝（已安裝會停止並顯示原因）；librime 與標準方案取自 `v0.17.4-lab1` Release，個人方案與學習記錄不含在內。安裝檔由 Inno Setup 打包，內部仍呼叫 `installer\release\Install.ps1`，使用者不需要碰腳本。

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

## 在其他電腦安裝

Release 內的 zip 是從已測試可用的那台電腦打包的（不含個人資料）。需要 Windows 10/11 64 位元，不需另裝 VC++ 執行庫。

1. 如果電腦上有舊版小狼毫，**先自行移除**（「設定 → 應用程式」解除安裝，建議重開機）。Lab 的 CLSID、檔名、登錄檔、資料夾都與原版分開，不移除也不會互相覆蓋，但兩個輸入法會同時出現在清單裡。
2. 從 Release 下載 `weasel-lab-0.17.4-lab1-win64.zip`（private repo，需登入；也可用 `gh release download`），核對旁邊的 `.sha256`，解壓縮。
3. 在**一般（非系統管理員）**的 PowerShell 視窗執行：

   ```powershell
   powershell -ExecutionPolicy Bypass -File .\weasel-lab-0.17.4-lab1\install.ps1
   ```

   過程會跳一次 UAC。腳本會：安裝程式到 `C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1`、註冊 64/32 位元輸入法、建立 `%APPDATA%\Rime-WeaselLab`（已存在則保留）、加入鍵盤清單並設為預設輸入法、部署方案、啟動後端。
   不想改預設輸入法加 `-NoDefault`。
4. **登出再登入一次**，按 Win+Space 選「小狼毫 (Weasel Lab)」。

重跑一次 `install.ps1` 是安全的（升級／修復）：相同的檔案不動，使用者資料與學習記錄保留。
PowerShell 5.1 的 `Start-Process` 會吃掉這些程式的參數，腳本已用 CreateProcess 處理；手動操作請用 `cmd /c`。

### 資料夾必須在一般桌面程式中建立

`%APPDATA%\Rime-WeaselLab` 必須由一般桌面程式（PowerShell、檔案總管）建立。從 MSIX 套件程式（Codex、Microsoft Store 版 Python）建立的資料夾會被重導向到套件目錄，後端看不到，錯誤為 `ownership marker stage=ancestor-attributes error=2`。

### 帶入你的方案與設定（Release 不含）

zip 只有小狼毫標準方案（朙月拼音、注音、倉頡、筆畫、地球拼音）。洋蔥注音 mixin 與 `*.custom.yaml` 等個人設定**不在 repo 或 Release 中**。要帶到新電腦：

1. 把主電腦 `%APPDATA%\Rime-WeaselLab` 整個複製到新電腦對應位置，**排除** `build\`、`*.userdb`、`trash\`、`sync\`（保留 `.weasel-lab-owner`）。
2. 執行 `C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1\WeaselLabDeployer.exe /deploy` 重新部署。
3. 學習記錄用小狼毫的「用戶資料同步」帶過去。

## 移除

「設定 → 應用程式 → Weasel Lab」解除安裝，或在一般 PowerShell 執行：

```powershell
powershell -ExecutionPolicy Bypass -File "C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1\uninstall.ps1"
```

會跳一次 UAC，移除程式與輸入法註冊；正在使用中的檔案會在重開機後刪除。`%APPDATA%\Rime-WeaselLab`（含學習記錄）一律保留。

## 重新打包 Release

在已安裝並測試過的電腦上：

```powershell
.\installer\New-LabRelease.ps1 -OutDir <新的空資料夾>
gh release create <tag> <zip> <zip>.sha256 --repo Yupoer/weasel-lab
```

打包腳本會檢查 x64／x86 架構，並拒絕含 `*.userdb`、`*.custom.yaml` 或連結檔的內容。

## 已實測與未實測

- 實測（Windows 11，同一台電腦）：zip 解壓縮與檔案雜湊驗證、乾跑、重新安裝（登錄與後端版本與安裝前一致）、全新使用者資料夾的建立與方案部署。
- **未實測**：在一台從未裝過 Lab 的電腦完整安裝、Windows 10、`uninstall.ps1`、64 位元以外的環境（ARM64 不支援）。第一次在新電腦安裝時請留意 UAC 與 `%TEMP%\weasel-lab-install.log`。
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
