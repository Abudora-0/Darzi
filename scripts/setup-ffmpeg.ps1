# Copies ffmpeg and ffprobe from PATH into the sidecar folder with the names Tauri expects.
$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot '..\src-tauri\binaries'
New-Item -ItemType Directory -Force $target | Out-Null
foreach ($tool in 'ffmpeg', 'ffprobe') {
    $source = (Get-Command $tool -CommandType Application | Select-Object -First 1).Source
    Copy-Item $source (Join-Path $target "$tool-x86_64-pc-windows-msvc.exe") -Force
    Write-Output "$tool copied from $source"
}
