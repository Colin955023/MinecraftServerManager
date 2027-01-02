#Requires -Version 7.1
[CmdletBinding()]
param(
    [switch]$Coverage,
    [switch]$Fix
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot "lib\Common.ps1")
Initialize-ScriptEnvironment

$isGitHubActions = ($env:GITHUB_ACTIONS -eq 'true')
$isCi = ($isGitHubActions -or $env:CI -eq 'true')
$runAutoFix = ($Fix -and -not $isCi)

$repoRoot = Get-RepoRoot
Push-Location $repoRoot
try
{
    Write-Host "[Preflight] Checking required tools..." -ForegroundColor Cyan
    $requiredTools = [ordered]@{
        "cargo"         = "cargo"
        "cargo-machete" = "cargo-machete (e.g., cargo install cargo-machete)"
        "cargo-deny"    = "cargo-deny (e.g., cargo install --locked cargo-deny)"
    }
    if ($Coverage) { $requiredTools["cargo-llvm-cov"] = "cargo-llvm-cov (install cargo-llvm-cov and llvm-tools-preview)" }
    else { $requiredTools["cargo-nextest"] = "cargo-nextest (e.g., cargo install --locked cargo-nextest)" }
    if (-not $isGitHubActions)
    {
        $requiredTools["node"] = "node (required for website JS syntax check)"
        $requiredTools["betterleaks"] = "betterleaks (e.g., winget install Betterleaks.Betterleaks)"
    }
    $missingRequired = @(
        foreach ($entry in $requiredTools.GetEnumerator())
        {
            if (-not (Get-Command $entry.Key -ErrorAction SilentlyContinue)) { $entry.Value }
        }
    )
    if ($missingRequired.Count -gt 0)
    {
        throw ("Missing required tool(s): " + ($missingRequired -join "; "))
    }

    if ($runAutoFix)
    {
        Write-Host "[1/6] Formatting code (cargo fmt --all)..." -ForegroundColor Cyan
        Invoke-Checked "cargo fmt" { cargo fmt --all }

        Write-Host "[2/6] Applying safe Clippy fixes and running strict lints..." -ForegroundColor Cyan
        Invoke-Checked "cargo clippy --fix" { cargo clippy --fix --allow-dirty --allow-staged --workspace --all-targets --locked }
        Invoke-Checked "cargo fmt" { cargo fmt --all }
        Invoke-Checked "cargo clippy" { cargo clippy --quiet --workspace --all-targets --locked -- -D warnings }
    }
    else
    {
        Write-Host "[1/6] Checking formatting (cargo fmt --check)..." -ForegroundColor Cyan
        Invoke-Checked "cargo fmt --check" { cargo fmt --all -- --check }

        Write-Host "[2/6] Checking code quality (cargo clippy --locked)..." -ForegroundColor Cyan
        Invoke-Checked "cargo clippy" { cargo clippy --quiet --workspace --all-targets --locked -- -D warnings }
    }

    Write-Host "[3/6] Checking unused dependencies (cargo machete) and licenses/bans/sources (cargo deny)..." -ForegroundColor Cyan
    Invoke-Checked "cargo machete" { cargo machete }
    # Advisories are intentionally audited separately via cargo-audit in CI.
    Invoke-Checked "cargo deny" { cargo deny check --hide-inclusion-graph licenses bans sources }

    if ($Coverage)
    {
        Write-Host "[4/6] Running tests, doctests, and coverage (cargo llvm-cov --locked)..." -ForegroundColor Cyan
        $covJson = Join-Path ([System.IO.Path]::GetTempPath()) ("msm-llvm-cov-" + [Guid]::NewGuid().ToString("N") + ".json")
        try
        {
            Invoke-Checked "cargo llvm-cov" { cargo llvm-cov --quiet --workspace --locked --no-report }
            Invoke-Checked "cargo llvm-cov report" { cargo llvm-cov report --json --summary-only --output-path $covJson }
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
            $thresholds = [ordered]@{ "msm-domain" = 80.0; "msm-core" = 80.0; "msm-infra" = 60.0 }
            $failed = $false
            foreach ($reqCrate in $thresholds.Keys)
            {
                if (-not $groups.Contains($reqCrate))
                {
                    Write-Host ("  {0,-12} MISSING from coverage report [FAIL >= {1}%]" -f $reqCrate, $thresholds[$reqCrate]) -ForegroundColor Red
                    $failed = $true
                }
            }
            foreach ($name in ($groups.Keys | Sort-Object))
            {
                $g = $groups[$name]
                $pct = if ($g.Count -gt 0) { ($g.Covered * 100.0) / $g.Count } else { 0.0 }
                $reqText = ""
                $color = "Gray"
                if ($thresholds.Contains($name))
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
        Invoke-Checked "cargo test --doc" { cargo test --doc --workspace --locked }
    }
    else
    {
        Write-Host "[4/6] Running tests (cargo nextest run --locked) and doctests..." -ForegroundColor Cyan
        Invoke-Checked "cargo nextest" { cargo nextest run --workspace --locked --status-level fail --final-status-level fail }
        Invoke-Checked "cargo test --doc" { cargo test --doc --workspace --locked }
    }

    Write-Host "[5/6] Checking version consistency and website JS syntax..." -ForegroundColor Cyan
    $version = Get-ProjectVersion -RepoRoot $repoRoot
    $changelogText = Get-Content -LiteralPath (Join-Path $repoRoot "CHANGELOG.md") -Raw -Encoding UTF8
    $section = Get-ChangelogSection -Changelog $changelogText -Version $version
    if ([string]::IsNullOrWhiteSpace($section))
    {
        throw "CHANGELOG.md is missing a non-empty section for v$version."
    }
    $indexFiles = @("website\index.html")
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
    if ($isGitHubActions)
    {
        Write-Host "Version consistency passed (v$version); CI website JS check is handled by the betterleaks job." -ForegroundColor DarkGray
    }
    else
    {
        $jsFiles = @(Get-ChildItem -LiteralPath (Join-Path $repoRoot "website\assets\js") -Filter "*.js" -Recurse -File | Sort-Object FullName)
        if ($jsFiles.Count -eq 0)
        {
            throw "No JavaScript files found under website\assets\js."
        }
        foreach ($file in $jsFiles)
        {
            Invoke-Checked "JavaScript syntax check ($($file.Name))" { node --check $file.FullName }
        }
        Write-Host "Version consistency passed (v$version) and $($jsFiles.Count) website JS file(s) validated." -ForegroundColor DarkGray
    }

    Write-Host "[6/6] Scanning for secrets (betterleaks)..." -ForegroundColor Cyan
    if ($isGitHubActions)
    {
        Write-Host "CI runs full history scanning in the dedicated betterleaks job; skipping duplicate scan." -ForegroundColor DarkGray
    }
    else
    {
        Invoke-Checked "betterleaks" { betterleaks fs . --config .betterleaks.toml --redact --no-banner }
    }

    Write-Host "[PASS] Rust quality gate completed." -ForegroundColor Green
}
finally
{
    Pop-Location
}
