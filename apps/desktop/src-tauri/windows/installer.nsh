; Installer hooks for AISO.
;
; AISO is a tray application: closing its window hides it instead of exiting.
; The default installer logic can therefore fail with
; "Insufficient permissions to close AISO". These hooks terminate any running
; instance before files are replaced or removed.
;
; taskkill is a standard Windows tool; the process is the user's own AISO and
; its SQLite database recovers cleanly from a forced stop (WAL).

!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /IM aiso-desktop.exe /T'
  Pop $0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /F /IM aiso-desktop.exe /T'
  Pop $0
!macroend
