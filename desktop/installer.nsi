; Makes target/Kasic-<version>-setup.exe from the release build: makensis installer.nsi
; Installs for the current user only, so Windows never asks for an administrator.
Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define EXE "target\release\kasic-desktop.exe"
; Google's sign-in page needs this file beside the exe; the webview2-com-sys crate brings it
!system 'for /r target\release\build %d in (x64\WebView2Loader.dll) do @if exist "%d" copy /y "%d" target\release\ >nul' = 0
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Kasic"
; the version lives in Cargo.toml only; build.rs puts it in the exe
!getdllversion "${EXE}" V_
!define VERSION "${V_1}.${V_2}.${V_3}"

Name "Kasic"
OutFile "target\Kasic-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Kasic"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
BrandingText "Kasic ${VERSION}"
VIProductVersion "${V_1}.${V_2}.${V_3}.${V_4}"
VIAddVersionKey "ProductName" "Kasic"
VIAddVersionKey "FileDescription" "Kasic setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-3.0"

!include MUI2.nsh
!include FileFunc.nsh
!define MUI_ICON "assets\icon.ico"
!define MUI_UNICON "assets\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Kasic.exe"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Put Kasic on the desktop"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopShortcut
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows locks a running program's file: ask to close Kasic rather than fail halfway.
!macro WaitUntilClosed
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\Kasic.exe"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\Kasic.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Kasic is still open. Close it, then press Retry." /SD IDCANCEL IDRETRY +3
    SetErrorLevel 2
    Quit
  ${Loop}
!macroend

Section
  !insertmacro WaitUntilClosed
  SetOutPath "$INSTDIR"
  File "/oname=Kasic.exe" "${EXE}"
  File "target\release\WebView2Loader.dll"
  File "/oname=LICENSE.txt" "..\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Kasic.lnk" "$INSTDIR\Kasic.exe"

  ; invites: the "Open in Kasic" button on kasic.kaye.my.id/join
  WriteRegStr HKCU "Software\Classes\kasic" "" "URL:Kasic invite"
  WriteRegStr HKCU "Software\Classes\kasic" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\kasic\shell\open\command" "" '"$INSTDIR\Kasic.exe" "%1"'

  WriteRegStr HKCU "${KEY}" "DisplayName" "Kasic"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Kasic.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Function DesktopShortcut
  CreateShortcut "$DESKTOP\Kasic.lnk" "$INSTDIR\Kasic.exe"
FunctionEnd

Section "Uninstall"
  !insertmacro WaitUntilClosed
  ; only our own files: the folder stays if anything else is in it
  Delete "$INSTDIR\Kasic.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Kasic.lnk"
  Delete "$DESKTOP\Kasic.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "Software\Classes\kasic"
  ; the sign-in never stays behind; downloads and settings only go when asked
  Delete "$LOCALAPPDATA\Kasic\account"
  RMDir /r "$LOCALAPPDATA\Kasic\webview"
  RMDir /r "$LOCALAPPDATA\Kasic\lyrics"
  RMDir /r "$LOCALAPPDATA\Kasic\karaoke"
  ${If} ${FileExists} "$LOCALAPPDATA\Kasic\settings.json"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your downloaded songs and settings?" /SD IDNO IDNO Keep
    Delete "$LOCALAPPDATA\Kasic\downloads\*.audio"
    RMDir "$LOCALAPPDATA\Kasic\downloads"
    Delete "$LOCALAPPDATA\Kasic\settings.json"
    Keep:
  ${EndIf}
  RMDir "$LOCALAPPDATA\Kasic"
SectionEnd
