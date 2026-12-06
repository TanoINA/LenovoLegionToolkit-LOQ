; -------------------------------------------------------------------------
; Lenovo Legion Toolkit (Pure Rust + Pluto Edition) - NSIS Modern Installer
; Zero .NET Desktop Runtime required.
; -------------------------------------------------------------------------

!ifndef VERSION
  !define VERSION "2.38.0.0-loq-rust"
!endif

!ifndef NUMERIC_VERSION
  !define NUMERIC_VERSION "2.38.0.0"
!endif

!ifndef BUILD_DATE
  !define BUILD_DATE "20261207"
!endif

!define PRODUCT_NAME "Lenovo Legion Toolkit"
!define PRODUCT_NAME_COMPACT "LenovoLegionToolkit"
!define PRODUCT_PUBLISHER "Tano / LenovoLegionToolkit-Team"
!define PRODUCT_WEB_SITE "https://github.com/LenovoLegionToolkit-Team/LenovoLegionToolkit"
!define PRODUCT_EXE "Lenovo Legion Toolkit.exe"
!define PRODUCT_DIR_REGKEY "Software\Microsoft\Windows\CurrentVersion\App Paths\${PRODUCT_EXE}"
!define PRODUCT_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME_COMPACT}"
!define PRODUCT_MUTEX "LenovoLegionToolkit_Mutex_6efcc882-924c-4cbc-8fec-f45c25696f98"

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel admin

Name "${PRODUCT_NAME} v${VERSION}"
OutFile "build_installer\LenovoLegionToolkitSetup-v${VERSION}_Build${BUILD_DATE}_NSIS.exe"
InstallDir "$PROGRAMFILES64\${PRODUCT_NAME_COMPACT}"
InstallDirRegKey HKLM "${PRODUCT_DIR_REGKEY}" ""

VIProductVersion "${NUMERIC_VERSION}"
VIAddVersionKey "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey "CompanyName" "${PRODUCT_PUBLISHER}"
VIAddVersionKey "LegalCopyright" "Copyright (C) 2026 Lenovo Legion Toolkit Contributors (GNU GPL v3)"
VIAddVersionKey "FileDescription" "${PRODUCT_NAME} Pure Rust + Pluto Setup (No .NET Required)"
VIAddVersionKey "FileVersion" "${NUMERIC_VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!include "MUI2.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "..\..\InnoDependencies\Images\setup_icon.ico"
!define MUI_UNICON "..\..\InnoDependencies\Images\setup_icon.ico"
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "Welcome to ${PRODUCT_NAME} (Pure Rust + Pluto) Setup"
!define MUI_WELCOMEPAGE_TEXT "This will install ${PRODUCT_NAME} v${VERSION} on your computer.$\r$\n$\r$\n100% Native Rust + Slint Fluent UI + Embedded PlutoLang 0.13.3 Scripting.$\r$\nZero .NET Runtime required.$\r$\n$\r$\nClick Next to continue."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_RUN "$INSTDIR\${PRODUCT_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${PRODUCT_NAME}"
!define MUI_FINISHPAGE_LINK "Visit GitHub Repository"
!define MUI_FINISHPAGE_LINK_LOCATION "${PRODUCT_WEB_SITE}"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Indonesian"

Section "!Lenovo Legion Toolkit (Core Native Binaries)" SecMain
  SectionIn RO
  SetRegView 64

  DetailPrint "Stopping existing processes..."
  nsExec::Exec 'taskkill /IM "${PRODUCT_EXE}"'
  Sleep 800
  nsExec::Exec 'taskkill /F /IM "${PRODUCT_EXE}"'

  SetOutPath "$INSTDIR"
  DetailPrint "Extracting native Rust binaries..."
  File /r "staging\*.*"
  File "..\..\LICENSE"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "${PRODUCT_DIR_REGKEY}" "" "$INSTDIR\${PRODUCT_EXE}"
  WriteRegStr HKLM "${PRODUCT_DIR_REGKEY}" "Path" "$INSTDIR"

  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "DisplayIcon" "$INSTDIR\${PRODUCT_EXE}"
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "HelpLink" "${PRODUCT_WEB_SITE}"
  WriteRegStr HKLM "${PRODUCT_UNINST_KEY}" "URLInfoAbout" "${PRODUCT_WEB_SITE}"
  WriteRegDWORD HKLM "${PRODUCT_UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${PRODUCT_UNINST_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${PRODUCT_UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "Start Menu Shortcut" SecStartMenu
  SetRegView 64
  CreateDirectory "$SMPROGRAMS\${PRODUCT_NAME}"
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_EXE}" "" "$INSTDIR\${PRODUCT_EXE}" 0
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall ${PRODUCT_NAME}.lnk" "$INSTDIR\uninstall.exe" "" "$INSTDIR\uninstall.exe" 0
SectionEnd

Section "Desktop Shortcut" SecDesktop
  SetRegView 64
  CreateShortcut "$DESKTOP\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_EXE}" "" "$INSTDIR\${PRODUCT_EXE}" 0
SectionEnd

Section "Uninstall"
  SetRegView 64
  nsExec::Exec 'taskkill /IM "${PRODUCT_EXE}"'
  Sleep 800
  nsExec::Exec 'taskkill /F /IM "${PRODUCT_EXE}"'
  Delete "$DESKTOP\${PRODUCT_NAME}.lnk"
  RMDir /r "$SMPROGRAMS\${PRODUCT_NAME}"
  DeleteRegKey HKLM "${PRODUCT_UNINST_KEY}"
  DeleteRegKey HKLM "${PRODUCT_DIR_REGKEY}"
  RMDir /r "$INSTDIR"
SectionEnd
