<div align="right">
<details>
<summary>Language · English</summary>
<a href="README.md">繁體中文</a> · <a href="README.en.md">English</a>
</details>
</div>

# EZ_VNC-Gateway

A Windows x64 VNC tunnel gateway. It accepts Agent connections over HTTP or WebSocket and provides a TCP entry point for viewers, with routing through the Agent's UltraVNC Repeater to EZ_VNC-Server or compatible third-party VNC servers.

**[Download Windows setup](https://github.com/rongkai4699/EZ_VNC-Gateway/releases/latest/download/EZ_VNC-Gateway-Setup-win-x64.exe)** · [Portable ZIP](https://github.com/rongkai4699/EZ_VNC-Gateway/releases/latest/download/EZ_VNC-Gateway-win-x64.zip) · [Releases and SHA-256](https://github.com/rongkai4699/EZ_VNC-Gateway/releases) · [Build status](https://github.com/rongkai4699/EZ_VNC-Gateway/actions/workflows/release.yml)

Setup requires administrator privileges and adds a Start menu shortcut. Choose Start in the manager to register the service. Stop the service before upgrading. If you registered it, choose Delete service before uninstalling. Setup preserves configuration in the installation directory.

![EZ_VNC-Gateway window with the English language option selected](docs/screenshots/main-window.en.jpg)

Choose **繁體中文** or **English** from the top-right menu. Traditional Chinese is the default. Your choice applies immediately and is restored the next time you open the application. Keep `Data/ui-language.txt` when upgrading to retain the setting.

## Connection path

This setup is intended for authorized remote maintenance across segmented IT and OT networks. IT staff can use VNC over an approved firewall path to view or maintain industrial PCs, HMIs, and engineering workstations in the OT network. The diagram shows Gateway on the IT side. It can also be deployed in an industrial DMZ according to the site's network design.

~~~mermaid
flowchart LR
    subgraph IT ["IT network"]
        Viewer["EZ_VNC-Viewer"] -->|"TCP 5901"| Gateway["EZ_VNC-Gateway"]
    end
    subgraph OT ["OT network"]
        Agent["EZ_VNC-Agent"]
        Agent -->|"UltraVNC Mode I Repeater"| Server["VNC Server"]
    end
    Gateway <-->|"HTTP / WebSocket TCP 8080"| Firewall["Firewall"]
    Firewall <--> Agent
~~~

Viewer connects to Gateway on TCP `5901`. Agent initiates an outbound connection through the firewall to Gateway on TCP `8080`. After the tunnel is established, traffic flows in both directions. Both Gateway ports are defaults. Agent reaches Server through the local UltraVNC Mode I Repeater. The default Server ports are TCP `5900` for the desktop and TCP `5910` for EZ_VNC system audio.

The Gateway supports WebSocket streaming with HTTP polling fallback. The launcher manages the Windows service and opens its logs.

## Compatibility and audio

The Gateway forwards VNC traffic. The viewer and target server negotiate RFB, authentication, and extensions. The package also includes the UltraVNC 1.8.3.1 Viewer for local connection testing. [VNC server compatibility](https://github.com/rongkai4699/EZ_VNC-Viewer/blob/main/README.en.md#vnc-server-compatibility)

When EZ_VNC-Viewer connects to EZ_VNC-Server with audio enabled, it opens a second connection through the same Gateway TCP entry point (default `5901`) for audio. The Agent's UltraVNC Mode I Repeater forwards each connection to the target's desktop or audio port.

## Quick start

1. Extract the ZIP and open `EZ_VNC-Gateway.exe`. The first launch creates `config.json` with a random `Token`.
2. Copy the Gateway's `Token` to the Agent's `config.json` so both use the same value.
3. Open `EZ_VNC-Gateway.exe`, enter the **Tunnel port** (default `8080`), choose **Start**, and approve the Windows UAC prompt. The launcher saves the port. Stop the service before changing it.
4. In the Agent launcher, enter the Gateway host and the same **Gateway port**, then start the Agent. The example Viewer listener uses `127.0.0.1`. To reach it from another host, configure `ViewerListenAddress` for that deployment.

| Setting | Example | Purpose |
| --- | --- | --- |
| `TunnelPort` | `8080` | Agent HTTP listener |
| `ViewerListenAddress` | `127.0.0.1` | Viewer listener address |
| `LocalPort` | `5901` | Viewer TCP port |

Use HTTP mode on a trusted private network or VPN. Stop the service before upgrading and retain the deployment settings. The ZIP includes UltraVNC Viewer in `Viewer`. See [USAGE.md](USAGE.md) for connection scripts and detailed instructions in Traditional Chinese.

## Build and release

Requires the stable Rust MSVC toolchain, Visual Studio 2022 C++ tools, the Windows SDK, Python 3.11 or later, and the .NET 9 SDK.

~~~powershell
python scripts/build_release.py
~~~

The Windows x64 ZIP, SHA-256 manifest and applicable native source archives are written to `Release/packages/`. Pushing a `v*` tag triggers GitHub Actions to test, build, and publish a release. Manually started builds are available as Actions artifacts.

The service launcher is in [Source/Launcher](Source/Launcher); the tunnel is in [Source/Tunnel](Source/Tunnel). The tunnel targets .NET 9.0.23. [.NET 9 support status](https://dotnet.microsoft.com/en-us/download/dotnet/9.0)

## Related projects

[EZ_VNC-Agent](https://github.com/rongkai4699/EZ_VNC-Agent) · [EZ_VNC-Server](https://github.com/rongkai4699/EZ_VNC-Server) · [EZ_VNC-Viewer](https://github.com/rongkai4699/EZ_VNC-Viewer)

## License and attribution

EZ_VNC's own code is licensed under the **GNU General Public License, version 3 only (GPL-3.0-only)**. Commercial use, modification, and redistribution are allowed. Preserve the copyright and license notices when redistributing and provide Corresponding Source as required by GPLv3. The original project author is **rongkai** (`rongkai4699`). Third-party components retain their applicable licenses. [License](LICENSE) · [Attribution and third-party notices](NOTICE)

The Windows ZIP includes `LICENSE`, `NOTICE`, and `SOURCE-CODE.txt`. GitHub Releases provide source downloads for the matching version and source archives for the bundled native components. UltraVNC and its derivative components retain their upstream GPLv3 terms. Other dependency notices are included in the ZIP under `Licenses/`.
