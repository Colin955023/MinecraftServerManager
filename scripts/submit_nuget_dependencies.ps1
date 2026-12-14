#Requires -Version 7.1
[CmdletBinding()]
param(
    [switch]$DryRun,
    [string]$OutputPath
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$commonScript = Join-Path $PSScriptRoot "lib" "Common.ps1"
if (-not (Test-Path -LiteralPath $commonScript))
{
    throw "找不到共用函式庫：$commonScript"
}
. $commonScript
Initialize-ScriptEnvironment

$repoRoot = Get-RepoRoot

function ConvertTo-NuGetPurl
{
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Version
    )
    $encodedName = [System.Uri]::EscapeDataString($Name)
    $encodedVersion = [System.Uri]::EscapeDataString($Version)
    return "pkg:nuget/$encodedName@$encodedVersion"
}

$lockFiles = @(
    Get-ChildItem -LiteralPath (Join-Path $repoRoot "src"), (Join-Path $repoRoot "tests") -Filter "packages.lock.json" -Recurse -File -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -notmatch '[/\\](bin|obj)[/\\]' } |
        Sort-Object FullName
)

if ($lockFiles.Count -eq 0)
{
    throw "在 src/ 與 tests/ 下找不到任何 packages.lock.json"
}

$manifests = [ordered]@{}
$totalPackages = 0

foreach ($lockFile in $lockFiles)
{
    $relativePath = [System.IO.Path]::GetRelativePath($repoRoot, $lockFile.FullName).Replace('\', '/')
    $scope = if ($relativePath.StartsWith('tests/', [System.StringComparison]::OrdinalIgnoreCase)) { 'development' } else { 'runtime' }
    $lockData = Get-Content -LiteralPath $lockFile.FullName -Raw -Encoding UTF8 | ConvertFrom-Json -AsHashtable

    if (-not $lockData.ContainsKey('dependencies') -or $null -eq $lockData['dependencies'])
    {
        continue
    }

    $resolved = [ordered]@{}

    # 先彙整整份 packages.lock.json 全 TFM／RID 節點的套件 -> PURL 對照表（不分大小寫），避免跨 RID 節點相依邊遺失
    $globalPurls = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    $nodePurlsByKey = @{}
    foreach ($tfmEntry in $lockData['dependencies'].GetEnumerator())
    {
        $packages = $tfmEntry.Value
        if ($null -eq $packages) { continue }

        $nodePurls = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::OrdinalIgnoreCase)
        foreach ($pkgEntry in $packages.GetEnumerator())
        {
            $pkgName = [string]$pkgEntry.Key
            $pkgInfo = $pkgEntry.Value
            if ($null -eq $pkgInfo) { continue }
            $pkgType = [string]$pkgInfo['type']
            if ($pkgType -eq 'Project' -or -not $pkgInfo.ContainsKey('resolved') -or [string]::IsNullOrWhiteSpace([string]$pkgInfo['resolved']))
            {
                continue
            }
            $purl = ConvertTo-NuGetPurl -Name $pkgName -Version ([string]$pkgInfo['resolved'])
            $nodePurls[$pkgName] = $purl
            if (-not $globalPurls.ContainsKey($pkgName))
            {
                $globalPurls[$pkgName] = $purl
            }
        }
        $nodePurlsByKey[[string]$tfmEntry.Key] = $nodePurls
    }

    foreach ($tfmEntry in $lockData['dependencies'].GetEnumerator())
    {
        $packages = $tfmEntry.Value
        if ($null -eq $packages) { continue }

        $nodePurls = $nodePurlsByKey[[string]$tfmEntry.Key]
        foreach ($pkgEntry in $packages.GetEnumerator())
        {
            $pkgName = [string]$pkgEntry.Key
            if (-not $nodePurls.ContainsKey($pkgName)) { continue }

            $pkgInfo = $pkgEntry.Value
            $purl = $nodePurls[$pkgName]
            $relationship = if ([string]$pkgInfo['type'] -eq 'Direct') { 'direct' } else { 'indirect' }

            $childDeps = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
            if ($pkgInfo.ContainsKey('dependencies') -and $null -ne $pkgInfo['dependencies'])
            {
                foreach ($depName in $pkgInfo['dependencies'].Keys)
                {
                    $depKey = [string]$depName
                    if ($nodePurls.ContainsKey($depKey))
                    {
                        $null = $childDeps.Add($nodePurls[$depKey])
                    }
                    elseif ($globalPurls.ContainsKey($depKey))
                    {
                        $null = $childDeps.Add($globalPurls[$depKey])
                    }
                }
            }

            if ($resolved.Contains($purl))
            {
                $existing = $resolved[$purl]
                if ($relationship -eq 'direct')
                {
                    $existing['relationship'] = 'direct'
                }
                foreach ($existingDep in $existing['dependencies'])
                {
                    $null = $childDeps.Add([string]$existingDep)
                }
                $existing['dependencies'] = @($childDeps | Sort-Object)
            }
            else
            {
                $resolved[$purl] = [ordered]@{
                    package_url  = $purl
                    relationship = $relationship
                    scope        = $scope
                    dependencies = @($childDeps | Sort-Object)
                }
            }
        }
    }

    $sortedResolved = [ordered]@{}
    foreach ($key in ($resolved.Keys | Sort-Object))
    {
        $item = $resolved[$key]
        if ($item['dependencies'].Count -eq 0)
        {
            $item.Remove('dependencies')
        }
        $sortedResolved[$key] = $item
    }

    $totalPackages += $sortedResolved.Count
    $manifests[$relativePath] = [ordered]@{
        name     = $relativePath
        file     = [ordered]@{
            source_location = $relativePath
        }
        resolved = $sortedResolved
    }

    Write-Host (" [解析完成] {0}：{1} 個 NuGet 套件（{2}）" -f $relativePath, $sortedResolved.Count, $scope)
}

$sha = if ($env:GITHUB_SHA) { $env:GITHUB_SHA } else { Get-HeadCommit }
$ref = if ($env:GITHUB_REF) { $env:GITHUB_REF } else { "refs/heads/master" }
$repo = if ($env:GITHUB_REPOSITORY) { $env:GITHUB_REPOSITORY } else { "Colin955023/MinecraftServerManager" }
$runId = if ($env:GITHUB_RUN_ID) { $env:GITHUB_RUN_ID } else { "local" }
$workflow = if ($env:GITHUB_WORKFLOW) { $env:GITHUB_WORKFLOW } else { "NuGet Dependency Submission" }
$jobName = if ($env:GITHUB_JOB) { $env:GITHUB_JOB } else { "submit" }
$serverUrl = if ($env:GITHUB_SERVER_URL) { $env:GITHUB_SERVER_URL } else { "https://github.com" }

$jobObj = [ordered]@{
    id         = $runId
    correlator = "$workflow-$jobName"
}
if ($env:GITHUB_RUN_ID -and $env:GITHUB_REPOSITORY)
{
    $jobObj['html_url'] = "$serverUrl/$repo/actions/runs/$runId"
}

$snapshot = [ordered]@{
    version   = 0
    job       = $jobObj
    sha       = $sha
    ref       = $ref
    detector  = [ordered]@{
        name    = "nuget-packages-lock-submission"
        version = "1.0.0"
        url     = "$serverUrl/$repo/blob/master/scripts/submit_nuget_dependencies.ps1"
    }
    scanned   = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ", [System.Globalization.CultureInfo]::InvariantCulture)
    manifests = $manifests
}

$json = $snapshot | ConvertTo-Json -Depth 10 -Compress

if (-not [string]::IsNullOrWhiteSpace($OutputPath))
{
    $resolvedOutput = if ([System.IO.Path]::IsPathRooted($OutputPath)) { $OutputPath } else { Join-Path $repoRoot $OutputPath }
    [System.IO.File]::WriteAllText($resolvedOutput, ($snapshot | ConvertTo-Json -Depth 10) + "`n", $Utf8NoBom)
    Write-Host "已輸出快照 JSON 至：$resolvedOutput"
}

Write-Host ("共計 {0} 個鎖定檔、{1} 筆解析套件（commit: {2}, ref: {3}）" -f $manifests.Count, $totalPackages, $sha, $ref)

if ($DryRun)
{
    Write-Host "DryRun 模式：未呼叫 GitHub Dependency Submission API。"
    exit 0
}

$repoSegments = $repo -split '/'
if ($repo -notmatch '\A[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+\z' -or $repoSegments[0] -in @('.', '..') -or $repoSegments[1] -in @('.', '..'))
{
    throw "無效的 GitHub 儲存庫識別碼，拒絕呼叫 gh api：$repo"
}

Invoke-WithRetry -Description "提交 NuGet 相依圖快照至 GitHub Dependency Graph" -Action {
    $response = $json | gh api --method POST "repos/$repo/dependency-graph/snapshots" `
        -H "Accept: application/vnd.github+json" `
        -H "X-GitHub-Api-Version: 2022-11-28" `
        --input -
    if ($LASTEXITCODE -ne 0)
    {
        throw "提交 NuGet 相依圖快照失敗（結束代碼：$LASTEXITCODE）"
    }
    Write-Host "GitHub API 回應：$response"
}
