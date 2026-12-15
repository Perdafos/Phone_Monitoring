Unicode true
!ifndef EXE
  !define EXE "PhoneMonitor.exe"
!endif
!ifndef OUT
  !define OUT "PhoneMonitor-Setup.exe"
!endif

Name "Phone Monitor"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\PhoneMonitor"
RequestExecutionLevel user          ; tanpa admin
SetCompressor /SOLID lzma
Page instfiles
UninstPage instfiles

Section "Install"
  SetOutPath "$INSTDIR"
  File "/oname=PhoneMonitor.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$DESKTOP\Phone Monitor.lnk" "$INSTDIR\PhoneMonitor.exe"
  CreateDirectory "$SMPROGRAMS\Phone Monitor"
  CreateShortcut "$SMPROGRAMS\Phone Monitor\Phone Monitor.lnk" "$INSTDIR\PhoneMonitor.exe"
  CreateShortcut "$SMPROGRAMS\Phone Monitor\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PhoneMonitor" "DisplayName" "Phone Monitor"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PhoneMonitor" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  Exec '"$INSTDIR\PhoneMonitor.exe"'
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\Phone Monitor.lnk"
  RMDir /r "$SMPROGRAMS\Phone Monitor"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PhoneMonitor"
  RMDir /r "$INSTDIR"
SectionEnd
