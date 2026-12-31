!include "WinMessages.nsh"
!include "LogicLib.nsh"
!include "WordFunc.nsh"

!define SENWORK_PATH_REGISTRY "Software\senweaver\SenWork\CLI PATH"

!macro _SenPathRead
  IntOp $1 ${NSIS_MAX_STRLEN} * 2
  System::Call 'advapi32::RegGetValueW(p 0x80000001, w "Environment", w "Path", i 0x10000006, *i .r2, &w${NSIS_MAX_STRLEN} .r0, *i r1) i.r3'
!macroend

!macro _SenPathWrite
  ClearErrors
  ${If} $2 = 1
    WriteRegStr HKCU "Environment" "Path" "$4"
  ${Else}
    WriteRegExpandStr HKCU "Environment" "Path" "$4"
  ${EndIf}
  ${IfNot} ${Errors}
    SendMessage ${HWND_BROADCAST} ${WM_WININICHANGE} 0 "STR:Environment" /TIMEOUT=5000
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} ${FileExists} "$INSTDIR\senwork.exe"
    Push $0
    Push $1
    Push $2
    Push $3
    Push $4
    ${WordReplace} "$INSTDIR" ";" "" "+1" $4
    ${WordReplace} "$4" "%" "" "+1" $4
    ${If} $4 == $INSTDIR
      !insertmacro _SenPathRead
      ${If} $3 = 0
      ${OrIf} $3 = 2
        ${If} $3 = 2
          StrCpy $0 ""
          StrCpy $2 2
        ${EndIf}
        ClearErrors
        ${WordFind} "$0" ";" "E/$INSTDIR" $4
        ${If} ${Errors}
          StrLen $1 $0
          StrLen $3 $INSTDIR
          IntOp $1 $1 + $3
          ${If} $0 != ""
            IntOp $1 $1 + 1
          ${EndIf}
          IntOp $1 $1 + 2
          ${If} $1 < ${NSIS_MAX_STRLEN}
            ${If} $0 == ""
              StrCpy $4 "$INSTDIR"
            ${Else}
              StrCpy $4 "$0;$INSTDIR"
            ${EndIf}
            !insertmacro _SenPathWrite
            ${IfNot} ${Errors}
              WriteRegDWORD HKCU "${SENWORK_PATH_REGISTRY}" "$INSTDIR" 1
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}
    Pop $4
    Pop $3
    Pop $2
    Pop $1
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  ReadRegDWORD $3 HKCU "${SENWORK_PATH_REGISTRY}" "$INSTDIR"
  ${If} $3 = 1
    !insertmacro _SenPathRead
    ${If} $3 = 0
      StrLen $1 $0
      IntOp $1 $1 + 2
      ${If} $1 < ${NSIS_MAX_STRLEN}
        StrCpy $1 ";$0;"
        ${un.WordReplace} "$1" ";$INSTDIR;" ";" "+1" $4
        ${If} $4 != $1
          StrCpy $4 "$4" -1 1
          !insertmacro _SenPathWrite
        ${Else}
          ClearErrors
        ${EndIf}
        ${IfNot} ${Errors}
          DeleteRegValue HKCU "${SENWORK_PATH_REGISTRY}" "$INSTDIR"
          DeleteRegKey /ifempty HKCU "${SENWORK_PATH_REGISTRY}"
        ${EndIf}
      ${EndIf}
    ${ElseIf} $3 = 2
      DeleteRegValue HKCU "${SENWORK_PATH_REGISTRY}" "$INSTDIR"
      DeleteRegKey /ifempty HKCU "${SENWORK_PATH_REGISTRY}"
    ${EndIf}
  ${EndIf}
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
!macroend
