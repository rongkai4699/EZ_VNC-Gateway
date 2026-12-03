<div align="right">
<details>
<summary>Language · 繁體中文</summary>
<a href="README.md">繁體中文</a> · <a href="README.en.md">English</a>
</details>
</div>

# EZ_VNC-Gateway

Windows x64 的 VNC 隧道閘道，接收 Agent 的 HTTP／WebSocket 連線，提供 Viewer 的 TCP 入口。可搭配 Agent 管理的 UltraVNC Repeater，轉送到 EZ_VNC-Server 或相容的第三方 VNC Server。

**[下載 Windows 安裝檔](https://github.com/rongkai4699/EZ_VNC-Gateway/releases/latest/download/EZ_VNC-Gateway-Setup-win-x64.exe)** · [便攜 ZIP](https://github.com/rongkai4699/EZ_VNC-Gateway/releases/latest/download/EZ_VNC-Gateway-win-x64.zip) · [Releases 與 SHA-256](https://github.com/rongkai4699/EZ_VNC-Gateway/releases) · [建置狀態](https://github.com/rongkai4699/EZ_VNC-Gateway/actions/workflows/release.yml)

安裝檔需系統管理員權限，並會建立開始功能表捷徑。服務在程式內按「啟動」時才註冊。更新前請先停止服務；若曾註冊服務，解除安裝前請在程式內按「刪除服務」。原安裝資料夾的設定會保留。

![Gateway 控制台顯示服務狀態與啟動、刪除服務、日誌按鈕](docs/screenshots/main-window.jpg)

*畫面為服務停止時的控制台。*

表單右上角可選擇 **繁體中文** 或 **English**。預設為繁體中文，切換後會自動儲存並在下次開啟時套用。升級時可保留 `Data/ui-language.txt` 以沿用設定。

## 流量路徑

適用於 IT／OT 網路分區的遠端維護。IT 維護人員可透過核准的防火牆路徑，使用 VNC 檢視或維護 OT 網段的工業電腦、HMI（人機介面）或工程工作站。此圖以 Gateway 位於 IT 端為例，亦可依現場網路規劃部署於工業 DMZ。

~~~mermaid
flowchart LR
    subgraph IT ["IT 網段"]
        Viewer["EZ_VNC-Viewer"] -->|"TCP 5901"| Gateway["EZ_VNC-Gateway"]
    end
    subgraph OT ["OT 網段"]
        Agent["EZ_VNC-Agent"]
        Agent -->|"UltraVNC Mode I Repeater"| Server["VNC Server"]
    end
    Gateway <-->|"HTTP／WebSocket TCP 8080"| Firewall["防火牆"]
    Firewall <--> Agent
~~~

Viewer 連到 Gateway 的 TCP `5901`。Agent 從內網經防火牆主動連到 Gateway 的 TCP `8080`，隧道建立後會雙向傳輸資料。這兩個埠號皆為預設值。Agent 透過本機 UltraVNC Mode I Repeater 連到 Server，桌面預設走 TCP `5900`，EZ_VNC 系統音訊預設走 TCP `5910`。

- HTTP 模式支援 WebSocket 串流，並相容 HTTP 輪詢。
- 控制台可管理 Windows 服務和查看日誌。

## 相容性與音訊

Gateway 轉送 VNC 流量，由 Viewer 與目標 Server 協商 RFB、驗證和延伸功能。套件另外附有 UltraVNC 1.8.3.1 Viewer，可用於本機連線測試。 [VNC Server 相容性](https://github.com/rongkai4699/EZ_VNC-Viewer#vnc-server-相容性)

EZ_VNC-Viewer 與 EZ_VNC-Server 配對並啟用音訊時，Viewer 會從同一個 Gateway TCP 入口（預設 `5901`）另開一條音訊連線。Agent 端的 UltraVNC Mode I Repeater 會分別轉送到目標的 VNC 埠和音訊埠。

## 快速部署

1. 解壓縮 ZIP 並執行 `EZ_VNC-Gateway.exe`，首次開啟會自動建立含隨機 `Token` 的 `config.json`。
2. 將 Gateway 的 `Token` 填入 Agent 的 `config.json`，讓兩端使用相同的值。
3. 執行 `EZ_VNC-Gateway.exe`，在「隧道連接埠」輸入埠號（預設 `8080`），再按「啟動」並依 Windows UAC 提示授權。啟動器會儲存埠號，服務運行中要更改時請先停止服務。
4. 在 Agent 表單填入 Gateway 的主機和相同的「Gateway 連接埠」，再啟動 Agent。Viewer 的入口範例預設綁在 `127.0.0.1`，跨主機連線請依部署需求設定 `ViewerListenAddress`。

| 設定 | 範例 | 用途 |
| --- | --- | --- |
| `TunnelPort` | `8080` | 接收 Agent 的 HTTP 連線 |
| `ViewerListenAddress` | `127.0.0.1` | Viewer 入口的綁定位址 |
| `LocalPort` | `5901` | Viewer 連線埠 |

HTTP 模式適用於受信任的私有網路或 VPN。升級前先停止服務，更新時沿用本機部署設定。ZIP 隨附的 UltraVNC Viewer 位於 `Viewer` 資料夾，連線腳本和更多說明見 [USAGE.md](USAGE.md)。

## 本機建置與發佈

需要 Rust stable MSVC、Visual Studio 2022 C++ 工具、Windows SDK、Python 3.11 以上，以及 .NET 9 SDK。

~~~powershell
python scripts/build_release.py
~~~

完成後，Windows x64 ZIP、SHA-256 清單和原生核心來源封存會寫入 `Release/packages/`。推送 `v*` 版本標籤會觸發 GitHub Actions，測試和建置成功後發佈對應的 Release。手動建置的產物可從該次 Actions 的 Artifacts 下載。

服務啟動器位於 [Source/Launcher](Source/Launcher)，隧道位於 [Source/Tunnel](Source/Tunnel)。Tunnel 沿用 .NET 9.0.23。 [.NET 9 支援狀態](https://dotnet.microsoft.com/en-us/download/dotnet/9.0)

## 相關專案

[EZ_VNC-Agent](https://github.com/rongkai4699/EZ_VNC-Agent) · [EZ_VNC-Viewer](https://github.com/rongkai4699/EZ_VNC-Viewer) · [EZ_VNC-Server](https://github.com/rongkai4699/EZ_VNC-Server)

## 授權與作者

EZ_VNC 自有程式碼採用 **GNU General Public License v3.0（GPL-3.0-only）**，允許商業使用、修改與再散布。散布時須依 GPL v3 保留版權及授權聲明，並依條款提供對應原始碼。原始專案作者署名為 **rongkai** (`rongkai4699`)。第三方元件依各自的授權條款提供。 [授權全文](LICENSE) · [作者與第三方聲明](NOTICE)

Windows 下載套件包含 `LICENSE`、`NOTICE` 與 `SOURCE-CODE.txt`。GitHub Release 提供對應版本的原始碼下載與隨附原生元件的來源檔案。 UltraVNC 及其衍生核心保留上游 GPL v3 條款。其他相依套件的授權列在下載套件的 `Licenses/` 中。
