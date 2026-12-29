# Makes dist\: the app, its video engine, and the setup program.
#   pwsh tools/pack.ps1
# Setup needs Python and NSIS: on the PATH, or the copy Tauri keeps.
$root = (Resolve-Path "$PSScriptRoot\..").Path
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
# The folders of this computer, with its user name, stay out of the program.
$cargo = $env:CARGO_HOME ?? "$HOME\.cargo"; $rustup = $env:RUSTUP_HOME ?? "$HOME\.rustup"
# The C runtime goes inside, so a fresh Windows needs nothing else.
$env:CARGO_ENCODED_RUSTFLAGS = @("-C", "target-feature=+crt-static",
  "--remap-path-prefix=$root=kinocta", "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$rustup=rustup") -join [char]0x1f
cargo +1.100.0 build --release --manifest-path "$root\Cargo.toml" --target-dir "$root\target\pack"
if ($LASTEXITCODE) { exit 1 }
New-Item -ItemType Directory -Force "$root\dist" | Out-Null
Copy-Item "$root\target\pack\release\kinocta.exe", "$root\vendor\libmpv-2.dll" "$root\dist" -Force
python "$PSScriptRoot\notices.py"
if ($LASTEXITCODE) { exit 1 }
$nsis = (Get-Command makensis -ErrorAction SilentlyContinue).Source ?? "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
& $nsis /V2 "/DVERSION=$version" "/DROOT=$root" "$PSScriptRoot\installer.nsi"
if ($LASTEXITCODE) { exit 1 }
Get-ChildItem "$root\dist" | Select-Object Name, Length
