; UnifyChat setup.nsi — Windows 安装包脚本
!include "MUI2.nsh"

Name "UnifyChat"
OutFile "/workspace/unifychat-rs/dist/UnifyChat-Setup-0.2.0.exe"
InstallDir "$LOCALAPPDATA\Programs\UnifyChat"
InstallDirRegKey HKCU "Software\UnifyChat" "InstallDir"
RequestExecutionLevel user
Unicode True

VIProductVersion "0.2.0.0"
VIAddVersionKey /LANG=2052 "ProductName" "UnifyChat"
VIAddVersionKey /LANG=2052 "FileDescription" "跨 AI 编程工具会话聚合器"
VIAddVersionKey /LANG=2052 "FileVersion" "0.2.0"
VIAddVersionKey /LANG=2052 "ProductVersion" "0.2.0"

!define MUI_ICON "/workspace/unifychat-rs/src-tauri/icons/icon.ico"
!define MUI_UNICON "/workspace/unifychat-rs/src-tauri/icons/icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\UnifyChat.exe"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "Install"
  SetOutPath "$INSTDIR"
  File "/workspace/unifychat-rs/target/x86_64-pc-windows-msvc/release/unifychat.exe"
  File "/workspace/unifychat-rs/README.md"

  ; 开始菜单快捷方式
  CreateDirectory "$SMPROGRAMS\UnifyChat"
  CreateShortCut "$SMPROGRAMS\UnifyChat\UnifyChat.lnk" "$INSTDIR\UnifyChat.exe"
  ; 桌面快捷方式
  CreateShortCut "$DESKTOP\UnifyChat.lnk" "$INSTDIR\UnifyChat.exe"

  ; 卸载信息
  WriteRegStr HKCU "Software\UnifyChat" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\UnifyChat" "DisplayName" "UnifyChat"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\UnifyChat" "UninstallString" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\UnifyChat" "DisplayIcon" "$INSTDIR\UnifyChat.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\UnifyChat" "DisplayVersion" "0.2.0"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\UnifyChat.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\UnifyChat\UnifyChat.lnk"
  RMDir "$SMPROGRAMS\UnifyChat"
  Delete "$DESKTOP\UnifyChat.lnk"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\UnifyChat"
  DeleteRegKey HKCU "Software\UnifyChat"
SectionEnd
