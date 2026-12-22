; Tauri registers .toma (bundle.fileAssociations) with the app's own icon. A project gets a document icon instead.
; The key goes with the file type on uninstall.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\Tomada.Project\DefaultIcon" "" "$INSTDIR\project.ico"
  ; SHCNE_ASSOCCHANGED: Explorer shows it now, not after the next sign-in.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
