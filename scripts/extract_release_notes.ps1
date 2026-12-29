#Requires -Version 7.1
[CmdletBinding()]
param(
    [string]$ChangelogPath = "CHANGELOG.md",
    [string]$OutputPath = "release_notes.md"
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

. (Join-Path $PSScriptRoot "lib\Common.ps1")
Initialize-ScriptEnvironment

$repoRoot = Get-RepoRoot
$version = Get-ProjectVersion -RepoRoot $repoRoot

$tag = "v$version"
Write-Host "Resolved version: $version, tag: $tag"

$resolvedChangelog = if ([System.IO.Path]::IsPathRooted($ChangelogPath)) { $ChangelogPath } else { Join-Path $repoRoot $ChangelogPath }
$resolvedOutput = if ([System.IO.Path]::IsPathRooted($OutputPath)) { $OutputPath } else { Join-Path $repoRoot $OutputPath }

if (-not (Test-Path -LiteralPath $resolvedChangelog))
{
    throw "CHANGELOG file not found: $resolvedChangelog"
}

$changelog = Get-Content -LiteralPath $resolvedChangelog -Raw -Encoding UTF8
$notes = Get-ChangelogSection -Changelog $changelog -Version $version
if ($null -eq $notes)
{
    throw "Section for version $version not found or empty in CHANGELOG.md"
}

$lfNotes = ($notes.Trim() -replace "\r\n", "`n") + "`n"
[System.IO.File]::WriteAllText($resolvedOutput, $lfNotes, $Utf8NoBom)
Write-Host "Extracted release notes to: $resolvedOutput"

if ($env:GITHUB_OUTPUT)
{
    if ($version -notmatch '\A\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?\z')
    {
        throw "Version string is not valid SemVer; refusing to write GITHUB_OUTPUT: $version"
    }
    "tag_name=$tag" | Out-File -LiteralPath $env:GITHUB_OUTPUT -Encoding utf8 -Append
    "version=$version" | Out-File -LiteralPath $env:GITHUB_OUTPUT -Encoding utf8 -Append
}
