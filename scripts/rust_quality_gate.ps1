#Requires -Version 7.1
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
        Write-Host "[1/6] Formatting code (cargo fmt --all)..." -ForegroundColor Cyan
        cargo fmt --all
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host "[2/6] Applying safe Clippy fixes and running strict lints..." -ForegroundColor Cyan
        cargo clippy --fix --allow-dirty --allow-staged --workspace --all-targets --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo fmt --all
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo clippy --quiet --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    else
    {
        Write-Host "[1/6] Checking formatting (cargo fmt)..." -ForegroundColor Cyan
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host "[2/6] Checking code quality (cargo clippy --locked)..." -ForegroundColor Cyan
        cargo clippy --quiet --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[3/6] Checking unused dependencies (cargo machete)..." -ForegroundColor Cyan
    if (-not (Get-Command cargo-machete -ErrorAction SilentlyContinue))
    {
        throw "cargo-machete is not installed. Install it before running the quality gate (e.g., from bnjbvr/cargo-machete Releases)."
    }
    cargo machete
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if ($Coverage)
    {
        Write-Host "[4/6] Running tests and coverage (cargo llvm-cov --locked)..." -ForegroundColor Cyan
        if (-not (Get-Command cargo-llvm-cov -ErrorAction SilentlyContinue))
        {
            throw "cargo-llvm-cov is not installed. Install cargo-llvm-cov and llvm-tools-preview first."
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
                    if ($pct -lt $min) { $reqText = " [BELOW ${min}%]"; $color = "Red"; $failed = $true }
                    else { $reqText = " [PASS >= ${min}%]"; $color = "Green" }
                }
                Write-Host ("  {0,-12} {1,6:N2}% ({2}/{3} lines){4}" -f $name, $pct, $g.Covered, $g.Count, $reqText) -ForegroundColor $color
            }
            $tot = $covData.totals.lines
            Write-Host ("  {0,-12} {1,6:N2}% ({2}/{3} lines)" -f "TOTAL", [double]$tot.percent, [int]$tot.covered, [int]$tot.count) -ForegroundColor Cyan
            if ($failed) { throw "Coverage threshold not met" }
        }
        finally
        {
            Remove-Item -LiteralPath $covJson -Force -ErrorAction SilentlyContinue
        }
    }
    else
    {
        Write-Host "[4/6] Running tests (cargo test --locked)..." -ForegroundColor Cyan
        cargo test --quiet --workspace --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[5/6] Checking version consistency and website JS syntax..." -ForegroundColor Cyan
    $version = Get-ProjectVersion -RepoRoot $repoRoot
    $changelogText = Get-Content -LiteralPath (Join-Path $repoRoot "CHANGELOG.md") -Raw -Encoding UTF8
    $section = Get-ChangelogSection -Changelog $changelogText -Version $version
    if ([string]::IsNullOrWhiteSpace($section))
    {
        throw "CHANGELOG.md is missing a non-empty section for v$version."
    }
    $indexFiles = @("website\index.html", "website\en\index.html")
    foreach ($relIndex in $indexFiles)
    {
        $indexPath = Join-Path $repoRoot $relIndex
        $indexText = Get-Content -LiteralPath $indexPath -Raw -Encoding UTF8
        if ($indexText -notmatch ('"softwareVersion"\s*:\s*"' + [regex]::Escape($version) + '"'))
        {
            throw "$relIndex JSON-LD softwareVersion does not match Cargo.toml ($version)."
        }
        $verMatches = [regex]::Matches($indexText, 'data-app-version[^>]*>([^<]+)<')
        if ($verMatches.Count -eq 0)
        {
            throw "$relIndex has no data-app-version markers."
        }
        foreach ($m in $verMatches)
        {
            if ($m.Groups[1].Value.Trim() -notmatch ('(?<![\w.\-])v?' + [regex]::Escape($version) + '(?![\w.\-])'))
            {
                throw "$relIndex data-app-version ($($m.Groups[1].Value)) does not match Cargo.toml ($version)."
            }
        }
    }
    if ($env:GITHUB_ACTIONS -eq 'true')
    {
        Write-Host "Version consistency passed (v$version); CI website JS check is handled by the betterleaks job." -ForegroundColor DarkGray
    }
    elseif (Get-Command node -ErrorAction SilentlyContinue)
    {
        $jsFiles = @(Get-ChildItem -LiteralPath (Join-Path $repoRoot "website\assets\js") -Filter "*.js" -Recurse -File | Sort-Object FullName)
        foreach ($file in $jsFiles)
        {
            node --check $file.FullName
            if ($LASTEXITCODE -ne 0) { throw "JavaScript syntax check failed: $($file.FullName)" }
        }
        Write-Host "Version consistency passed (v$version) and $($jsFiles.Count) website JS file(s) validated." -ForegroundColor DarkGray
    }
    else
    {
        Write-Host "Version consistency passed (v$version); node not found locally, skipping website JS syntax check." -ForegroundColor Yellow
    }

    Write-Host "[6/6] Scanning for secrets (betterleaks)..." -ForegroundColor Cyan
    if ($env:GITHUB_ACTIONS -eq 'true')
    {
        Write-Host "CI runs full history scanning in the dedicated betterleaks job; skipping duplicate scan." -ForegroundColor DarkGray
    }
    else
    {
        if (-not (Get-Command betterleaks -ErrorAction SilentlyContinue))
        {
            throw "betterleaks is not installed. Install it before running the quality gate (e.g., winget install Betterleaks.Betterleaks)."
        }
        betterleaks fs . --config .betterleaks.toml --redact --no-banner
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[PASS] Rust quality gate completed." -ForegroundColor Green
}
finally
{
    Pop-Location
}
