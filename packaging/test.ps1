$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\.."
$iss = Get-Content -Raw packaging/HoverLibrary.iss
$launch = 'Filename: "{app}\HoverLibrary.exe"; Description: "Launch HoverLibrary"; Flags: postinstall nowait skipifsilent'
if (!$iss.Replace("`r`n","`n").Contains("[Run]`n$launch`n")) { throw 'Expected a checked launch option on Finish for interactive installs only' }
foreach ($setting in 'DisableProgramGroupPage=yes','DefaultDirName={autopf64}\HoverLibrary','DisableDirPage=no','PrivilegesRequired=admin') {
    if (($iss -split '\r?\n') -notcontains $setting) { throw "Missing installer setting: $setting" }
}
if ($iss.Contains('PrivilegesRequiredOverridesAllowed')) { throw 'Setup must always install for all users without asking' }
$trial = (New-Item "target/Test $([guid]::NewGuid())" -ItemType Directory).FullName
Expand-Archive dist/HoverLibrary-Windows-Portable.zip "$trial/portable"
$portable = "$trial\portable\HoverLibrary"
$installed = "$trial\Custom Location\HoverLibrary"
$cmd = "$portable\Start Menu Shortcut.cmd"
$source = Get-Content -Raw -LiteralPath $cmd
$programs = "[Environment]::GetFolderPath('Programs')"
if (!$source.Contains($programs)) { throw 'Cannot isolate Start Menu' }
$source.Replace($programs, '$env:HL_TEST_DIR') | Set-Content -LiteralPath $cmd -Encoding ascii
$env:HL_TEST_DIR = $trial
$shell = New-Object -ComObject WScript.Shell
$link = "$trial\HoverLibrary Portable.lnk"
& $cmd A
if ($LASTEXITCODE -or $shell.CreateShortcut($link).TargetPath -ne "$portable\HoverLibrary.exe") { throw 'Portable shortcut failed' }
& $cmd R
if ($LASTEXITCODE -or (Test-Path $link)) { throw 'Portable shortcut removal failed' }
if (!$iss.Contains('{autoprograms}') -or !$iss.Contains('{autodesktop}')) { throw 'Missing shortcuts' }
$id = "Trial$([guid]::NewGuid())"
$iss = $iss.Replace('{autoprograms}', '{src}').Replace('{autodesktop}', '{src}\Desktop').Replace('{userdesktop}', '{src}\Desktop').Replace('AppId=HoverLibrary', "CreateUninstallRegKey=no`r`nPrivilegesRequiredOverridesAllowed=commandline`r`nAppId=$id").Replace('AppMutex=HoverLibraryInstance','AppMutex=HoverLibraryPackageTest').Replace('..\', "$PWD\")
$iss | Set-Content "$trial/test.iss" -Encoding utf8BOM
$appVersion = (Get-Content Cargo.toml | Select-String '^version = "([^"]+)"').Matches[0].Groups[1].Value
if ((Get-Item "$portable/HoverLibrary.exe").VersionInfo.FileVersion -cne $appVersion) { throw 'Portable executable version does not match the release tag' }
& target/inno/ISCC.exe /Q "/DAppVersion=$appVersion" "/O$trial" "$trial/test.iss"
if ($LASTEXITCODE) { throw 'Test installer failed to compile' }
foreach ($task in '/TASKS=""','/TASKS=desktopicon') {
    $setup = Start-Process "$trial/HoverLibrary-Windows-Setup.exe" -ArgumentList "/CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=`"$trial\Custom Location`" $task /LOG=`"$trial\setup.log`"" -WindowStyle Hidden -Wait -PassThru
    if ($setup.ExitCode) { throw "Setup failed. See $trial\setup.log" }
    if ($shell.CreateShortcut("$trial\HoverLibrary.lnk").TargetPath -ne "$installed\HoverLibrary.exe") { throw 'Installer shortcut failed' }
    if ((Test-Path "$trial/Desktop/HoverLibrary.lnk") -ne ($task -eq '/TASKS=desktopicon')) { throw 'Desktop option failed' }
    foreach ($file in 'HoverLibrary.exe','Inter-OFL.txt','OpenSans-OFL.txt') {
        $expected = (Get-FileHash "dist/HoverLibrary/$file").Hash
        if ((Get-FileHash "$portable/$file").Hash -ne $expected -or (Get-FileHash "$installed/$file").Hash -ne $expected) { throw "Mismatch in $file" }
    }
    'sample' | Set-Content "$installed/sample.fb2"
}
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\${id}_is1"
New-Item $key -Force | Out-Null
try {
    foreach ($place in 'Moved Location','Moved Location') {
        Set-ItemProperty $key UninstallString "`"$installed\unins000.exe`""
        $earlier = $installed
        $installed = "$trial\$place\HoverLibrary"
        $setup = Start-Process "$trial/HoverLibrary-Windows-Setup.exe" -ArgumentList "/CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=`"$trial\$place`" /LOG=`"$trial\setup.log`"" -WindowStyle Hidden -Wait -PassThru
        if ($setup.ExitCode) { throw "Replacing the earlier copy failed. See $trial\setup.log" }
        if ($earlier -ne $installed -and (Test-Path "$earlier/HoverLibrary.exe","$earlier/unins000.exe" | Where-Object { $_ })) { throw 'The earlier copy was left behind' }
        if ((Get-Content "$earlier/sample.fb2") -ne 'sample') { throw 'Replacing the earlier copy removed a personal file' }
        if ((Get-FileHash "$installed/HoverLibrary.exe").Hash -ne (Get-FileHash 'dist/HoverLibrary/HoverLibrary.exe').Hash -or !(Test-Path "$installed/unins000.exe")) { throw 'The new copy is incomplete' }
        foreach ($shortcut in "$trial\HoverLibrary.lnk","$trial\Desktop\HoverLibrary.lnk") {
            if (!(Test-Path $shortcut) -or $shell.CreateShortcut($shortcut).TargetPath -ne "$installed\HoverLibrary.exe") { throw "Missing shortcut after replacing the earlier copy: $shortcut" }
        }
        'sample' | Set-Content "$installed/sample.fb2"
    }
} finally {
    Remove-Item -LiteralPath $key
}
'previous' | Set-Content "$installed/.hoverlibrary-previous.old"
$uninstall = Start-Process "$installed/unins000.exe" -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -WindowStyle Hidden -Wait -PassThru
if ($uninstall.ExitCode -or (Test-Path "$installed/HoverLibrary.exe","$installed/.hoverlibrary-previous.old","$trial/HoverLibrary.lnk","$trial/Desktop/HoverLibrary.lnk" | Where-Object { $_ }) -or (Get-Content "$installed/sample.fb2") -ne 'sample') { throw 'Uninstall failed' }
Write-Output 'Package tests passed'
if ((Split-Path $trial) -eq (Resolve-Path target).Path -and (Split-Path $trial -Leaf) -match '^Test [0-9a-f-]{36}$') {
    Remove-Item -LiteralPath $trial -Recurse -Force
}
