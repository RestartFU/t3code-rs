Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!ifndef VERSION
  !error "VERSION is required"
!endif
!ifndef BINARY_DIR
  !error "BINARY_DIR is required"
!endif
!ifndef OUTPUT
  !error "OUTPUT is required"
!endif
!ifndef ICON
  !error "ICON is required"
!endif

!define PRODUCT "t3code-rs"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT}"

Name "${PRODUCT}"
OutFile "${OUTPUT}"
Icon "${ICON}"
UninstallIcon "${ICON}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT}"
InstallDirRegKey HKCU "Software\${PRODUCT}" "InstallDir"
ShowInstDetails nevershow
ShowUninstDetails nevershow
BrandingText "${PRODUCT} ${VERSION} (unofficial)"

Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
  nsExec::Exec 'taskkill /F /IM t3code-desktop.exe'
  nsExec::Exec 'taskkill /F /IM t3code-daemon.exe'
  SetOutPath "$INSTDIR"
  File "${BINARY_DIR}\t3code-desktop.exe"
  File "${BINARY_DIR}\t3code-daemon.exe"
  File /oname=t3code-rs.ico "${ICON}"
  WriteUninstaller "$INSTDIR\Uninstall t3code-rs.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\t3code-desktop.exe" "" "$INSTDIR\t3code-rs.ico"
  CreateShortcut "$DESKTOP\${PRODUCT}.lnk" "$INSTDIR\t3code-desktop.exe" "" "$INSTDIR\t3code-rs.ico"
  WriteRegStr HKCU "Software\${PRODUCT}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "t3code-rs (unofficial)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\t3code-rs.ico"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall t3code-rs.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall t3code-rs.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  IfSilent +2
  Exec '"$INSTDIR\t3code-desktop.exe"'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM t3code-desktop.exe'
  nsExec::Exec 'taskkill /F /IM t3code-daemon.exe'
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$DESKTOP\${PRODUCT}.lnk"
  Delete "$INSTDIR\t3code-desktop.exe"
  Delete "$INSTDIR\t3code-daemon.exe"
  Delete "$INSTDIR\t3code-rs.ico"
  Delete "$INSTDIR\Uninstall t3code-rs.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\${PRODUCT}"
SectionEnd
