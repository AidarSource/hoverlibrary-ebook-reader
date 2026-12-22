@echo off
setlocal DisableDelayedExpansion
set "HL_DIR=%~dp0"
set "HL_ACTION=%~1"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command ^
 "$ErrorActionPreference='Stop'; try {" ^
 "$dir=[IO.Path]::GetFullPath($env:HL_DIR); $exe=Join-Path $dir 'HoverLibrary.exe'; $label='HoverLibrary Portable';" ^
 "$folder=[Environment]::GetFolderPath('Programs'); $name=$label + '.lnk'; $link=Join-Path $folder $name;" ^
 "$items=(New-Object -ComObject Shell.Application).NameSpace([string]$folder); $shortcut=$null;" ^
 "if ((Test-Path -LiteralPath $link) -and (Get-Item -LiteralPath $link).Length) { $shortcut=$items.ParseName($name).GetLink };" ^
 "$action=$env:HL_ACTION; if (!$action) { $action=Read-Host 'Type A to add or update, R to remove, or Enter to cancel' };" ^
 "if ($action -eq 'A') {" ^
 "if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Extract the entire ZIP first.' };" ^
 "if ($shortcut -and $shortcut.Description -ne $label) { throw 'Shortcut name already in use.' };" ^
 "if (!$shortcut) { [IO.File]::WriteAllBytes($link, [byte[]]@()); $shortcut=$items.ParseName($name).GetLink };" ^
 "$shortcut.Path=$exe; $shortcut.WorkingDirectory=$dir; $shortcut.SetIconLocation($exe, 0); $shortcut.Description=$label; $shortcut.Save(); Write-Host 'Shortcut saved.' }" ^
 "elseif ($action -eq 'R' -and $shortcut) {" ^
 "if ($shortcut.Path -ne $exe -or $shortcut.Description -ne $label) { throw 'This shortcut belongs to another copy.' };" ^
 "Remove-Item -LiteralPath $link; Write-Host 'Shortcut removed.' }" ^
 "} catch { Write-Host $_.Exception.Message; exit 1 }"
set "result=%errorlevel%"
if not defined HL_ACTION pause
exit /b %result%
