param(
    [string] $Version = "latest",
    [string] $InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\ws")
)

$ErrorActionPreference = "Stop"
$repository = "WeenSpace/weenspace-cli"

if ($Version -notmatch '^(latest|v?[0-9A-Za-z][0-9A-Za-z._-]*)$') {
    throw "Invalid version '$Version'. Use 'latest' or a release tag such as 'v1.2.3'."
}

$architecture = $env:PROCESSOR_ARCHITEW6432
if ([string]::IsNullOrWhiteSpace($architecture)) {
    $architecture = $env:PROCESSOR_ARCHITECTURE
}

switch ($architecture.ToUpperInvariant()) {
    "AMD64" { $target = "x86_64-pc-windows-msvc" }
    "ARM64" { $target = "aarch64-pc-windows-msvc" }
    default { throw "Unsupported Windows architecture: $architecture" }
}

if ($Version -eq "latest") {
    $releaseUrl = "https://github.com/$repository/releases/latest/download"
}
else {
    if (-not $Version.StartsWith("v")) {
        $Version = "v$Version"
    }
    $releaseUrl = "https://github.com/$repository/releases/download/$Version"
}

$archiveName = "ws-$target.zip"
$temporaryDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ("ws-install-" + [guid]::NewGuid().ToString("N"))
$stagedBinary = $null
New-Item -ItemType Directory -Path $temporaryDirectory | Out-Null

try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $archivePath = Join-Path $temporaryDirectory $archiveName
    $checksumPath = Join-Path $temporaryDirectory "SHA256SUMS"
    Invoke-WebRequest -Uri "$releaseUrl/$archiveName" -OutFile $archivePath
    Invoke-WebRequest -Uri "$releaseUrl/SHA256SUMS" -OutFile $checksumPath

    $checksumLine = Get-Content -LiteralPath $checksumPath |
        Where-Object { $_.TrimEnd().EndsWith($archiveName, [StringComparison]::Ordinal) } |
        Select-Object -First 1
    if ($checksumLine -notmatch '^\s*([0-9a-fA-F]{64})\s+\*?') {
        throw "The release checksum file has no valid entry for $archiveName."
    }
    $expectedHash = $Matches[1].ToLowerInvariant()
    $actualHash = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) {
        throw "SHA-256 verification failed for $archiveName."
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($archivePath)
    try {
        $entries = @($zip.Entries)
        $entryNames = @($entries | ForEach-Object { $_.FullName } | Sort-Object)
        if ($entryNames.Count -ne 2 -or $entryNames[0] -ne "ws.exe" -or $entryNames[1] -ne "ws.toml") {
            throw "Release archive contains unexpected files."
        }
    }
    finally {
        $zip.Dispose()
    }

    $extractDirectory = Join-Path $temporaryDirectory "extract"
    Expand-Archive -LiteralPath $archivePath -DestinationPath $extractDirectory
    $binaryPath = Join-Path $extractDirectory "ws.exe"
    if (-not (Test-Path -LiteralPath $binaryPath -PathType Leaf)) {
        throw "Release archive does not contain ws.exe."
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $stagedBinary = Join-Path $InstallDir (".ws-install-" + [guid]::NewGuid().ToString("N") + ".exe")
    Copy-Item -LiteralPath $binaryPath -Destination $stagedBinary
    Move-Item -LiteralPath $stagedBinary -Destination (Join-Path $InstallDir "ws.exe") -Force
    $stagedBinary = $null

    $userWsDirectory = Join-Path $HOME ".ws"
    $userManifest = Join-Path $userWsDirectory ".ws.toml"
    New-Item -ItemType Directory -Path $userWsDirectory -Force | Out-Null
    if (Test-Path -LiteralPath $userManifest) {
        if (-not (Test-Path -LiteralPath $userManifest -PathType Leaf)) {
            throw "$userManifest exists but is not a file."
        }
        Write-Host "Preserved existing workspace template: $userManifest"
    }
    else {
        Copy-Item -LiteralPath (Join-Path $extractDirectory "ws.toml") -Destination $userManifest
        Write-Host "Created workspace template: $userManifest"
    }

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $normalizedInstallDir = [System.IO.Path]::GetFullPath($InstallDir).TrimEnd("\")
    $pathEntries = @($userPath -split ";" | ForEach-Object { $_.Trim().TrimEnd("\") })
    if ($pathEntries -notcontains $normalizedInstallDir) {
        $updatedUserPath = if ([string]::IsNullOrWhiteSpace($userPath)) {
            $normalizedInstallDir
        }
        else {
            "$userPath;$normalizedInstallDir"
        }
        [Environment]::SetEnvironmentVariable("Path", $updatedUserPath, "User")
    }
    if (($env:Path -split ";") -notcontains $normalizedInstallDir) {
        $env:Path = "$normalizedInstallDir;$env:Path"
    }

    Write-Host "Installed ws ($target) to $(Join-Path $InstallDir 'ws.exe')"
    Write-Host "Open a new terminal, then run: ws --help"
}
finally {
    if ($stagedBinary -and (Test-Path -LiteralPath $stagedBinary)) {
        Remove-Item -LiteralPath $stagedBinary -Force
    }
    if (Test-Path -LiteralPath $temporaryDirectory) {
        Remove-Item -LiteralPath $temporaryDirectory -Recurse -Force
    }
}
