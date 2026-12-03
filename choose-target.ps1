$targetText = Read-Host 'Target IPv4 address'
$targetIp = $null
if (-not [System.Net.IPAddress]::TryParse($targetText, [ref]$targetIp) -or $targetIp.AddressFamily -ne [System.Net.Sockets.AddressFamily]::InterNetwork) { Write-Host 'Invalid IPv4 address'; Read-Host 'Press Enter'; exit 1 }
$portText = Read-Host 'VNC port [5900]'
if ([string]::IsNullOrWhiteSpace($portText)) { $portText = '5900' }
$targetPort = 0
if (-not [int]::TryParse($portText, [ref]$targetPort) -or $targetPort -lt 1 -or $targetPort -gt 65535) { Write-Host 'Invalid port'; Read-Host 'Press Enter'; exit 1 }
$viewerPath = Join-Path $PSScriptRoot 'Viewer/vncviewer.exe'
$destination = '{0}::{1}' -f $targetIp.ToString(),$targetPort
Start-Process -FilePath $viewerPath -WorkingDirectory (Split-Path $viewerPath) -ArgumentList @('-connect', $destination, '-proxy', '127.0.0.1::5901')
