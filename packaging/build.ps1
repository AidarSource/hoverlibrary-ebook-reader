$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\.."
$version = (Get-Content Cargo.toml | Select-String '^version = "([0-9]+\.[0-9]+\.[0-9]+)"$' | Select-Object -First 1).Matches[0].Groups[1].Value
if (!$version -or ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -cne "v$version")) {
    throw 'Use a tag matching the Cargo.toml version, e.g. v1.0.0'
}
$compiler = "$PWD\target\inno\ISCC.exe"
if (!(Test-Path -LiteralPath $compiler)) {
    New-Item target -ItemType Directory -Force | Out-Null
    $download = "$PWD\target\inno-download.exe"
    Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe' -OutFile $download
    if ((Get-FileHash $download).Hash -ne '8A5A6711C3766A6E5FB74F280BA0E3551E719CE94538D901FDBD1F8F9920B3F0') {
        throw 'Unexpected compiler checksum'
    }
    $setup = Start-Process $download -ArgumentList "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /PORTABLE=1 /DIR=`"$PWD\target\inno`"" -WindowStyle Hidden -Wait -PassThru
    if ($setup.ExitCode) { throw 'Compiler installation failed' }
}
$oldPath = $env:Path
try {
    $env:Path = "$env:SystemRoot;$env:SystemRoot\System32;$env:USERPROFILE\AppData\Local\Microsoft\WindowsApps;$env:USERPROFILE\.cargo\bin"
    cargo clean --release -p hoverlibrary
    if ($LASTEXITCODE) { throw 'Cleaning failed' }
    cargo test --release --locked
    if ($LASTEXITCODE) { throw 'Tests failed' }
    cargo fmt --check
    if ($LASTEXITCODE) { throw 'Formatting failed' }
    cargo clippy --all-targets --all-features --locked -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy failed' }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Release build failed' }
} finally {
    $env:Path = $oldPath
}
New-Item dist/HoverLibrary -ItemType Directory -Force | Out-Null
Copy-Item target/release/hoverlibrary.exe HoverLibrary.exe
Copy-Item HoverLibrary.exe,fonts/Inter-OFL.txt,fonts/OpenSans-OFL.txt dist/HoverLibrary
& $compiler /Q "/DAppVersion=$version" packaging/HoverLibrary.iss
if ($LASTEXITCODE) { throw 'Installer build failed' }
$stage = New-Item "target/$([guid]::NewGuid())/HoverLibrary" -ItemType Directory -Force
Copy-Item HoverLibrary.exe,fonts/Inter-OFL.txt,fonts/OpenSans-OFL.txt,packaging/Portable.txt,'packaging/Start Menu Shortcut.cmd' $stage.FullName
Compress-Archive -LiteralPath $stage.FullName -DestinationPath dist/HoverLibrary-Windows-Portable.zip -Force
if ($stage.Parent.Parent.FullName -eq (Resolve-Path target).Path -and $stage.Parent.Name -match '^[0-9a-f-]{36}$') {
    Remove-Item -LiteralPath $stage.Parent.FullName -Recurse -Force
}
& "$PSScriptRoot/test.ps1"

