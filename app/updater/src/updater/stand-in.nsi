; The test's installer (self_update.rs): the app's own hooks around the files
; of a stand-in app, laid out as Tauri's installer lays out its Section
; Install. Built with /DHOOKS, /DDIR, /DNEW, /DHELPER and /DOUT
!include LogicLib.nsh
!include FileFunc.nsh
!define MAINBINARYNAME "app"
!include "${HOOKS}"
Name "Commonty self-update test"
OutFile "${OUT}"
InstallDir "${DIR}"
RequestExecutionLevel user
SilentInstall silent
SetCompress off
Var UpdateMode

Function .onInit
  StrCpy $UpdateMode 0
  ClearErrors
  ${GetOptions} $CMDLINE "/UPDATE" $0
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

Section
  ; the app that started this is ending
  Sleep 3000
  SetOutPath $INSTDIR
  !insertmacro NSIS_HOOK_PREINSTALL
  File "/oname=helper.exe" "${HELPER}"
  ; the power goes with the app half written: nothing after this happens
  ${If} ${FileExists} "$INSTDIR\cut-here"
    Delete "$INSTDIR\cut-here"
    FileOpen $0 "$OUTDIR\${MAINBINARYNAME}.exe" w
    FileWrite $0 "half an app"
    FileClose $0
    Quit
  ${EndIf}
  File "/oname=${MAINBINARYNAME}.exe" "${NEW}"
  !insertmacro NSIS_HOOK_POSTINSTALL
SectionEnd
