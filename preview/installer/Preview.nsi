; Standalone preview, separate from the Inno Setup installation.
Unicode true
!ifndef PREVIEW_VERSION
!define PREVIEW_VERSION "0.3.5"
!endif
RequestExecutionLevel user
ManifestDPIAware true
!ifdef NATIVE_BUNDLE
SetCompress off
!else
SetCompressor /SOLID lzma
!endif
!include "MUI2.nsh"
!include "x64.nsh"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Preview.Local"
Name "Path Preview ${PREVIEW_VERSION}"
Caption "native. / Path"
OutFile "..\dist\Path-Preview-Setup-${PREVIEW_VERSION}-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\native Path Preview Local"
!define MUI_ICON "..\assets\path.ico"
!define MUI_UNICON "..\assets\path.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "art\setup-side.bmp"
!define MUI_WELCOMEPAGE_TITLE "Path"
!define MUI_WELCOMEPAGE_TEXT "Файловый менеджер для Windows 11.$\r$\n$\r$\nPath работает самостоятельно. Если установлен Flow, передачу файлов можно открыть из строки состояния.$\r$\n$\r$\nПеред установкой закройте предыдущую версию Path Preview."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Path.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Открыть Path"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Нужна 64-разрядная версия Windows 11."
    Abort
  ${EndIf}
FunctionEnd
Section
  SetRegView 64
  SetShellVarContext current
  SetOutPath "$INSTDIR\licenses"
  File "..\licenses\rustyfiles.txt"
  File "..\licenses\gpui-apache.txt"
  File /oname=Inter-OFL.txt "..\vendor\native-sdk\crates\native-ui\assets\fonts\OFL.txt"
  SetOutPath "$INSTDIR"
  File "..\THIRD_PARTY_NOTICES.md"
  File "..\target\x86_64-pc-windows-gnu\fast\Path.exe"
  FileOpen $0 "$INSTDIR\installed.path" w
  FileWrite $0 "native.Path.Preview"
  FileClose $0
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${ARP}" "DisplayName" "Path Preview ${PREVIEW_VERSION}"
  WriteRegStr HKCU "${ARP}" "DisplayVersion" "${PREVIEW_VERSION}"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\Path.exe"
  WriteRegStr HKCU "${ARP}" "Publisher" "native."
  WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  CreateDirectory "$SMPROGRAMS\native."
  Delete "$SMPROGRAMS\native.\Path Preview 0.3.1.lnk"
  Delete "$SMPROGRAMS\native.\Path Preview 0.3.2.lnk"
  Delete "$SMPROGRAMS\native.\Path Preview 0.3.3.lnk"
  Delete "$SMPROGRAMS\native.\Path Preview 0.3.4.lnk"
  CreateShortcut "$SMPROGRAMS\native.\Path Preview ${PREVIEW_VERSION}.lnk" "$INSTDIR\Path.exe"
  ClearErrors
  ExecWait '"$INSTDIR\Path.exe" --native-register-preview' $0
  IfErrors failed
  StrCmp $0 0 ok
  failed:
    MessageBox MB_OK|MB_ICONSTOP "Не удалось подключить Path к другим приложениям."
    Abort
  ok:
SectionEnd
Section "Uninstall"
  SetRegView 64
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\Path.exe"
  IfErrors 0 +3
  MessageBox MB_OK|MB_ICONSTOP "Закройте Path и повторите удаление."
  Abort
  Delete "$INSTDIR\installed.path"
  Delete "$SMPROGRAMS\native.\Path Preview ${PREVIEW_VERSION}.lnk"
  Delete "$INSTDIR\licenses\Inter-OFL.txt"
  Delete "$INSTDIR\licenses\rustyfiles.txt"
  Delete "$INSTDIR\licenses\gpui-apache.txt"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  RMDir "$INSTDIR\licenses"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${ARP}"
SectionEnd
