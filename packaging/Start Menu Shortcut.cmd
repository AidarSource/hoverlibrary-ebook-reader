@echo off
setlocal DisableDelayedExpansion
set "HL_DIR=%~dp0"
set "HL_ACTION=%~1"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command ^
 "$ErrorActionPreference='Stop'; try {" ^
 "$exe=Join-Path $env:HL_DIR 'HoverLibrary.exe';" ^
 "$link=Join-Path ([Environment]::GetFolderPath('Programs')) 'HoverLibrary Portable.lnk';" ^
 "$shell=New-Object -ComObject WScript.Shell; $shortcut=$shell.CreateShortcut($link);" ^
 "$action=$env:HL_ACTION; if (!$action) { $action=Read-Host 'Type A to add or update, R to remove, or Enter to cancel' };" ^
 "if ($action -eq 'A') {" ^
 "if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Extract the entire ZIP first.' };" ^
 "if ((Test-Path -LiteralPath $link) -and $shortcut.Description -ne 'HoverLibrary Portable') { throw 'Shortcut name already in use.' };" ^
 "$shortcut.TargetPath=$exe; $shortcut.WorkingDirectory=$env:HL_DIR; $shortcut.IconLocation=$exe + ',0'; $shortcut.Description='HoverLibrary Portable'; $shortcut.Save(); Write-Host 'Shortcut saved.' }" ^
 "elseif ($action -eq 'R' -and (Test-Path -LiteralPath $link)) {" ^
 "if ($shortcut.TargetPath -ne $exe -or $shortcut.Description -ne 'HoverLibrary Portable') { throw 'This shortcut belongs to another copy.' };" ^
 "Remove-Item -LiteralPath $link; Write-Host 'Shortcut removed.' }" ^
 "} catch { Write-Host $_.Exception.Message; exit 1 }"
set "result=%errorlevel%"
if not defined HL_ACTION pause
exit /b %result%
