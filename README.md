# 小狼毫 Lab（Weasel Lab）

小狼毫的 Rust 重寫版：Windows 文字服務（TSF）、背景服務與設定視窗都是 Rust，輸入引擎沿用 librime 1.17.0（C++，以 `rime.dll` 載入）。可與原版小狼毫並存。上游的 C++ 前端已從本 repo 移除，需要時可從 git 歷史找回。
**私人 repo，請勿公開。**

## Rust 版 Release（其他電腦安裝）

推 `v*` tag 會觸發 `.github/workflows/release.yml`：在 GitHub 上建置 Rust 版，把安裝檔 `weasel-rust-lab-<tag>-setup.exe`（含 `.sha256`）發布到該 tag 的 Release。每個 tag 都會固定附上，使用者不需要安裝 Rust 或 C++。

```powershell
git tag v0.1.1; git push origin v0.1.1   # 發布新版
```

安裝（Windows 10 1709+／11 x64，需已加入「中文（台灣）」語言）：從 Release 下載 `setup.exe`，直接雙擊，約一到兩分鐘，中途會跳一次 Windows 權限確認，並有安裝位置頁（固定在 Program Files，不可更改）與進度條。完成後 Win+Space 選「小狼毫 Rust」即可使用，不必登出。已經安裝過再執行一次是更新兼修復：程式檔不同才會要求權限，缺少的輸入法項目、開機啟動與服務會補回，使用者資料（`runtime\user`）不會被覆蓋，共用資料只補上不存在的檔案。台灣語言模型（約 444 MB，`model-weasel-tw-1` Release，SHA256 固定）不包在安裝檔內，安裝時才下載；下載失敗可選擇不裝語言模型繼續。librime 與標準方案取自 `v0.17.4-lab1` Release，個人方案與學習記錄不含在內。安裝檔由 Inno Setup 打包，內部呼叫 `installer\install_weasel_rust.py` 分步驟執行，使用者不需要碰腳本。

自動更新（發布版，需 Windows 10 1803+ 內建的 `curl.exe`）：安裝後不需要 git 或編譯工具。輸入法服務每天在指定時間（預設 12:00，設定視窗「維護」頁可改時間或關閉）查詢最新 Release，有新版就由安裝時建立的 SYSTEM 排程下載、核對 SHA256 並安裝，不跳 Windows 權限確認；當時沒開機或未登入，下次服務啟動後補做。設定視窗開啟時若版本落後會跳出提示，可一鍵安裝。更新來源必須能匿名下載；SHA256 只驗證檔案完整，不驗證發布者，能發布 Release 的人就能在每台安裝的電腦上以系統權限執行程式。librime 與語言模型這類非程式 Release 要用 `--latest=false` 發布。

移除：設定視窗「維護」頁的「移除輸入法」。會移除輸入法清單中的鍵盤、開機啟動項目、自動更新、`C:\Program Files\WeaselRustLab` 與輸入法註冊（跳一次 Windows 權限確認）；`%LOCALAPPDATA%\WeaselRustLab` 裡的詞庫與設定會保留。仍被其他程式使用的檔案會在重新啟動電腦後清除。移除腳本 `uninstall_weasel_rust.py`（原始碼在 `installer\`）隨程式裝在程式資料夾，Setup.exe 本身沒有解除安裝項目，也不會出現在 Windows 的「應用程式」清單。

## 與原版的差異

- 洋蔥注音 mixin 方案（需另行放入使用者資料夾）。
- Caps Lock 不切換中英文：按下一律回到中文模式，Windows 大寫燈照常切換；大寫燈亮時 Enter、Backspace 仍正常。
- Shift 單擊切換中英文（`Shift_L/Shift_R: commit_text`，設在 `default.custom.yaml`）。
- 獨立身分：安裝在 `%ProgramW6432%\WeaselRustLab`，使用者資料在 `%LOCALAPPDATA%\WeaselRustLab`，不影響原版小狼毫。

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
