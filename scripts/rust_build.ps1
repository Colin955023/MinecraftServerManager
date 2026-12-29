#Requires -Version 7.1
<#
.SYNOPSIS
    建置 MinecraftServerManager 單一 Release 執行檔並複製至 output\。
.PARAMETER SmokeTest
    建置完成後，於隔離暫存資料目錄並強制軟體渲染執行 --smoke-test 驗證啟動不閃退（CI 預設不啟用）。
#>
[CmdletBinding()]
param(
    [switch]$SmokeTest
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot "lib\Common.ps1")
Initialize-ScriptEnvironment

$repoRoot = Get-RepoRoot
$outDir = Join-Path $repoRoot "output"
$targetExe = Join-Path $repoRoot "target\release\msm-app.exe"
$exeName = Get-ReleaseExeName
$destExe = Join-Path $outDir $exeName
$version = Get-ProjectVersion -RepoRoot $repoRoot
$totalSteps = if ($SmokeTest) { 4 } else { 3 }
$buildStartedAt = Get-Date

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
    Write-BuildLog "[1/$totalSteps] 建置單一 Release 執行檔 (v$version)..." -ForegroundColor Cyan
    cargo build --quiet --release --locked -p msm-app
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if (-not (Test-Path -LiteralPath $targetExe -PathType Leaf))
    {
        throw "找不到建置產物：$targetExe"
    }

    Write-BuildLog "[2/$totalSteps] 複製到 output\..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Path $outDir -Force | Out-Null
    Copy-Item -LiteralPath $targetExe -Destination $destExe -Force

    if ($SmokeTest)
    {
        Write-BuildLog "[3/$totalSteps] 執行隔離煙霧測試（軟體渲染備援）..." -ForegroundColor Cyan
        $prevBackend = $env:SLINT_BACKEND
        try
        {
            $env:SLINT_BACKEND = "winit-software"
            Invoke-SmokeTest -ExePath $destExe -TimeoutSeconds 30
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
        Write-BuildLog "煙霧測試通過。" -ForegroundColor Green
    }

    Write-BuildLog "[$totalSteps/$totalSteps] 計算檔案資訊..." -ForegroundColor Cyan
    $sizeMb = [math]::Round((Get-Item -LiteralPath $destExe).Length / 1MB, 2)
    $hash = Get-Sha256Hex -LiteralPath $destExe
    $buildCompletedAt = Get-Date
    $elapsed = $buildCompletedAt - $buildStartedAt
    $elapsedText = "{0:00}:{1:00}:{2:00}" -f [math]::Floor($elapsed.TotalHours), $elapsed.Minutes, $elapsed.Seconds
    Write-BuildLog "版本：v$version"
    Write-BuildLog "輸出：$destExe ($sizeMb MB)" -ForegroundColor Green
    Write-BuildLog "SHA-256：$hash"
    Write-BuildLog "耗時：$elapsedText"
}
finally
{
    Pop-Location
}
