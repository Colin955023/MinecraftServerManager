#Requires -Version 7.1
<#
.SYNOPSIS
    執行 Rust 品質門禁檢查（fmt、clippy、test、版本一致性、網站 JS 語法、機密掃描）。
#>

param(
    [switch]$CheckOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot "lib\Common.ps1")
Initialize-ScriptEnvironment

$repoRoot = Get-RepoRoot
Push-Location $repoRoot
try
{
    $isCi = ($env:GITHUB_ACTIONS -eq 'true') -or ($env:CI -eq 'true')
    $checkOnlyMode = $CheckOnly -or $isCi
    if (-not $checkOnlyMode)
    {
        Write-Host "[1/5] 自動格式化 (cargo fmt --all)..." -ForegroundColor Cyan
        cargo fmt --all
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host "[2/5] 自動修復可安全套用之 Clippy 建議並執行嚴格檢查..." -ForegroundColor Cyan
        cargo clippy --fix --allow-dirty --allow-staged --workspace --all-targets --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo fmt --all
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo clippy --quiet --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    else
    {
        Write-Host "[1/5] 檢查格式 (cargo fmt)..." -ForegroundColor Cyan
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host "[2/5] 檢查程式碼品質 (cargo clippy --locked)..." -ForegroundColor Cyan
        cargo clippy --quiet --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[3/5] 執行測試 (cargo test --locked)..." -ForegroundColor Cyan
    cargo test --quiet --workspace --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "[4/5] 檢查版本一致性與網站 JS 語法..." -ForegroundColor Cyan
    $version = Get-ProjectVersion -RepoRoot $repoRoot
    $changelogText = Get-Content -LiteralPath (Join-Path $repoRoot "CHANGELOG.md") -Raw -Encoding UTF8
    $section = Get-ChangelogSection -Changelog $changelogText -Version $version
    if ([string]::IsNullOrWhiteSpace($section))
    {
        throw "CHANGELOG.md 缺少版本 v$version 對應章節或內文為空。"
    }
    $indexPath = Join-Path $repoRoot "docs\index.html"
    $indexText = Get-Content -LiteralPath $indexPath -Raw -Encoding UTF8
    if ($indexText -notmatch ('"softwareVersion"\s*:\s*"' + [regex]::Escape($version) + '"'))
    {
        throw "docs/index.html 的 JSON-LD softwareVersion 與 Cargo.toml ($version) 不一致。"
    }
    $verMatches = [regex]::Matches($indexText, 'data-app-version[^>]*>([^<]+)<')
    if ($verMatches.Count -eq 0)
    {
        throw "docs/index.html 找不到任何 data-app-version 標記。"
    }
    foreach ($m in $verMatches)
    {
        if (-not $m.Groups[1].Value.Contains($version))
        {
            throw "docs/index.html 的 data-app-version 內容 ($($m.Groups[1].Value)) 與 Cargo.toml ($version) 不一致。"
        }
    }
    if (Get-Command node -ErrorAction SilentlyContinue)
    {
        $jsFiles = @(Get-ChildItem -LiteralPath (Join-Path $repoRoot "docs\assets\js") -Filter "*.js" -Recurse -File | Sort-Object FullName)
        foreach ($file in $jsFiles)
        {
            node --check $file.FullName
            if ($LASTEXITCODE -ne 0) { throw "JavaScript 語法檢查失敗：$($file.FullName)" }
        }
        Write-Host "已通過版本一致性 (v$version) 與 $($jsFiles.Count) 個網站 JS 語法檢查。" -ForegroundColor DarkGray
    }
    else
    {
        Write-Host "已通過版本一致性 (v$version)；本機未安裝 node，略過網站 JS 語法檢查。" -ForegroundColor Yellow
    }

    Write-Host "[5/5] 檢查機密資訊 (betterleaks)..." -ForegroundColor Cyan
    if ($env:GITHUB_ACTIONS -eq 'true')
    {
        Write-Host "CI 環境已由獨立 betterleaks job 執行完整歷史掃描，略過重複掃描。" -ForegroundColor DarkGray
    }
    else
    {
        if (-not (Get-Command betterleaks -ErrorAction SilentlyContinue))
        {
            throw "未安裝 betterleaks，請先安裝後再執行品質門禁（例如：winget install Betterleaks.Betterleaks）。"
        }
        betterleaks fs . --config .betterleaks.toml --redact --no-banner
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[通過] Rust 品質門禁全部完成。" -ForegroundColor Green
}
finally
{
    Pop-Location
}
