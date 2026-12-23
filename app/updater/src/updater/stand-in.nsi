; The test's installer (self_update.rs): the app's own hooks around the two
; files of a stand-in app. Built with /DHOOKS, /DDIR, /DNEW, /DVERSION,
; /DPRODUCTNAME, /DBUNDLEID and /DOUT
!include LogicLib.nsh
!include FileFunc.nsh
!include "${HOOKS}"
Name "${PRODUCTNAME}"
OutFile "${OUT}"
InstallDir "${DIR}"
RequestExecutionLevel user
SilentInstall silent
SetCompress off

Section
  ; the app that started this is ending
  Sleep 3000
  !insertmacro NSIS_HOOK_PREINSTALL
  SetOutPath $INSTDIR
  ; the power goes with the app half written: nothing after this happens
  ${If} ${FileExists} "$INSTDIR\cut-here"
    Delete "$INSTDIR\cut-here"
    FileOpen $0 "$INSTDIR\app.exe" w
    FileWrite $0 "half an app"
    FileClose $0
    Quit
  ${EndIf}
  File /oname=app.exe "${NEW}"
  FileOpen $0 "$INSTDIR\version.txt" w
  FileWrite $0 "${VERSION}"
  FileClose $0
  !insertmacro NSIS_HOOK_POSTINSTALL
SectionEnd
