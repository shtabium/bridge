!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\shtabium" "" "URL:Shtabium Bridge"
  WriteRegStr SHCTX "Software\Classes\shtabium" "URL Protocol" ""
  WriteRegStr SHCTX "Software\Classes\shtabium\shell\open\command" "" '"$INSTDIR\bridge-manager.exe" --shtabium-link "%1"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ReadRegStr $0 SHCTX "Software\Classes\shtabium\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\bridge-manager.exe" --shtabium-link "%1"'
    DeleteRegKey SHCTX "Software\Classes\shtabium"
  ${EndIf}
!macroend
