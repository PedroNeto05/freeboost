!ifndef FREEBOOST_DATA_DIR
  !define FREEBOOST_DATA_DIR "$LOCALAPPDATA\FreeBoost"
!endif

; LangStrings are declared before the Tauri template inserts the MUI languages.
LangString FreeBoostTaskCleanupFailed 1033 "FreeBoost was removed, but cleanup of the benchmark resume task failed. Check Task Scheduler under $\r$\n\FreeBoost."
LangString FreeBoostTaskCleanupFailed 1046 "O FreeBoost foi removido, mas a limpeza da tarefa de retomada do benchmark falhou. Confira a pasta \FreeBoost no Agendador de Tarefas."
LangString FreeBoostDeleteBackupsConfirm 1033 "This also deletes your FreeBoost backups. Windows, graphics card, and CS2 settings you already applied will stay as they are, and FreeBoost won't be able to undo them.$\r$\n$\r$\nDelete everything? Choosing No keeps your settings and backups and continues uninstalling."
LangString FreeBoostDeleteBackupsConfirm 1046 "Isso também apaga os seus backups do FreeBoost. As configurações do Windows, da placa de vídeo e do CS2 já aplicadas vão continuar como estão, e o FreeBoost não poderá mais desfazê-las.$\r$\n$\r$\nApagar tudo? Se escolher Não, suas configurações e backups são mantidos e a desinstalação continua."
LangString FreeBoostDataCleanupFailed 1033 "FreeBoost was removed, but couldn't delete all files in $\r$\n${FREEBOOST_DATA_DIR}. Delete that folder manually."
LangString FreeBoostDataCleanupFailed 1046 "O FreeBoost foi removido, mas não foi possível apagar todos os arquivos em $\r$\n${FREEBOOST_DATA_DIR}. Apague essa pasta manualmente."

!macro NSIS_HOOK_PREUNINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
  ${AndIf} $PassiveMode <> 1
    SetShellVarContext current
    ${If} ${FileExists} "${FREEBOOST_DATA_DIR}\tweak-backup.json"
    ${OrIf} ${FileExists} "${FREEBOOST_DATA_DIR}\gpu-backup.json"
    ${OrIf} ${FileExists} "${FREEBOOST_DATA_DIR}\display-backup.json"
    ${OrIf} ${FileExists} "${FREEBOOST_DATA_DIR}\backups\*.*"
      MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$(FreeBoostDeleteBackupsConfirm)" /SD IDYES IDYES +2
      StrCpy $DeleteAppDataCheckboxState 0
    ${EndIf}
    SetShellVarContext all
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri sets UpdateMode from /UPDATE before invoking uninstall hooks.
  ${If} $UpdateMode <> 1
    ${If} $DeleteAppDataCheckboxState = 1
      SetShellVarContext current
      Push $0
      ; NSIS's own recursive delete follows junctions. rd removes only the link, never what it points to.
      System::Call 'kernel32::SetEnvironmentVariableW(w "FREEBOOST_DELETE_DIR", w "${FREEBOOST_DATA_DIR}") i .r0'
      ${If} $0 != 0
      ${AndIf} ${FileExists} "${FREEBOOST_DATA_DIR}\*.*"
        nsExec::Exec /TIMEOUT=60000 '"$SYSDIR\cmd.exe" /d /c rd /s /q "%FREEBOOST_DELETE_DIR%"'
        Pop $0
      ${EndIf}
      Pop $0
      ${If} ${FileExists} "${FREEBOOST_DATA_DIR}\*.*"
      ${OrIf} ${FileExists} "${FREEBOOST_DATA_DIR}"
        DetailPrint "FreeBoost data: ${FREEBOOST_DATA_DIR}"
        ${IfNot} ${Silent}
        ${AndIf} $PassiveMode <> 1
          MessageBox MB_OK|MB_ICONEXCLAMATION "$(FreeBoostDataCleanupFailed)" /SD IDOK
        ${EndIf}
        SetErrorLevel 2
      ${EndIf}
      SetShellVarContext all
    ${EndIf}

    Push $0
    ; Pass the path as data, without interpolating it into PowerShell code.
    System::Call 'kernel32::SetEnvironmentVariableW(w "FREEBOOST_UNINSTALL_EXE", w "$INSTDIR\${MAINBINARYNAME}.exe") i .r0'
    ${If} $0 != 0
      ; Flag 1 enumerates hidden tasks too. Check the action before removing the task.
      nsExec::Exec /TIMEOUT=30000 `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "$$ErrorActionPreference='Stop'; $$s=New-Object -ComObject 'Schedule.Service'; $$s.Connect(); $$root=$$s.GetFolder('\'); foreach ($$f in $$root.GetFolders(0)) { if ($$f.Name -ne 'FreeBoost') { continue }; foreach ($$t in $$f.GetTasks(1)) { if ($$t.Name -ne 'ResumeBenchmark') { continue }; $$a=$$t.Definition.Actions; if ($$a.Count -eq 1) { $$x=$$a.Item(1); if ($$x.Type -eq 0 -and ([string]$$x.Path).Trim().Trim([char]34) -eq $$env:FREEBOOST_UNINSTALL_EXE -and ([string]$$x.Arguments).Trim() -ceq '--resume-benchmark') { $$f.DeleteTask('ResumeBenchmark',0) } }; break }; if ($$f.GetTasks(1).Count -eq 0 -and $$f.GetFolders(0).Count -eq 0) { $$root.DeleteFolder('FreeBoost',0) }; break }"`
      Pop $0
    ${Else}
      StrCpy $0 "env"
    ${EndIf}
    ${If} $0 != 0
      DetailPrint "Task Scheduler: \FreeBoost\ResumeBenchmark ($0)"
      ${IfNot} ${Silent}
      ${AndIf} $PassiveMode <> 1
        MessageBox MB_OK|MB_ICONEXCLAMATION "$(FreeBoostTaskCleanupFailed)" /SD IDOK
      ${EndIf}
      SetErrorLevel 2
    ${EndIf}
    Pop $0
  ${EndIf}
!macroend
