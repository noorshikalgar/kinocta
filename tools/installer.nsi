; Kinocta setup: for this user only, no administrator needed.
; Built by tools/pack.ps1, which passes VERSION and ROOT.
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Kinocta"

Name "Kinocta"
OutFile "${ROOT}\dist\Kinocta-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\Kinocta"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Kinocta ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Kinocta"
VIAddVersionKey "FileDescription" "Kinocta setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "${ROOT}\assets\icon\icon.ico"
!define MUI_UNICON "${ROOT}\assets\icon\icon.ico"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\kinocta.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open Kinocta"

!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows locks a running exe: wait until the person has closed it.
!macro WAIT_CLOSED un
Function ${un}WaitClosed
  again:
    IfFileExists "$INSTDIR\kinocta.exe" 0 done
    ClearErrors
    FileOpen $0 "$INSTDIR\kinocta.exe" a
    IfErrors 0 free
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Kinocta is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY again
    SetErrorLevel 2
    Quit
  free:
    FileClose $0
  done:
FunctionEnd
!macroend
!insertmacro WAIT_CLOSED ""
!insertmacro WAIT_CLOSED "un."

Section "Kinocta (needed)"
  SectionIn RO
  Call WaitClosed
  SetOutPath "$INSTDIR"
  File "${ROOT}\dist\kinocta.exe"
  File "${ROOT}\dist\libmpv-2.dll"
  File "${ROOT}\dist\THIRD-PARTY.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Kinocta.lnk" "$INSTDIR\kinocta.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Kinocta"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\kinocta.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Section /o "Desktop shortcut"
  CreateShortcut "$DESKTOP\Kinocta.lnk" "$INSTDIR\kinocta.exe"
SectionEnd

Section "Uninstall"
  Call un.WaitClosed
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also forget your sign-in on this computer?$\n$\nYour films and places stay on your server." /SD IDNO IDNO keep
    ExecWait '"$INSTDIR\kinocta.exe" --forget-sign-in'
  keep:
  ; Only what setup put there, never the whole folder.
  Delete "$INSTDIR\kinocta.exe"
  Delete "$INSTDIR\libmpv-2.dll"
  Delete "$INSTDIR\THIRD-PARTY.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Kinocta.lnk"
  Delete "$DESKTOP\Kinocta.lnk"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
