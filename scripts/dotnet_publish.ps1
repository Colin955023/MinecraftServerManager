#Requires -Version 7.1
[CmdletBinding()]
param(
    # 發布後將 ZIP 解壓縮到暫存目錄並啟動主程式，驗證可正常初始化（預設不啟用）
    [switch]$SmokeTest
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$commonScript = Join-Path $PSScriptRoot "lib\Common.ps1"
if (-not (Test-Path -LiteralPath $commonScript))
{
    throw "找不到共用函式庫：$commonScript"
}
. $commonScript
Initialize-ScriptEnvironment

$repoRoot = Get-RepoRoot
$projectPath = Join-Path $repoRoot "src\MinecraftServerManager.App\MinecraftServerManager.App.csproj"
$outputRoot = Join-Path $repoRoot "output"
$publishDir = Join-Path $outputRoot "MinecraftServerManager"
$exeName = "MinecraftServerManager.exe"
$zipPath = Join-Path $outputRoot (Get-ReleaseZipName)

# 主程式與 Windows App SDK 執行所需的核心檔案
$requiredFiles = @($exeName, 'MinecraftServerManager.pri', 'Microsoft.ui.xaml.dll', 'Microsoft.WindowsAppRuntime.dll')
# 不得散布的建置產物：除錯符號、XML 文件、中繼資料與未編譯的 XAML
$forbiddenExtensions = @('.pdb', '.xml', '.winmd', '.xaml')

function Assert-PublishLayout
{
    $missing = @($requiredFiles | Where-Object { -not (Test-Path -LiteralPath (Join-Path $publishDir $_) -PathType Leaf) })
    if ($missing.Count -gt 0)
    {
        throw "發布輸出缺少必要檔案：$($missing -join ', ')"
    }

    $forbidden = @(Get-ChildItem -LiteralPath $publishDir -File -Recurse | Where-Object { $_.Extension -in $forbiddenExtensions })
    if ($forbidden.Count -gt 0)
    {
        throw "發布輸出含不應散布的檔案：$(($forbidden | ForEach-Object { [System.IO.Path]::GetRelativePath($publishDir, $_.FullName) }) -join ', ')"
    }
}

if (Test-Path -LiteralPath $outputRoot)
{
    Remove-Item -LiteralPath $outputRoot -Recurse -Force
}

Write-Host "=== 發布 NativeAOT 主程式 ==="
# 分析器與程式碼樣式已由品質門禁驗證，發布時略過以縮短建置（ILC 的裁剪與 AOT 警告仍會輸出）
& dotnet publish $projectPath -c Release -o $publishDir -p:RestoreLockedMode=true -p:RunAnalyzers=false -p:EnforceCodeStyleInBuild=false -p:GenerateDocumentationFile=false
if ($LASTEXITCODE -ne 0)
{
    throw "發布建置失敗 (ExitCode: $LASTEXITCODE)"
}
Assert-PublishLayout

Write-Host "=== 建立發布 ZIP ==="
# 檔案直接放在 ZIP 根目錄，解壓縮後即可執行，自動更新也依此結構覆蓋主程式目錄
[System.IO.Compression.ZipFile]::CreateFromDirectory($publishDir, $zipPath, [System.IO.Compression.CompressionLevel]::SmallestSize, $false)

if ($SmokeTest)
{
    Write-Host "=== 執行啟動煙霧測試（ZIP 解壓縮後） ==="
    $smokeDir = Join-Path ([System.IO.Path]::GetTempPath()) ("msm_smoke_app_" + [Guid]::NewGuid().ToString("N"))
    try
    {
        [System.IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $smokeDir)
        Invoke-SmokeTest -ExePath (Join-Path $smokeDir $exeName)
    }
    finally
    {
        if (Test-Path -LiteralPath $smokeDir)
        {
            try
            {
                Remove-Item -LiteralPath $smokeDir -Recurse -Force
            }
            catch
            {
                Write-Warning "無法清理煙霧測試暫存目錄 ${smokeDir}：$($_.Exception.Message)"
            }
        }
    }
}

$folderBytes = (Get-ChildItem -LiteralPath $publishDir -File -Recurse | Measure-Object -Property Length -Sum).Sum
Write-Host ("主程式大小：{0:N2} MB" -f ((Get-Item -LiteralPath (Join-Path $publishDir $exeName)).Length / 1MB))
Write-Host ("資料夾大小：{0:N2} MB" -f ($folderBytes / 1MB))
Write-Host ("ZIP 大小  ：{0:N2} MB" -f ((Get-Item -LiteralPath $zipPath).Length / 1MB))
Write-Host "SHA-256   ：$(Get-Sha256Hex -LiteralPath $zipPath)  $(Split-Path -Leaf $zipPath)"
