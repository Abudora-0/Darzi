# Copies ffmpeg and ffprobe into the sidecar folder with the names Tauri expects.
# Takes them from the folder in -From, or from PATH.
param([string]$From)
$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot '..\src-tauri\binaries'
New-Item -ItemType Directory -Force $target | Out-Null

function Find-Tool($name) {
    if ($From) { return (Resolve-Path (Join-Path $From "$name.exe")).Path }
    (Get-Command $name -CommandType Application | Select-Object -First 1).Source
}

# Without dup_frames a window that stands still gives an empty recording.
$help = & (Find-Tool 'ffmpeg') -hide_banner -h filter=gfxcapture | Out-String
if ($help -notmatch 'dup_frames') {
    throw 'This FFmpeg cannot record windows that stand still. Use a build whose gfxcapture filter has dup_frames, see README.md.'
}

foreach ($tool in 'ffmpeg', 'ffprobe') {
    $source = Find-Tool $tool
    $copy = Join-Path $target "$tool-x86_64-pc-windows-msvc.exe"
    # The old file may be a hard link that another checkout shares, so it is replaced and not written into.
    Copy-Item $source "$copy.new" -Force
    Move-Item "$copy.new" $copy -Force
    Write-Output "$tool copied from $source"
}
