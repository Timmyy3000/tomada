; Agents outside Tomada run its engine from here, and the engine its ffmpeg. Windows doesn't let a running program be
; replaced, but it can be renamed: it goes on under the other name until it ends, and the next installer deletes it.
!macro TOMADA_MOVE_ASIDE FILE
  ${If} ${FileExists} "$INSTDIR\${FILE}"
    ClearErrors
    FileOpen $R8 "$INSTDIR\${FILE}" a
    ${If} ${Errors}
      GetTempFileName $R9 "$INSTDIR"
      Delete "$R9"
      Rename "$INSTDIR\${FILE}" "$R9"
    ${Else}
      FileClose $R8
    ${EndIf}
    ClearErrors
  ${EndIf}
!macroend
!macro NSIS_HOOK_PREINSTALL
  Delete "$INSTDIR\ns*.tmp"
  !insertmacro TOMADA_MOVE_ASIDE "tomada-mcp.exe"
  !insertmacro TOMADA_MOVE_ASIDE "tomada-agent.exe"
  !insertmacro TOMADA_MOVE_ASIDE "ffmpeg.exe"
  !insertmacro TOMADA_MOVE_ASIDE "ffprobe.exe"
!macroend

; A copy to try beside the public Tomada: it takes over no .toma files, and leaves the public one's small copies alone.
!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\ns*.tmp"
  RMDir "$INSTDIR"
!macroend
