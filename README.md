# VNC123-Gateway

Windows x64 的隧道閘道，接收 Agent 連線並提供 Viewer 入口。

## 編譯 Windows x64 Release

需要 Rust stable MSVC、Visual Studio 2022 C++ 工具、Windows SDK、Python 3.11 以上、.NET 9 SDK。

~~~powershell
python scripts/build_release.py
~~~

程式會執行測試，將 VncGateway-win-x64.zip、SHA256SUMS.txt 及適用的原生來源封存寫入 Release/packages/。Windows x64 壓縮檔和校驗清單可從 [GitHub Releases](https://github.com/s46991555/VNC123-Gateway/releases/latest) 下載。推送 v* 標籤時，GitHub Actions 會測試、建置並發佈 Release。手動建置的產物可從該次 Actions 的 Artifacts 下載。

本專案包含 Source/Launcher 與 Source/Tunnel，兩份共用程式碼在 Agent 和 Gateway 庫內皆可獨立建置。Tunnel 沿用 .NET 9.0.23。 [.NET 9 支援狀態](https://dotnet.microsoft.com/en-us/download/dotnet/9.0)

## 部署

解壓縮後，將 config.example.json 複製成 config.json。設定與 Agent 相同的隨機 Token，再執行 Start.exe。Agent 的 HTTP 入口預設為 8080，Viewer 入口預設為 127.0.0.1:5901。跨機部署可設定 ViewerListenAddress，並在受信任的私有網路或 VPN 使用 HTTP 模式。

升級前先停止既有服務或關閉 Viewer，並保留部署電腦上的 config.json、憑證與資料。
