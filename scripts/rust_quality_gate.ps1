#Requires -Version 7.1
<#
.SYNOPSIS
    執行 Rust 品質門禁檢查（fmt、clippy、cargo machete、test/coverage、版本一致性、網站 JS 語法、機密掃描）。
.PARAMETER CheckOnly
    僅檢查不自動修改程式碼（CI 環境自動啟用）。
.PARAMETER Coverage
    改用 cargo-llvm-cov 執行測試並檢查覆蓋率門檻（msm-domain/msm-core >= 80%，msm-infra >= 60%），僅輸出各組件總覆蓋率。
#>

param(
    [switch]$CheckOnly,
    [switch]$Coverage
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
        Write-Host "[1/6] 自動格式化 (cargo fmt --all)..." -ForegroundColor Cyan
        cargo fmt --all
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host "[2/6] 自動修復可安全套用之 Clippy 建議並執行嚴格檢查..." -ForegroundColor Cyan
        cargo clippy --fix --allow-dirty --allow-staged --workspace --all-targets --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo fmt --all
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo clippy --quiet --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    else
    {
        Write-Host "[1/6] 檢查格式 (cargo fmt)..." -ForegroundColor Cyan
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host "[2/6] 檢查程式碼品質 (cargo clippy --locked)..." -ForegroundColor Cyan
        cargo clippy --quiet --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[3/6] 檢查未使用依賴 (cargo machete)..." -ForegroundColor Cyan
    if (-not (Get-Command cargo-machete -ErrorAction SilentlyContinue))
    {
        throw "未安裝 cargo-machete，請先安裝後再執行品質門禁（建議至 bnjbvr/cargo-machete Releases 下載預編譯檔）。"
    }
    cargo machete
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if ($Coverage)
    {
        Write-Host "[4/6] 執行測試與覆蓋率檢查 (cargo llvm-cov --locked)..." -ForegroundColor Cyan
        if (-not (Get-Command cargo-llvm-cov -ErrorAction SilentlyContinue))
        {
            throw "未安裝 cargo-llvm-cov，請先安裝 cargo-llvm-cov 與 llvm-tools-preview。"
        }
        $covJson = Join-Path $repoRoot "target\llvm-cov-summary.json"
        try
        {
            cargo llvm-cov --quiet --workspace --locked --no-report
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            cargo llvm-cov report --json --summary-only --output-path $covJson
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $covData = (Get-Content -LiteralPath $covJson -Raw -Encoding UTF8 | ConvertFrom-Json).data[0]
            $groups = [ordered]@{}
            foreach ($f in $covData.files)
            {
                if ($f.filename -match '[\\/]crates[\\/]([^\\/]+)[\\/]')
                {
                    $crateName = $Matches[1]
                    if (-not $groups.Contains($crateName)) { $groups[$crateName] = @{ Covered = 0; Count = 0 } }
                    $groups[$crateName].Covered += [int]$f.summary.lines.covered
                    $groups[$crateName].Count += [int]$f.summary.lines.count
                }
            }
            $thresholds = @{ "msm-domain" = 80.0; "msm-core" = 80.0; "msm-infra" = 60.0 }
            $failed = $false
            foreach ($name in ($groups.Keys | Sort-Object))
            {
                $g = $groups[$name]
                $pct = if ($g.Count -gt 0) { ($g.Covered * 100.0) / $g.Count } else { 0.0 }
                $reqText = ""
                $color = "Gray"
                if ($thresholds.ContainsKey($name))
                {
                    $min = $thresholds[$name]
                    if ($pct -lt $min) { $reqText = " [未達 ${min}%]"; $color = "Red"; $failed = $true }
                    else { $reqText = " [門檻 ${min}% 通過]"; $color = "Green" }
                }
                Write-Host ("  {0,-12} {1,6:N2}% ({2}/{3} 行){4}" -f $name, $pct, $g.Covered, $g.Count, $reqText) -ForegroundColor $color
            }
            $tot = $covData.totals.lines
            Write-Host ("  {0,-12} {1,6:N2}% ({2}/{3} 行)" -f "TOTAL", [double]$tot.percent, [int]$tot.covered, [int]$tot.count) -ForegroundColor Cyan
            if ($failed) { throw "覆蓋率未達門檻" }
        }
        finally
        {
            Remove-Item -LiteralPath $covJson -Force -ErrorAction SilentlyContinue
        }
    }
    else
    {
        Write-Host "[4/6] 執行測試 (cargo test --locked)..." -ForegroundColor Cyan
        cargo test --quiet --workspace --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[5/6] 檢查版本一致性與網站 JS 語法..." -ForegroundColor Cyan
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
        if ($m.Groups[1].Value.Trim() -notmatch ('(?<![\w.\-])v?' + [regex]::Escape($version) + '(?![\w.\-])'))
        {
            throw "docs/index.html 的 data-app-version 內容 ($($m.Groups[1].Value)) 與 Cargo.toml ($version) 不一致。"
        }
    }
    if ($env:GITHUB_ACTIONS -eq 'true')
    {
        Write-Host "已通過版本一致性 (v$version)；CI 網站 JS 語法檢查由 betterleaks job 負責。" -ForegroundColor DarkGray
    }
    elseif (Get-Command node -ErrorAction SilentlyContinue)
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

    Write-Host "[6/6] 檢查機密資訊 (betterleaks)..." -ForegroundColor Cyan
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
