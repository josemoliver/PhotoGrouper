; The default per-user folder, %LOCALAPPDATA%\PhotoGrouper, is where the app keeps
; thumbnails and undo history. Install the program somewhere else so the two never mix.
; A folder the user chose, or a previous install's folder, is left alone.
!macro NSIS_HOOK_PREINSTALL
  ${If} $INSTDIR == "$LOCALAPPDATA\${PRODUCTNAME}"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
    SetOutPath $INSTDIR
  ${EndIf}
!macroend
