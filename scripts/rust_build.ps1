#Requires -Version 7.1
[CmdletBinding()]
param(
    [switch]$SmokeTest,
    [switch]$Quiet
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot "lib\Common.ps1")
Initialize-ScriptEnvironment

$repoRoot = Get-RepoRoot
$outDir = Join-Path $repoRoot "output"
$targetDir = Get-CargoTargetDir -RepoRoot $repoRoot
$targetExe = Join-Path $targetDir "release\msm-app.exe"
$exeName = Get-ReleaseExeName
$destExe = Join-Path $outDir $exeName
$stagingExe = "$destExe.staging.exe"
$version = Get-ProjectVersion -RepoRoot $repoRoot
$totalSteps = if ($SmokeTest) { 4 } else { 3 }
$stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$isCi = ($env:GITHUB_ACTIONS -eq 'true' -or $env:CI -eq 'true')
$useQuiet = $Quiet -or $isCi

function Write-BuildLog
{
    param(
        [Parameter(Mandatory = $true)]
        [string]$Message,

        [ConsoleColor]$ForegroundColor = [ConsoleColor]::Gray
    )

    $timestamp = Get-Date -Format "yyyy-MM-dd HH:mm:ss"
    Write-Host "[$timestamp] $Message" -ForegroundColor $ForegroundColor
}

Push-Location $repoRoot
try
{
    Write-BuildLog "[1/$totalSteps] Building single Release executable (v$version)..." -ForegroundColor Cyan
    $buildArgs = @("build", "--release", "--locked", "-p", "msm-app")
    if ($useQuiet)
    {
        $buildArgs = @("build", "--quiet", "--release", "--locked", "-p", "msm-app")
    }
    Invoke-Checked "cargo build --release" { cargo @buildArgs }

    if (-not (Test-Path -LiteralPath $targetExe -PathType Leaf))
    {
        throw "Build artifact not found: $targetExe"
    }

    Write-BuildLog "[2/$totalSteps] Staging artifact in output\..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Path $outDir -Force | Out-Null

    if ($SmokeTest)
    {
        Copy-Item -LiteralPath $targetExe -Destination $stagingExe -Force
        Write-BuildLog "[3/$totalSteps] Running isolated smoke test (software renderer fallback)..." -ForegroundColor Cyan
        $prevBackend = $env:SLINT_BACKEND
        try
        {
            $env:SLINT_BACKEND = "winit-software"
            Invoke-SmokeTest -ExePath $stagingExe -TimeoutSeconds 30
        }
        finally
        {
            if ($null -eq $prevBackend)
            {
                Remove-Item Env:SLINT_BACKEND -ErrorAction SilentlyContinue
            }
            else
            {
                $env:SLINT_BACKEND = $prevBackend
            }
        }
        [System.IO.File]::Move($stagingExe, $destExe, $true)
        Write-BuildLog "Smoke test passed and artifact promoted." -ForegroundColor Green
    }
    else
    {
        Copy-Item -LiteralPath $targetExe -Destination $destExe -Force
    }

    Write-BuildLog "[$totalSteps/$totalSteps] Computing artifact metadata..." -ForegroundColor Cyan
    $sizeMb = [math]::Round((Get-Item -LiteralPath $destExe).Length / 1MB, 2)
    $hash = Get-Sha256Hex -LiteralPath $destExe
    $stopwatch.Stop()
    $elapsed = $stopwatch.Elapsed
    $elapsedText = "{0:00}:{1:00}:{2:00}" -f [math]::Floor($elapsed.TotalHours), $elapsed.Minutes, $elapsed.Seconds
    Write-BuildLog "Version: v$version"
    Write-BuildLog "Output: $destExe ($sizeMb MB)" -ForegroundColor Green
    Write-BuildLog "SHA-256: $hash"
    Write-BuildLog "Elapsed: $elapsedText"
}
finally
{
    if (Test-Path -LiteralPath $stagingExe)
    {
        Remove-Item -LiteralPath $stagingExe -Force -ErrorAction SilentlyContinue
    }
    Pop-Location
}
