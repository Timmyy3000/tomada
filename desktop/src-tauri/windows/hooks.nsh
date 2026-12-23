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
!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\ns*.tmp"
  RMDir "$INSTDIR"
!macroend

; Tauri registers .toma (bundle.fileAssociations) with the app's own icon. A project gets a document icon instead.
; The key goes with the file type on uninstall.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\Tomada.Project\DefaultIcon" "" "$INSTDIR\project.ico"
  ; SHCNE_ASSOCCHANGED: Explorer shows it now, not after the next sign-in.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
