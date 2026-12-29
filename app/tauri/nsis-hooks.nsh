; Windows keeps a program's icon cached by its path, so an update would go on
; showing the old one: tell the shell its icons changed (SHCNE_ASSOCCHANGED)
!macro NSIS_HOOK_POSTINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ; commonty:// links (the web page of an invite) open the app. "--link" says
  ; that one link follows and nothing else (main.rs)
  WriteRegStr SHCTX "Software\Classes\commonty" "" "URL:Commonty"
  WriteRegStr SHCTX "Software\Classes\commonty" "URL Protocol" ""
  WriteRegStr SHCTX "Software\Classes\commonty\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --link "%1"'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey SHCTX "Software\Classes\commonty"
  ${EndIf}
!macroend
