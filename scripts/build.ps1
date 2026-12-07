<#
.SYNOPSIS
    Builds a full DDLC Desktop release: the app, the updater, the uninstaller, the release
    zip and the offline installer.

.DESCRIPTION
    The version comes from DDLCDesktop/Cargo.toml. Everything goes under build/:

      build/DDLCDesktop-v<version>/          DDLCDesktop.exe, Updater.exe, Uninstaller.exe
      build/pkg/DDLCDesktop-v<version>.zip   those three at the zip's root (the GitHub
                                             release asset the updater installs)
      build/installer/DDLCDesktop-OfflineInstaller-v<version>-win-x64.exe

    The zip is also copied to Installer/Resources/Private/DDLCDesktop.zip, which the
    installer embeds.

    Needs cargo and Visual Studio (MSBuild with the .NET desktop workload). The Installer
    has a COM reference, which only Visual Studio's MSBuild can build, not `dotnet`.

.EXAMPLE
    .\scripts\build.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$repo = Split-Path -Parent $PSScriptRoot
$buildRoot = Join-Path $repo "build"

function Write-Step([string]$message) {
    Write-Host ""
    Write-Host "==> $message" -ForegroundColor Cyan
}

# Runs a native command and stops the script if it fails. Its output goes to the console,
# not into the calling function's return value.
function Invoke-Native([string]$exe, [string[]]$arguments) {
    & $exe @arguments | Out-Host
    if ($LASTEXITCODE -ne 0) {
        throw "$([IO.Path]::GetFileName($exe)) failed with exit code $LASTEXITCODE"
    }
}

function Get-CargoVersion([string]$manifest) {
    $match = Select-String -Path $manifest -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $match) {
        throw "No version found in $manifest"
    }
    return $match.Matches[0].Groups[1].Value
}

function Find-MSBuild {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) {
        $found = & $vswhere -latest -prerelease -products * -requires Microsoft.Component.MSBuild `
            -find "MSBuild\**\Bin\MSBuild.exe" | Select-Object -First 1
        if ($found) {
            return $found
        }
    }
    $onPath = Get-Command msbuild.exe -ErrorAction SilentlyContinue
    if ($onPath) {
        return $onPath.Source
    }
    throw "MSBuild not found. Install Visual Studio with the .NET desktop development workload."
}

# Builds a Rust crate in release mode. It runs inside the crate's folder so its
# .cargo/config.toml (static C runtime) applies.
function Build-Crate([string]$folder, [string]$exeName, [string]$destination) {
    Push-Location (Join-Path $repo $folder)
    try {
        Invoke-Native "cargo" @("build", "--release")
    }
    finally {
        Pop-Location
    }
    Copy-Item (Join-Path $repo "$folder\target\release\$exeName") $destination -Force
}

# Publishes a .NET project as one self-contained win-x64 exe and returns its path.
function Publish-DotNet([string]$msbuild, [string]$project, [string]$exeName) {
    $publishDir = Join-Path $buildRoot "publish\$([IO.Path]::GetFileNameWithoutExtension($project))"
    if (Test-Path $publishDir) {
        Remove-Item $publishDir -Recurse -Force
    }

    Invoke-Native $msbuild @(
        (Join-Path $repo $project),
        "/t:Publish",
        "/restore",
        "/nologo",
        "/v:minimal",
        "/p:Configuration=Release",
        "/p:Platform=AnyCPU",
        "/p:RuntimeIdentifier=win-x64",
        "/p:SelfContained=true",
        "/p:PublishSingleFile=true",
        "/p:IncludeNativeLibrariesForSelfExtract=true",
        "/p:PublishReadyToRun=false",
        "/p:PublishDir=$publishDir\"
    )

    $exe = Join-Path $publishDir $exeName
    if (-not (Test-Path $exe)) {
        throw "Publishing $project did not produce $exeName"
    }
    $extra = Get-ChildItem $publishDir -File | Where-Object { $_.Extension -ne ".pdb" -and $_.Name -ne $exeName }
    if ($extra) {
        Write-Warning "$exeName is not a single file; also published: $($extra.Name -join ', ')"
    }
    return $exe
}

$version = Get-CargoVersion (Join-Path $repo "DDLCDesktop\Cargo.toml")
$updaterVersion = Get-CargoVersion (Join-Path $repo "Updater\Cargo.toml")
if ($updaterVersion -ne $version) {
    Write-Warning "Updater version ($updaterVersion) differs from DDLCDesktop ($version)."
}

$name = "DDLCDesktop-v$version"
$stage = Join-Path $buildRoot $name
$pkgDir = Join-Path $buildRoot "pkg"
$installerDir = Join-Path $buildRoot "installer"
$zip = Join-Path $pkgDir "$name.zip"
$payload = Join-Path $repo "Installer\Resources\Private\DDLCDesktop.zip"
$installerOut = Join-Path $installerDir "DDLCDesktop-OfflineInstaller-v$version-win-x64.exe"

Write-Host "Building DDLC Desktop $version"
$msbuild = Find-MSBuild
Write-Host "MSBuild: $msbuild"

if (Test-Path $stage) {
    Remove-Item $stage -Recurse -Force
}
New-Item -ItemType Directory -Force $stage, $pkgDir, $installerDir | Out-Null

Write-Step "1/6 Building DDLCDesktop"
Build-Crate "DDLCDesktop" "DDLCDesktop.exe" (Join-Path $stage "DDLCDesktop.exe")

Write-Step "2/6 Building Updater"
Build-Crate "Updater" "Updater.exe" (Join-Path $stage "Updater.exe")

Write-Step "3/6 Publishing Uninstaller"
$uninstaller = Publish-DotNet $msbuild "Uninstaller\Uninstaller.csproj" "Uninstaller.exe"
Copy-Item $uninstaller (Join-Path $stage "Uninstaller.exe") -Force

Write-Step "4/6 Zipping $name.zip"
if (Test-Path $zip) {
    Remove-Item $zip -Force
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
# includeBaseDirectory = false: the exes sit at the zip's root, with no folder around them.
[IO.Compression.ZipFile]::CreateFromDirectory(
    $stage, $zip, [IO.Compression.CompressionLevel]::Optimal, $false)

$entries = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    $names = @($entries.Entries | ForEach-Object { $_.FullName }) | Sort-Object
}
finally {
    $entries.Dispose()
}
$expected = @("DDLCDesktop.exe", "Uninstaller.exe", "Updater.exe")
if (Compare-Object $names $expected) {
    throw "Unexpected zip contents: $($names -join ', ')"
}

Write-Step "5/6 Updating the installer payload"
New-Item -ItemType Directory -Force (Split-Path -Parent $payload) | Out-Null
Copy-Item $zip $payload -Force

Write-Step "6/6 Publishing Installer"
$installer = Publish-DotNet $msbuild "Installer\Installer.csproj" "Installer.exe"
Copy-Item $installer $installerOut -Force

Remove-Item (Join-Path $buildRoot "publish") -Recurse -Force -ErrorAction SilentlyContinue

Write-Host ""
Write-Host "Done:" -ForegroundColor Green
foreach ($file in @($zip, $installerOut)) {
    $size = (Get-Item $file).Length / 1MB
    Write-Host ("  {0} ({1:N1} MB)" -f $file, $size)
}
