<div align="right">
<details>
<summary>Language · English</summary>
<a href="README.md">繁體中文</a> · <a href="README.en.md">English</a>
</details>
</div>

# VNC123-Gateway

A Windows x64 VNC tunnel gateway that accepts Agent connections and exposes a TCP listener for Viewers.

**[Download Windows x64](https://github.com/s46991555/VNC123-Gateway/releases/latest/download/VNC123-Gateway-win-x64.zip)** · [Releases and SHA-256](https://github.com/s46991555/VNC123-Gateway/releases) · [Build status](https://github.com/s46991555/VNC123-Gateway/actions/workflows/release.yml)

![VNC123-Gateway window with the English language option selected](docs/screenshots/main-window.en.jpg)

Choose **繁體中文** or **English** from the top-right menu. Traditional Chinese is the default. Your choice applies immediately and is restored the next time you open the application. Keep `Data/ui-language.txt` when upgrading to retain the setting.

## Connection path

~~~mermaid
flowchart LR
    Viewer["Viewer"] -->|"TCP 5901"| Gateway["Gateway"]
    Agent["Agent"] -->|"HTTP / WebSocket 8080"| Gateway
    Agent -->|"Mode I"| Repeater["Local Repeater"]
    Repeater --> Server["VNC Server"]
~~~

The Gateway supports WebSocket streaming with HTTP polling fallback. The launcher manages the Windows service and opens its logs.

## Quick start

1. Extract the ZIP and open `VNC123-Gateway.exe`. The first launch creates `config.json` with a random `Token`.
2. Copy the Gateway's `Token` to the Agent's `config.json` so both use the same value.
3. Open `VNC123-Gateway.exe`, enter the **Tunnel port** (default `8080`), choose **Start**, and approve the Windows UAC prompt. The launcher saves the port. Stop the service before changing it.
4. Point the Agent's `AHost` at the Gateway and set `TunnelPort` in the Agent's `config.json` to the same port. The example Viewer listener uses `127.0.0.1`. To reach it from another host, configure `ViewerListenAddress` for that deployment.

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

[VNC123-Agent](https://github.com/s46991555/VNC123-Agent) · [VNC123-Server](https://github.com/s46991555/VNC123-Server) · [VNC123-Viewer](https://github.com/s46991555/VNC123-Viewer)
