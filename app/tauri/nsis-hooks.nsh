; An update is written beside the app and put in its place at the end, so a
; power cut leaves the app that was there, whole. Tauri's installer copies
; its files by relative name after the first hook, so they land in the folder
; that hook chooses. Only for updates (the app's own, /UPDATE): a first
; install makes shortcuts, which would start in that folder

; one file moved into place, on the disk first
!macro COMMONTY_PUT NAME
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\new-version\${NAME}", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .R2'
  System::Call 'kernel32::FlushFileBuffers(p R2)'
  System::Call 'kernel32::CloseHandle(p R2)'
  ; replacing what is there, and on the disk before it returns
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\new-version\${NAME}", w "$INSTDIR\${NAME}", i 9) i .R3'
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${If} $UpdateMode = 1
    SetOutPath "$INSTDIR\new-version"
  ${EndIf}
!macroend

; The commands beside the app go first and the app last: cut between, the
; app is still the old one, and its next check installs the whole again
!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode = 1
    Push $R0
    Push $R1
    Push $R2
    Push $R3
    SetOutPath $INSTDIR
    Delete "$INSTDIR\*.old"
    FindFirst $R0 $R1 "$INSTDIR\new-version\*.*"
    ${DoWhile} $R1 != ""
      ${If} $R1 != "."
      ${AndIf} $R1 != ".."
      ${AndIf} $R1 != "${MAINBINARYNAME}.exe"
        !insertmacro COMMONTY_PUT $R1
        ${If} $R3 = 0
          ; a command that is running cannot be written over, only renamed
          Rename "$INSTDIR\$R1" "$INSTDIR\$R1.old"
          Rename "$INSTDIR\new-version\$R1" "$INSTDIR\$R1"
        ${EndIf}
      ${EndIf}
      FindNext $R0 $R1
    ${Loop}
    FindClose $R0
    !insertmacro COMMONTY_PUT "${MAINBINARYNAME}.exe"
    ${If} $R3 = 0
      Abort "the new version could not be put in place"
    ${EndIf}
    RMDir "$INSTDIR\new-version"
    Pop $R3
    Pop $R2
    Pop $R1
    Pop $R0
  ${EndIf}
  ; Windows keeps a program's icon cached by its path, so an update would go on
  ; showing the old one: tell the shell its icons changed (SHCNE_ASSOCCHANGED)
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

; what a cut update left, so that the app's folder goes with the app
!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\new-version\*.*"
  RMDir "$INSTDIR\new-version"
  Delete "$INSTDIR\*.old"
  RMDir "$INSTDIR"
!macroend
