#Requires -Version 7.1
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

function Invoke-Checked
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Label,

        [Parameter(Mandatory = $true)]
        [scriptblock]$Command
    )

    $global:LASTEXITCODE = 0
    & $Command
    if ($LASTEXITCODE -ne 0)
    {
        throw "$Label failed with exit code $LASTEXITCODE."
    }
}

function Get-CargoTargetDir
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $false)]
        [string]$RepoRoot
    )

    if ([string]::IsNullOrWhiteSpace($RepoRoot))
    {
        $RepoRoot = Get-RepoRoot
    }

    try
    {
        $prevLoc = Get-Location
        try
        {
            Set-Location -LiteralPath $RepoRoot
            $metaRaw = cargo metadata --format-version 1 --no-deps 2>$null
            if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($metaRaw))
            {
                $meta = $metaRaw | ConvertFrom-Json
                if ($meta.target_directory)
                {
                    return [string]$meta.target_directory
                }
            }
        }
        finally
        {
            Set-Location -LiteralPath $prevLoc
        }
    }
    catch
    {
        Write-Verbose "cargo metadata target_directory lookup failed: $($_.Exception.Message)"
    }

    if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR))
    {
        return [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)
    }

    return Join-Path $RepoRoot "target"
}

function Get-RepoRoot
{
    [CmdletBinding()]
    param()

    return [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..\.."))
}

function Initialize-ScriptEnvironment
{
    [CmdletBinding()]
    param()

    try
    {
        [Console]::InputEncoding = $Utf8NoBom
        [Console]::OutputEncoding = $Utf8NoBom
    }
    catch [System.IO.IOException]
    {
        Write-Verbose "Skipping console encoding setup: $($_.Exception.Message)"
    }
    Set-Variable -Name OutputEncoding -Value $Utf8NoBom -Scope 1
}

function Get-ProjectVersion
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $false)]
        [string]$RepoRoot
    )

    if ([string]::IsNullOrWhiteSpace($RepoRoot))
    {
        $RepoRoot = Get-RepoRoot
    }

    $cargoPath = Join-Path $RepoRoot "Cargo.toml"
    if (-not (Test-Path -LiteralPath $cargoPath))
    {
        throw "Version definition file not found: Cargo.toml ($cargoPath)"
    }

    $cargoText = Get-Content -LiteralPath $cargoPath -Raw -Encoding UTF8
    if ($cargoText -notmatch '(?ms)^\[workspace\.package\]\s*(.*?)(?=^\[|\Z)')
    {
        throw "Could not find [workspace.package] section in Cargo.toml"
    }
    $section = $Matches[1]
    if ($section -notmatch '(?m)^\s*version\s*=\s*"([^"]+)"')
    {
        throw "Could not parse version from [workspace.package] in Cargo.toml"
    }

    return $Matches[1].Trim()
}

function Get-ChangelogSection
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Changelog,

        [Parameter(Mandatory = $true)]
        [string]$Version
    )

    $escaped = [regex]::Escape($Version)
    $pattern = "(?ms)^##\s+\[?v?$escaped(?![\w.\-])\]?[^\r\n]*\r?\n(.*?)(?=^##\s+|\Z)"
    if ($Changelog -notmatch $pattern)
    {
        return $null
    }

    $body = $Matches[1].Trim()
    return [string]::IsNullOrWhiteSpace($body) ? $null : $body
}

function Get-Sha256Hex
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$LiteralPath
    )

    $fullPath = [System.IO.Path]::GetFullPath($LiteralPath)
    if (-not (Test-Path -LiteralPath $fullPath -PathType Leaf))
    {
        throw "File not found for hashing: $fullPath"
    }

    return (Get-FileHash -LiteralPath $fullPath -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Write-Sha256File
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$LiteralPath
    )

    $fullPath = [System.IO.Path]::GetFullPath($LiteralPath)
    $hash = Get-Sha256Hex -LiteralPath $fullPath
    $shaPath = "$fullPath.sha256"
    [System.IO.File]::WriteAllText(
        $shaPath,
        "$hash  $([System.IO.Path]::GetFileName($fullPath))`n",
        $Utf8NoBom
    )
    return $shaPath
}

function Invoke-SmokeTest
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$ExePath,

        [int]$TimeoutSeconds = 30
    )

    $fullExePath = [System.IO.Path]::GetFullPath($ExePath)
    if (-not (Test-Path -LiteralPath $fullExePath -PathType Leaf))
    {
        throw "Smoke test executable not found: $fullExePath"
    }

    $smokeDataDir = Join-Path ([System.IO.Path]::GetTempPath()) ("msm_smoke_" + [Guid]::NewGuid().ToString("N"))
    $null = [System.IO.Directory]::CreateDirectory($smokeDataDir)
    $settingsJson = [ordered]@{
        servers_root        = Join-Path $smokeDataDir "servers"
        auto_update_enabled = $false
    } | ConvertTo-Json
    [System.IO.File]::WriteAllText((Join-Path $smokeDataDir "user_settings.json"), $settingsJson, $Utf8NoBom)

    $psi = [System.Diagnostics.ProcessStartInfo]::new($fullExePath, "--smoke-test")
    $psi.EnvironmentVariables["MSM_USER_DATA_DIR"] = $smokeDataDir
    $psi.UseShellExecute = $false
    $proc = $null
    try
    {
        $proc = [System.Diagnostics.Process]::Start($psi)
        if (-not $proc.WaitForExit($TimeoutSeconds * 1000))
        {
            $proc.Kill($true)
            $null = $proc.WaitForExit(5000)
            throw "Smoke test timed out after $TimeoutSeconds seconds"
        }
        if ($proc.ExitCode -ne 0)
        {
            throw "Smoke test failed with exit code: $($proc.ExitCode)"
        }
    }
    finally
    {
        ${proc}?.Dispose()
        if (Test-Path -LiteralPath $smokeDataDir)
        {
            try
            {
                Remove-Item -LiteralPath $smokeDataDir -Recurse -Force
            }
            catch
            {
                Write-Warning "Failed to clean up smoke test temp directory ${smokeDataDir}: $($_.Exception.Message)"
            }
        }
    }
}

function Get-ReleaseExeName
{
    [CmdletBinding()]
    param()

    return 'MinecraftServerManager.exe'
}

function Get-ReleaseAssetNames
{
    [CmdletBinding()]
    param()

    $exeName = Get-ReleaseExeName
    return @(
        $exeName,
        "$exeName.sha256",
        "$exeName.intoto.jsonl",
        'MinecraftServerManager.spdx.json',
        'MinecraftServerManager.spdx.json.sha256'
    )
}

function Invoke-WithRetry
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [scriptblock]$Action,

        [Parameter(Mandatory = $true)]
        [string]$Description,

        [ValidateRange(1, 10)]
        [int]$MaxAttempts = 3
    )

    $lastError = $null
    for ($attempt = 1; $attempt -le $MaxAttempts; $attempt++)
    {
        $global:LASTEXITCODE = 0
        try
        {
            & $Action
            if ($LASTEXITCODE -eq 0)
            {
                return
            }
            $lastError = "exit code $LASTEXITCODE"
        }
        catch
        {
            $lastError = $_.Exception.Message
        }
        Write-Warning "${Description} failed (attempt $attempt): $lastError"

        if ($attempt -lt $MaxAttempts)
        {
            Start-Sleep -Seconds ($attempt * 2)
        }
    }

    throw "${Description} failed after $MaxAttempts attempts: $lastError"
}

function Save-VerifiedDownload
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Uri,

        [Parameter(Mandatory = $true)]
        [string]$OutFile,

        [Parameter(Mandatory = $true)]
        [ValidatePattern('^[0-9a-fA-F]{64}$')]
        [string]$ExpectedSha256,

        [Parameter(Mandatory = $true)]
        [string]$Description
    )

    [Uri]$parsedUri = $null
    if (-not [Uri]::TryCreate($Uri, [UriKind]::Absolute, [ref]$parsedUri) -or
        $parsedUri.Scheme -ne 'https' -or
        -not [string]::IsNullOrEmpty($parsedUri.UserInfo))
    {
        throw "$Description download URL must be an HTTPS URL without credentials: $Uri"
    }

    $targetPath = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($OutFile)
    $tempPath = "$targetPath.$([Guid]::NewGuid().ToString('N')).part"
    $expected = $ExpectedSha256.ToLowerInvariant()
    try
    {
        Invoke-WithRetry -Description "Download $Description" -Action { Invoke-WebRequest -Uri $parsedUri.AbsoluteUri -OutFile $tempPath }
        $actual = Get-Sha256Hex -LiteralPath $tempPath
        if ($actual -ne $expected)
        {
            throw "$Description SHA-256 mismatch: expected $expected, got $actual"
        }

        [System.IO.File]::Move($tempPath, $targetPath, $true)
    }
    catch
    {
        if (Test-Path -LiteralPath $tempPath)
        {
            Remove-Item -LiteralPath $tempPath -Force
        }
        throw
    }
}

function Get-HeadCommit
{
    [CmdletBinding()]
    param()

    $commit = git rev-parse HEAD
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($commit))
    {
        throw "Failed to determine current HEAD commit"
    }
    return ([string]$commit).Trim()
}

function Get-RemoteTagCommit
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Tag
    )

    if ($env:GITHUB_ACTIONS -eq 'true' -and -not [string]::IsNullOrWhiteSpace($env:GITHUB_REPOSITORY) -and $null -ne (Get-Command gh -ErrorAction SilentlyContinue))
    {
        $encodedTag = [System.Uri]::EscapeDataString($Tag)
        $refJson = gh api "repos/$env:GITHUB_REPOSITORY/git/ref/tags/$encodedTag" 2>&1
        if ($LASTEXITCODE -ne 0)
        {
            if ("$refJson" -match '404|Not Found')
            {
                $global:LASTEXITCODE = 0
                return $null
            }
            throw "Failed to query tag $Tag via GitHub API: $refJson"
        }

        $refObj = $refJson | ConvertFrom-Json
        if ($refObj.object.type -eq 'tag')
        {
            $tagJson = gh api "repos/$env:GITHUB_REPOSITORY/git/tags/$($refObj.object.sha)" 2>&1
            if ($LASTEXITCODE -ne 0)
            {
                throw "Failed to dereference annotated tag $Tag via GitHub API: $tagJson"
            }
            $tagObj = $tagJson | ConvertFrom-Json
            return ([string]$tagObj.object.sha).Trim()
        }
        return ([string]$refObj.object.sha).Trim()
    }

    throw "Get-RemoteTagCommit is only supported in GitHub Actions with gh CLI available."
}

function Test-ReleaseTagAtHead
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Tag
    )

    $headCommit = Get-HeadCommit
    $tagCommit = Get-RemoteTagCommit -Tag $Tag
    if ($null -ne $tagCommit -and $tagCommit -ne $headCommit)
    {
        throw "Tag $Tag already exists and points to a different commit [$tagCommit]; update the version number"
    }

    $global:LASTEXITCODE = 0
    return ($null -ne $tagCommit)
}

function Assert-ReleaseAssets
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$Directory
    )

    $actualNames = @(Get-ChildItem -LiteralPath $Directory -File | Select-Object -ExpandProperty Name)
    $missing = @(Get-ReleaseAssetNames | Where-Object { $_ -notin $actualNames })
    if ($missing.Count -gt 0)
    {
        throw "Missing required release assets: $($missing -join ', ')"
    }
}

function Assert-Sha256File
{
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [string]$ShaPath
    )

    $content = (Get-Content -LiteralPath $ShaPath -Raw -Encoding UTF8).Trim()
    if ($content -notmatch '^([0-9a-fA-F]{64})\s+[\*]?(.*)$')
    {
        throw "Failed to parse checksum file: $ShaPath"
    }

    $expected = $Matches[1]
    $targetName = $Matches[2].Trim()
    if ([string]::IsNullOrEmpty($targetName) -or $targetName -match '[\\/:]' -or $targetName -in '.', '..')
    {
        throw "Invalid target filename in checksum file: $targetName"
    }
    $target = Join-Path ([System.IO.Path]::GetDirectoryName([System.IO.Path]::GetFullPath($ShaPath))) $targetName
    if (-not (Test-Path -LiteralPath $target -PathType Leaf))
    {
        throw "File specified in checksum file does not exist: $targetName"
    }

    $actual = Get-Sha256Hex -LiteralPath $target
    if ($actual -ne $expected.ToLowerInvariant())
    {
        throw "Hash mismatch for ${targetName}: expected $expected, got $actual"
    }
    Write-Host " [SHA256 OK] $targetName"
}
