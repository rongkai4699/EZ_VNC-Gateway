# VNC123-Gateway 啟動器

首次執行 VNC123-Gateway.exe 時會自動建立含隨機 `Token` 的 `config.json`。請讓 Agent 使用相同的 Token。

控制台提供隧道連接埠、服務狀態、啟動／停止、刪除服務和日誌。

隧道連接埠預設為 8080，可在服務停止時編輯，範圍為 1–65535。按下「啟動」會將埠號儲存到 `config.json` 的 `TunnelPort`，並用該埠號接收 Agent 連線。請在 Agent 表單填入相同的「Gateway 連接埠」。

直接執行 VNC123-Gateway.exe，會顯示 Windows 原生控制台。

- 啟動：自動註冊 VncGatewayService；修正服務啟動路徑與「自動啟動」設定，再啟動服務。
- 停止：停止服務，並關閉服務啟動的 VncTunnel 及其子程序。
- 刪除服務：先完成停止與程序清理，再移除 Windows Service；保留資料夾內的程式與設定。
- Log：開啟 Logs，包含 service.log、VncTunnel.log 與 runtime.json。

服務預設為開機自動啟動，使用 LocalSystem 帳號。關閉 UI 後，服務會持續執行。
服務管理操作需要系統管理員權限，會依 Windows 設定要求 UAC 授權。
搬移資料夾前先停止服務；從新位置執行 VNC123-Gateway.exe 並按啟動，即可修正註冊路徑。

VNC123-Gateway.exe 由 Rust 編譯，使用靜態 CRT，本身免安裝、不依賴額外 runtime。
請保留同資料夾的 config.json 與 VncTunnel.exe；Viewer 資料夾與連線腳本供本機測試使用。
start.cmd 也已改為開啟此 UI。

Viewer 的範本入口為 127.0.0.1:5901。Agent 的 HTTP 入口為 8080。
更新 Gateway 與 Agent 的 `VncTunnel.exe` 並重啟服務後，新連線可透過同一個 HTTP 入口使用二進位 WebSocket 串流。
`config.json` 可設定 `"EnableStreaming": false` 停用串流。舊版 Agent 繼續使用 v7 HTTP 輪詢。
服務狀態「執行中」表示本機受管程序已啟動，實際遠端連線細節請查看 VncTunnel.log。
若舊版 start.cmd 視窗或手動程序仍占用埠，請先停止它們，再使用服務啟動器。

Rust 啟動器原始碼位於 `Source/Launcher`。Gateway 與 Agent 共用 `Source/Tunnel`。

## Log

每個 Log 上限 5 MiB，每類保留 5 份（目前檔加 .1 至 .4 備份），會在服務執行中自動輪替，刪除最舊檔案。適用 service.log、VncTunnel.log，Agent 另含 Repeater.log。已過大的舊檔保留最後 5 MiB，超額數字備份會清理。更換 VNC123-Gateway.exe 後重新啟動服務即會套用。
