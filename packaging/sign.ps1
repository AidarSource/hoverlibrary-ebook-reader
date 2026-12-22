param([Parameter(Mandatory)][string]$KeyFile)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$version = (Get-Content "$root/Cargo.toml" | Select-String '^version = "(\d+\.\d+\.\d+)"$').Matches[0].Groups[1].Value
if (!$version -or ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -cne "v$version")) {
    throw 'Release tag must match the package version'
}
$message = [IO.Path]::GetTempFileName()
try {
    $packages = @('HoverLibrary-Windows-Setup.exe', 'HoverLibrary-Windows-Portable.zip')
    foreach ($archive in 'HoverLibrary-macOS.zip', 'HoverLibrary-Linux-x86_64.zip') {
        if (Test-Path -LiteralPath "$root/dist/$archive") {
            $packages += $archive
        }
    }
    foreach ($name in $packages) {
        $asset = Join-Path "$root/dist" $name
        $digest = (Get-FileHash -LiteralPath $asset -Algorithm SHA256).Hash.ToLowerInvariant()
        [IO.File]::WriteAllText($message, "$name`nv$version`n$digest`n", [Text.UTF8Encoding]::new($false))
        & openssl pkeyutl -sign -rawin -inkey $KeyFile -in $message -out "$asset.sig"
        if ($LASTEXITCODE) { throw "Could not sign $name" }
        & openssl pkeyutl -verify -rawin -pubin -inkey "$root/src/release-public.pem" -in $message -sigfile "$asset.sig"
        if ($LASTEXITCODE) { throw "Invalid release signature for $name" }
    }
} finally {
    Remove-Item -LiteralPath $message
}
