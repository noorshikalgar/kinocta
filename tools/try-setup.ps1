# Installs quietly, opens the installed app, checks everything, and uninstalls.
# Refuses when Kinocta is already installed: that one belongs to a person.
#   pwsh tools/try-setup.ps1
$setup = Get-ChildItem "$PSScriptRoot\..\dist\Kinocta-Setup-*.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
$dir = "$env:LOCALAPPDATA\Programs\Kinocta"; $link = "$([Environment]::GetFolderPath('Programs'))\Kinocta.lnk"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Kinocta"
if ((Test-Path $dir) -or (Test-Path $key)) { "already installed, not touching it"; exit 1 }
$session = "$env:APPDATA\kinocta\config\session.json"; $before = Test-Path $session
$bad = 0
function Say($what, $ok) { if (-not $ok) { $script:bad++ }; "{0}  {1}" -f ($ok ? "ok " : "BAD"), $what }
$p = Start-Process $setup.FullName "/S" -PassThru -Wait
Say "setup ran" ($p.ExitCode -eq 0)
Say "files" ((Test-Path "$dir\kinocta.exe") -and (Test-Path "$dir\libmpv-2.dll") -and (Test-Path "$dir\uninstall.exe"))
Say "Start menu" ((Test-Path $link) -and (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath -eq "$dir\kinocta.exe")
Say "in the list of apps" ((Get-ItemProperty $key -ErrorAction SilentlyContinue).DisplayName -eq "Kinocta")
$app = Start-Process "$dir\kinocta.exe" -PassThru; Start-Sleep 5
$app.Refresh()
Say "app is open" (-not $app.HasExited -and $app.MainWindowTitle -eq "Kinocta" -and $app.Responding)
$engine = [IntPtr]::Zero
Say "video engine loads" ([Runtime.InteropServices.NativeLibrary]::TryLoad("$dir\libmpv-2.dll", [ref]$engine))
if ($engine -ne [IntPtr]::Zero) { [Runtime.InteropServices.NativeLibrary]::Free($engine) }
$p = Start-Process $setup.FullName "/S" -PassThru -Wait
Say "setup stops while the app is open" ($p.ExitCode -eq 2)
$app.CloseMainWindow() | Out-Null; if (-not $app.WaitForExit(4000)) { Stop-Process -Id $app.Id }; Start-Sleep 1
$p = Start-Process $setup.FullName "/S" -PassThru -Wait
Say "setup again over the old one" ($p.ExitCode -eq 0)
Start-Process "$dir\uninstall.exe" "/S" -Wait
for ($i = 0; $i -lt 40 -and (Test-Path $dir); $i++) { Start-Sleep -Milliseconds 250 }
Say "nothing left behind" (-not (Test-Path $dir) -and -not (Test-Path $link) -and -not (Test-Path $key))
Say "sign-in kept" ((Test-Path $session) -eq $before)
"setup test over, $bad bad"
exit [int]($bad -gt 0)
