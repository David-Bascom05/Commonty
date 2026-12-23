; The installer writes the app's files where they are, so a power cut part
; way leaves half an app. Before it writes, it keeps itself aside and is named
; in RunOnce, so the next sign-in runs it again; once it has finished, both
; go. The "!" keeps the entry until that run has ended
!define /ifndef COMMONTY_RUNONCE "Software\Microsoft\Windows\CurrentVersion\RunOnce"

!macro NSIS_HOOK_PREINSTALL
  ; the installer asks this after the hook: asked first, so that one the person
  ; calls off queues nothing
  !ifmacrodef CheckIfAppIsRunning
    !insertmacro CheckIfAppIsRunning "${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !endif
  Push $R0
  ${If} $EXEPATH != "$LOCALAPPDATA\${BUNDLEID}.setup.exe"
    CopyFiles /SILENT "$EXEPATH" "$LOCALAPPDATA\${BUNDLEID}.setup.exe"
  ${EndIf}
  ; an update stays one: it keeps the person's shortcuts as they are
  ClearErrors
  ${GetOptions} $CMDLINE "/UPDATE" $R0
  ${If} ${Errors}
    StrCpy $R0 "/P"
  ${Else}
    StrCpy $R0 "/P /UPDATE"
  ${EndIf}
  WriteRegStr HKCU "${COMMONTY_RUNONCE}" "!${PRODUCTNAME}" '"$LOCALAPPDATA\${BUNDLEID}.setup.exe" $R0'
  Pop $R0
!macroend

; an app taken off is not put back at the next sign-in
!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegValue HKCU "${COMMONTY_RUNONCE}" "!${PRODUCTNAME}"
!macroend

; Windows keeps a program's icon cached by its path, so an update would go on
; showing the old one: tell the shell its icons changed (SHCNE_ASSOCCHANGED)
!macro NSIS_HOOK_POSTINSTALL
  DeleteRegValue HKCU "${COMMONTY_RUNONCE}" "!${PRODUCTNAME}"
  ; the run RunOnce started cannot remove itself: the next install writes over it
  Delete "$LOCALAPPDATA\${BUNDLEID}.setup.exe"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
