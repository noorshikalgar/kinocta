# Makes dist\: the app, its video engine, and the setup program.
#   pwsh tools/pack.ps1
# Setup needs Python and NSIS: from fetch.ps1, on the PATH, or the copy Tauri keeps.
$root = (Resolve-Path "$PSScriptRoot\..").Path
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
# The folders of this computer, with its user name, stay out of the program.
$cargo = $env:CARGO_HOME ?? "$HOME\.cargo"; $rustup = $env:RUSTUP_HOME ?? "$HOME\.rustup"
# The C runtime goes inside, so a fresh Windows needs nothing else.
$env:CARGO_ENCODED_RUSTFLAGS = @("-C", "target-feature=+crt-static",
  "--remap-path-prefix=$root=kinocta", "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$rustup=rustup") -join [char]0x1f
# The same for the C code. Its compiler also gets Windows' short names (CARGO~1).
$sources = "$cargo\registry\src"
$short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($sources).ShortPath
$env:CL = "/d1trimfile:$sources\ /d1trimfile:$short\"
cargo +1.100.0 build --release --locked --manifest-path "$root\Cargo.toml" --target-dir "$root\target\pack"
if ($LASTEXITCODE) { exit 1 }
New-Item -ItemType Directory -Force "$root\dist" | Out-Null
Copy-Item "$root\target\pack\release\kinocta.exe", "$root\vendor\libmpv-2.dll" "$root\dist" -Force
$text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes("$root\dist\kinocta.exe")).Replace("`0", "")
if ($text.Contains($HOME, "OrdinalIgnoreCase")) { "The program holds a folder of this computer: $HOME"; exit 1 }
python "$PSScriptRoot\notices.py"
if ($LASTEXITCODE) { exit 1 }
$own = "$root\target\nsis\makensis.exe"
$nsis = (Test-Path $own) ? $own : (Get-Command makensis -ErrorAction SilentlyContinue).Source ?? "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
& $nsis /V2 "/DVERSION=$version" "/DROOT=$root" "$PSScriptRoot\installer.nsi"
if ($LASTEXITCODE) { exit 1 }
Get-ChildItem "$root\dist" | Select-Object Name, Length
