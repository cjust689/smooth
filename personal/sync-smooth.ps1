<#
.SYNOPSIS
    Build, sync the T3 Code Smooth Compact theme, and restart Smooth cleanly.
.EXAMPLE
    .\personal\sync-smooth.ps1
    Builds `--profile fast`, syncs the T3 theme, and restarts Smooth with the Smooth-Dev profile.
.EXAMPLE
    .\personal\sync-smooth.ps1 -Release -LiveProfile
    Builds `--release` and launches with the main `%LOCALAPPDATA%\Smooth` profile.
.EXAMPLE
    .\personal\sync-smooth.ps1 -Install
    Builds `--release` and runs `smooth.exe --install` (Start menu + Programs install).
#>
[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$Trial,
    [switch]$LiveProfile,
    [switch]$Install,
    [switch]$NoTheme,
    [switch]$NoLaunch,
    [switch]$Test
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
$llvmBin = $null
$wingetPkgs = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages"
if (Test-Path $wingetPkgs) {
    $clang = Get-ChildItem $wingetPkgs -Filter "x86_64-w64-mingw32-clang.exe" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($clang) {
        $llvmBin = $clang.DirectoryName
    }
}

$pathParts = @()
if (Test-Path $cargoBin) { $pathParts += $cargoBin }
if ($llvmBin) { $pathParts += $llvmBin }
if ($pathParts.Count -gt 0) {
    $env:PATH = ($pathParts -join ";") + ";" + $env:PATH
}

if (-not $NoTheme) {
    $themeSrc = Join-Path $PSScriptRoot "t3-theme\smooth-compact.json"
    $t3Home = if ($env:T3CODE_HOME) { $env:T3CODE_HOME } else { Join-Path $env:USERPROFILE ".t3" }
    $themeDir = Join-Path $t3Home "userdata\themes"
    if (Test-Path $themeSrc) {
        New-Item -ItemType Directory -Force -Path $themeDir | Out-Null
        Copy-Item -Path $themeSrc -Destination (Join-Path $themeDir "smooth-compact.json") -Force
        Write-Host "Synced T3 Code theme -> $themeDir\smooth-compact.json"
    }
}

# A running copy is found by its settings folder, so both are asked: the live one and Smooth-Dev.
function Stop-Smooth([string]$Exe) {
    $before = $env:SMOOTH_HOME
    try {
        foreach ($folder in $null, (Join-Path $env:LOCALAPPDATA "Smooth-Dev")) {
            $env:SMOOTH_HOME = $folder
            Start-Process -FilePath $Exe -ArgumentList "--quit" -Wait -NoNewWindow
        }
    } finally {
        $env:SMOOTH_HOME = $before
    }
    Start-Sleep -Milliseconds 400
}

Push-Location $repoRoot
try {
    if ($Test) {
        Write-Host "Running cargo fmt, clippy, and tests..."
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo clippy --workspace --all-targets -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo test --workspace
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    $useRelease = $Release -or $Install
    $profileDir = if ($useRelease) { "release" } else { "fast" }
    $targetExe = Join-Path $repoRoot "target\$profileDir\smooth.exe"

    # If the target executable is currently running, quit it cleanly before linking so cargo can replace it.
    $runningTarget = Get-CimInstance Win32_Process -Filter "Name='smooth.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.ExecutablePath -ieq $targetExe }
    if ($runningTarget) {
        Write-Host "Stopping running Smooth ($targetExe)..."
        Stop-Smooth $targetExe
    }

    if ($useRelease) {
        Write-Host "Building smooth-shell and smooth-life (--release)..."
        cargo build -p smooth-shell -p smooth-life --release
    } else {
        Write-Host "Building smooth-shell and smooth-life (--profile fast)..."
        cargo build -p smooth-shell -p smooth-life --profile fast
    }
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $lifeExe = Join-Path $repoRoot "target\$profileDir\smooth-life.exe"
    if (Test-Path $lifeExe) {
        $t3Home = if ($env:T3CODE_HOME) { $env:T3CODE_HOME } else { Join-Path $env:USERPROFILE ".t3" }
        $t3Bin = Join-Path $t3Home "bin"
        New-Item -ItemType Directory -Force -Path $t3Bin | Out-Null
        Copy-Item -Path $lifeExe -Destination (Join-Path $t3Bin "smooth-life.exe") -Force
        Write-Host "Synced smooth-life CLI -> $t3Bin\smooth-life.exe"
    }

    if ($NoLaunch) {
        Write-Host "Build complete: $targetExe"
        exit 0
    }

    if ($Install) {
        Write-Host "Installing Smooth via --install..."
        # Not `-Wait`: that also waits for the installed copy, which the installer starts and which goes on.
        $installer = Start-Process -FilePath $targetExe -ArgumentList "--install" -NoNewWindow -PassThru
        $null = $installer.Handle
        $installer.WaitForExit()
        if ($installer.ExitCode -ne 0) { exit $installer.ExitCode }
        Write-Host "Installed and started."
        exit 0
    }

    # Quit any other running Smooth instance cleanly before starting the new build.
    $anyRunning = Get-CimInstance Win32_Process -Filter "Name='smooth.exe'" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($anyRunning -and $anyRunning.ExecutablePath) {
        Write-Host "Stopping running Smooth ($($anyRunning.ExecutablePath))..."
        Stop-Smooth $anyRunning.ExecutablePath
    }

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $targetExe
    $psi.Arguments = if ($Trial) { "--try" } else { "" }
    $psi.UseShellExecute = $false
    if (-not $LiveProfile) {
        $psi.EnvironmentVariables["SMOOTH_HOME"] = Join-Path $env:LOCALAPPDATA "Smooth-Dev"
    }
    $proc = [System.Diagnostics.Process]::Start($psi)
    $profileLabel = if ($LiveProfile) { "Smooth (live)" } else { "Smooth-Dev" }
    $modeLabel = if ($Trial) { "trial (--try)" } else { "full taskbar replacement" }
    Write-Host "Started Smooth (PID $($proc.Id)) [$profileDir, $profileLabel, $modeLabel]"
} finally {
    Pop-Location
}
