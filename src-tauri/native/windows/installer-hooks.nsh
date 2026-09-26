!macro NSIS_HOOK_POSTINSTALL
  IfFileExists "$INSTDIR\windows\OrisIdentity.msix" 0 oris_identity_done
  nsExec::ExecToStack 'powershell.exe -NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "$INSTDIR\windows\register-identity.ps1" -Action Register -InstallDirectory "$INSTDIR"'
  Pop $0
  Pop $1
  ${If} $0 != 0
    DetailPrint "ORIS installed, but notification package identity registration failed: $1"
    MessageBox MB_OK|MB_ICONEXCLAMATION "ORIS was installed. Windows notification listening is unavailable because its identity package could not be registered. Check certificate trust and Windows version; other message sources remain available." /SD IDOK
  ${EndIf}
  oris_identity_done:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  IfFileExists "$INSTDIR\windows\identity.json" 0 oris_identity_uninstall_done
  nsExec::ExecToStack 'powershell.exe -NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "$INSTDIR\windows\register-identity.ps1" -Action Unregister -InstallDirectory "$INSTDIR"'
  Pop $0
  Pop $1
  ${If} $0 != 0
    DetailPrint "Could not unregister ORIS package identity: $1"
  ${EndIf}
  oris_identity_uninstall_done:
!macroend
