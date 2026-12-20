!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.4.0-Alpha01"
!endif

!ifndef FILE_VERSION
  !define FILE_VERSION "0.4.0.0"
!endif

!ifndef EXE_PATH
  !define EXE_PATH "target\release\nada.exe"
!endif

!ifndef ICON_PATH
  !define ICON_PATH "src-tauri\icons\icon.ico"
!endif

!ifndef LICENSE_PATH
  !define LICENSE_PATH "..\LICENSE"
!endif

!ifndef PRIVACY_PATH
  !define PRIVACY_PATH "..\PRIVACY.txt"
!endif

!ifndef OUT_FILE
  !define OUT_FILE "release-extra\Nada_${VERSION}_x64-setup.exe"
!endif

Name "Nada"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Nada"
InstallDirRegKey HKCU "Software\Nada" "InstallDir"
RequestExecutionLevel user
Unicode True
BrandingText "Nada Desktop Player"

; Complete PE version metadata (reduces Defender / SmartScreen false-positives)
VIProductVersion "${FILE_VERSION}"
VIFileVersion "${FILE_VERSION}"
VIAddVersionKey /LANG=1033 "ProductName" "Nada Desktop Player"
VIAddVersionKey /LANG=1033 "CompanyName" "Ananda"
VIAddVersionKey /LANG=1033 "FileDescription" "Nada Desktop Player Installer"
VIAddVersionKey /LANG=1033 "FileVersion" "${FILE_VERSION}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright (c) Ananda"
VIAddVersionKey /LANG=1033 "OriginalFilename" "Nada_${VERSION}_x64-setup.exe"

!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME

!define MUI_PAGE_HEADER_TEXT "License Agreement (MIT)"
!define MUI_PAGE_HEADER_SUBTEXT "Please review the MIT License before installing Nada."
!define MUI_LICENSEPAGE_TEXT_TOP "Nada Desktop Player is open-source software licensed under the MIT License."
!define MUI_LICENSEPAGE_TEXT_BOTTOM "If you accept the terms of the MIT License, click I Agree to continue."
!insertmacro MUI_PAGE_LICENSE "${LICENSE_PATH}"

!define MUI_PAGE_HEADER_TEXT "Privacy Notice"
!define MUI_PAGE_HEADER_SUBTEXT "How Nada handles your data and local storage."
!define MUI_LICENSEPAGE_TEXT_TOP "Please review Nada's privacy practices before continuing."
!define MUI_LICENSEPAGE_TEXT_BOTTOM "Click Next to acknowledge and continue with the installation."
!define MUI_LICENSEPAGE_BUTTON "&Next >"
!insertmacro MUI_PAGE_LICENSE "${PRIVACY_PATH}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\nada.exe"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "Nada Desktop Player" SecMain
  ; Close any running Nada instance (old v0.1.x or hidden v0.2.x) before overwriting
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM nada.exe'
  Sleep 400

  ; Remove legacy v0.1.x Start Menu shortcut so Start Menu launches the new install
  Delete "$SMPROGRAMS\Nada.lnk"

  SetOutPath "$INSTDIR"
  File "${EXE_PATH}"
  File "${ICON_PATH}"
  File "${LICENSE_PATH}"
  File "${PRIVACY_PATH}"

  WriteRegStr HKCU "Software\Nada" "InstallDir" "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Nada"
  CreateShortcut "$SMPROGRAMS\Nada\Nada.lnk" "$INSTDIR\nada.exe" "" "$INSTDIR\icon.ico" 0
  CreateShortcut "$DESKTOP\Nada.lnk" "$INSTDIR\nada.exe" "" "$INSTDIR\icon.ico" 0

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "DisplayName" "Nada"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "Publisher" "Ananda"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada" "NoRepair" 1

  ; Notify Windows Shell to refresh shortcut & taskbar icon cache immediately
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  nsExec::ExecToLog '"$SYSDIR\ie4uinit.exe" -show'
SectionEnd

Section "Uninstall"
  ; Close any running Nada instance (including hidden tray instance) before deleting files
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM nada.exe'
  Sleep 400

  Delete "$INSTDIR\nada.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\PRIVACY.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Nada\Nada.lnk"
  RMDir "$SMPROGRAMS\Nada"
  Delete "$DESKTOP\Nada.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nada"
  DeleteRegKey HKCU "Software\Nada"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  nsExec::ExecToLog '"$SYSDIR\ie4uinit.exe" -show'
SectionEnd
