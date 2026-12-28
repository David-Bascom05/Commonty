; Windows keeps a program's icon cached by its path, so an update would go on
; showing the old one: tell the shell its icons changed (SHCNE_ASSOCCHANGED)
!macro NSIS_HOOK_POSTINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

; The private networks' service, if this person had it set up: Windows asks for
; an administrator, as it did then. An update keeps it. Without a yes it stays,
; with no adapter and not running
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\commonty-network-adapter.exe" ask-remove'
  ${EndIf}
!macroend
