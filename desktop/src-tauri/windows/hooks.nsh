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

; The engine's small copies of footage (src/small.rs), files side by side in one folder. Only those go, by name, and then
; the folder if nothing else is in it: nothing here goes into a folder. One in use stays, and the uninstall goes on.
; Not in an update, nor when the setup window uninstalls the old version first: that one runs the uninstaller in its own
; folder and says nothing of an update, while on its own it runs from a copy elsewhere.
!macro TOMADA_REMOVE_COPIES
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    System::Call 'kernel32::GetFileAttributes(t "$LOCALAPPDATA\Tomada\copies") i .R8'
    ; A link or junction (FILE_ATTRIBUTE_REPARSE_POINT) isn't followed: RMDir takes the link away and leaves where it leads.
    IntOp $R8 $R8 & 0x400
    ${If} $R8 = 0
      Delete "$LOCALAPPDATA\Tomada\copies\*.copies"
      Delete "$LOCALAPPDATA\Tomada\copies\*.tmp"
    ${EndIf}
    RMDir "$LOCALAPPDATA\Tomada\copies"
    ClearErrors
  ${EndIf}
!macroend
!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro TOMADA_REMOVE_COPIES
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
