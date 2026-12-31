# Fetches what pack.ps1 needs and the repository does not hold: the video
# engine into vendor\, and NSIS into target\nsis. Both must be exactly these
# files. The workflow `windows` uses it; it also works on your own computer.
#   pwsh tools/fetch.ps1
$ErrorActionPreference = "Stop"; $ProgressPreference = "SilentlyContinue"
$root = (Resolve-Path "$PSScriptRoot\..").Path
$work = "$root\target\fetch"; New-Item -ItemType Directory -Force $work | Out-Null
function Test-Sum($file, $sum) { (Test-Path $file) -and (Get-FileHash $file -Algorithm SHA256).Hash -eq $sum }

# A new engine: change these, and the text about it in notices.py.
$engine = "$root\vendor\libmpv-2.dll"
$engineSum = "6d98235c7dd161ec8224438334ec73228cf515bd6ff27f4455c8effd7c47990a"
$from = @(
  "https://github.com/zhongfly/mpv-winbuild/releases/download/2026-12-28-ec8b33a694/mpv-dev-lgpl-x86_64-20261228-git-ec8b33a694.7z"
  # Those builds are deleted after about a month. This setup has the same engine.
  "https://github.com/noorshikalgar/kinocta/releases/download/v0.3.0/Kinocta-Setup-0.3.0.exe"
)
if (-not (Test-Sum $engine $engineSum)) {
  if (Test-Path $engine) { "vendor\libmpv-2.dll is another build. Move it away first."; exit 1 }
  $zip = (Get-Command 7z -ErrorAction SilentlyContinue).Source ?? "$env:ProgramFiles\7-Zip\7z.exe"
  foreach ($url in $from) {
    try {
      Invoke-WebRequest $url -OutFile "$work\engine" -MaximumRetryCount 3 -RetryIntervalSec 5
      & $zip e -y "-o$work" "$work\engine" libmpv-2.dll | Out-Null
      if (Test-Sum "$work\libmpv-2.dll" $engineSum) { Move-Item "$work\libmpv-2.dll" $engine; break }
      "Not the engine that was expected: $url"
    } catch { "$url`: $_" }
  }
  if (-not (Test-Sum $engine $engineSum)) { "The video engine could not be fetched."; exit 1 }
}
"engine: ok"

$nsis = "$root\target\nsis"
if (-not (Test-Path "$nsis\makensis.exe")) {
  Invoke-WebRequest "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.11/nsis-3.11.zip" -OutFile "$work\nsis.zip" -MaximumRetryCount 3 -RetryIntervalSec 5
  if (-not (Test-Sum "$work\nsis.zip" "c7d27f780ddb6cffb4730138cd1591e841f4b7edb155856901cdf5f214394fa1")) { "Not the NSIS that was expected."; exit 1 }
  Expand-Archive "$work\nsis.zip" $work -Force
  Move-Item "$work\nsis-3.11" $nsis
}
"NSIS: ok"
