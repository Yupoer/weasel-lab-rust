小狼毫 Weasel Lab

基於小狼毫 0.17.4 / librime 1.17.0，內建洋蔥注音 mixin 方案與個人設定：
- Caps Lock 一律回到中文模式，Windows 大寫燈照常切換；
- Shift 單擊切換中英文（commit_text）；
- 修正 IPC 首次建立 session 失敗（只能輸出英文）的問題。

安裝程式會：
- 安裝到 C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1；
- 為執行安裝的使用者建立 %APPDATA%\Rime-WeaselLab（已存在時不覆蓋，保留學習記錄）；
- 註冊輸入法並設為預設輸入法、開機自動啟動。

其他 Windows 帳號：登入後從開始功能表執行「【小狼毫 Lab】初始化使用者資料」。

使用者資料（學習記錄、詞庫）在 %APPDATA%\Rime-WeaselLab，解除安裝時不會刪除。
