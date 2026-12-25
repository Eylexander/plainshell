# Makes everything that a release offers for Windows, in dist/: an installer, a zip and checksums.
# Needs Rust, CMake, Inno Setup 6 and cargo-about. Works in Windows PowerShell and in PowerShell 7.
param(
    [string]$InnoSetup = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    [string]$CargoAbout = 'cargo-about'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Resolve-Path "$PSScriptRoot\..\.."
$dist = "$root\dist"
$target = 'x86_64-pc-windows-msvc'
$exe = "$root\target\package\$target\release\plainshell.exe"

function Invoke-Tool([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Tool failed with exit code $LASTEXITCODE" }
}

foreach ($tool in 'cargo', $CargoAbout, $InnoSetup) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool was not found" }
}

Push-Location $root
try {
    # With the C runtime inside, nothing else has to be installed.
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
    Invoke-Tool cargo @('build', '--release', '--locked', '--package', 'plainshell', '--target', $target, '--target-dir', 'target/package')
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
    foreach ($library in 'vcruntime140', 'msvcp140', 'api-ms-win-crt') {
        if ($text.IndexOf($library, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw "The program needs $library, which not every computer has"
        }
    }

    if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
    $version = (Get-Item $exe).VersionInfo.ProductVersion
    $name = "plainshell-$version-windows-x64"
    $folder = "$dist\$name"
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item $exe $folder
    Copy-Item "$root\LICENSE" "$folder\LICENSE.txt"
    Invoke-Tool $CargoAbout @('generate', '--locked', '--config', 'packaging/about.toml', '--manifest-path', 'crates/app/Cargo.toml', '--output-file', "$folder\Library licenses.html", 'packaging/about.hbs')

    Invoke-Tool $InnoSetup @('/Qp', "/DSource=$folder", "/DOutput=$dist", "$PSScriptRoot\installer.iss")
    Compress-Archive $folder "$dist\$name.zip"
    Remove-Item $folder -Recurse

    # The format of sha256sum, whose lines end the same way everywhere.
    $sums = Get-ChildItem $dist -File | Sort-Object Name | ForEach-Object {
        "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant())  $($_.Name)`n"
    }
    [IO.File]::WriteAllText("$dist\SHA256SUMS", -join $sums)
    Get-ChildItem $dist | Format-Table Name, Length
}
finally {
    Pop-Location
}
