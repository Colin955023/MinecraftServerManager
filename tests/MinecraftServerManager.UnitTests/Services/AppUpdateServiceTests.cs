using System.Buffers.Binary;
using System.IO.Compression;
using System.Reflection.PortableExecutable;
using System.Security.Cryptography;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Services;

namespace MinecraftServerManager.UnitTests.Services;

public sealed class AppUpdateServiceTests : IDisposable
{
    private const string NewerVersion = "99.0.0";
    private const string TrustedAssetBase = Core.AppInfo.RepositoryUrl + "/releases/download/v" + NewerVersion + "/";
    private const string AssetName = GitHubReleaseTrustPolicy.ReleaseZipName;
    private const string ExeName = AppUpdateService.PackageExecutableName;

    private readonly TempDirectory _testDirTemp = new("msm_update_test_");
    private readonly string _testDir;

    public AppUpdateServiceTests()
    {
        _testDir = _testDirTemp.FullName;
    }

    public void Dispose() => _testDirTemp.Dispose();

    private string TargetZip => Path.Combine(_testDir, AssetName);

    private static UpdateCheckResult CreateTrustedUpdate() => TestUpdateResults.Create(
        latestVersion: NewerVersion,
        downloadUrl: TrustedAssetBase + AssetName,
        sha256ChecksumUrl: TrustedAssetBase + AssetName + ".sha256");

    /// <summary>建立模擬發布檔下載的 HTTP 替身</summary>
    private static StubHttpPort CreateHttpPort(string? checksumResponse, byte[]? fileBytes, Exception? checksumException = null) =>
        new()
        {
            TextHandler = _ => checksumException is null ? checksumResponse : throw checksumException,
            DownloadHandler = request =>
            {
                if (fileBytes is null)
                {
                    return Task.FromResult(new HttpResult(false, "Download failed"));
                }

                Directory.CreateDirectory(Path.GetDirectoryName(request.TargetPath)!);
                File.WriteAllBytes(request.TargetPath, fileBytes);

                if (!string.IsNullOrEmpty(request.ExpectedHash))
                {
                    string actualHash = Convert.ToHexStringLower(SHA256.HashData(fileBytes));
                    if (!string.Equals(actualHash, request.ExpectedHash, StringComparison.OrdinalIgnoreCase))
                    {
                        return Task.FromResult(new HttpResult(false, "Hash mismatch"));
                    }
                }

                request.Progress?.Report(new HttpProgress(fileBytes.Length, fileBytes.Length));
                return Task.FromResult(new HttpResult(true, null, fileBytes.Length));
            },
        };

    private static VerifiedUpdate Verified(string path) =>
        new(path, Convert.ToHexStringLower(SHA256.HashData(File.ReadAllBytes(path))));

    /// <summary>建立發布 ZIP 位元組；成員為相對路徑與內容</summary>
    private static byte[] CreatePackageBytes(params (string Path, byte[] Content)[] entries)
    {
        using var stream = new MemoryStream();
        using (var archive = new ZipArchive(stream, ZipArchiveMode.Create, leaveOpen: true))
        {
            foreach (var (path, content) in entries)
            {
                using var entryStream = archive.CreateEntry(path).Open();
                entryStream.Write(content);
            }
        }

        return stream.ToArray();
    }

    private static byte[] CreateValidPackageBytes(byte marker = 0x01) =>
        CreatePackageBytes((ExeName, CreateValidPeBytes(marker)), ("lib.dll", [marker]), ("sub/res.pri", [marker]));

    private static byte[] CreateValidPeBytes(byte marker = 0)
    {
        byte[] bytes = CreateMinimalPeBytes(Machine.Amd64, 0x20B);
        bytes[^1] = marker;
        return bytes;
    }

    /// <summary>建立含舊版主程式檔案的暫存安裝目錄，回傳主程式路徑</summary>
    private string CreateInstallDir(out byte[] oldExe)
    {
        string installDir = Path.Combine(_testDir, "install");
        Directory.CreateDirectory(Path.Combine(installDir, "sub"));
        oldExe = CreateValidPeBytes(0xEE);
        string exePath = Path.Combine(installDir, ExeName);
        File.WriteAllBytes(exePath, oldExe);
        File.WriteAllBytes(Path.Combine(installDir, "lib.dll"), [0xEE]);
        File.WriteAllBytes(Path.Combine(installDir, "sub", "res.pri"), [0xEE]);
        File.WriteAllBytes(Path.Combine(installDir, "user_keep.txt"), [0x42]);
        return exePath;
    }

    private string WritePackage(byte[] bytes)
    {
        string packagePath = Path.Combine(_testDir, "updates", AssetName);
        Directory.CreateDirectory(Path.GetDirectoryName(packagePath)!);
        File.WriteAllBytes(packagePath, bytes);
        return packagePath;
    }

    private static void AssertOldVersionIntact(string installDir, byte[] oldExe)
    {
        Assert.Equal(oldExe, File.ReadAllBytes(Path.Combine(installDir, ExeName)));
        Assert.Equal([0xEE], File.ReadAllBytes(Path.Combine(installDir, "lib.dll")));
        Assert.Equal([0xEE], File.ReadAllBytes(Path.Combine(installDir, "sub", "res.pri")));
        Assert.Equal([0x42], File.ReadAllBytes(Path.Combine(installDir, "user_keep.txt")));
        Assert.False(Directory.Exists(Path.Combine(installDir, AppUpdateService.StagingDirectoryName)));
    }

    private AppUpdateService CreateService(IProcessRunner? processRunner = null) =>
        new(CreateHttpPort(null, null), _testDir, processRunner ?? NoOp.Create<IProcessRunner>(), TimeProvider.System);

    /// <summary>建立最小 PE 標頭位元組，可指定架構與 DLL 旗標</summary>
    private static byte[] CreateMinimalPeBytes(Machine machine, ushort optionalMagic, ushort characteristics = 0x0002, int minLength = 512)
    {
        const int peOffset = 0x40;
        const int optionalHeaderSize = 0xF0;
        const int coffOffset = peOffset + 4;
        byte[] bytes = new byte[Math.Max(minLength, coffOffset + 20 + optionalHeaderSize)];
        bytes[0] = (byte)'M';
        bytes[1] = (byte)'Z';
        BinaryPrimitives.WriteInt32LittleEndian(bytes.AsSpan(0x3C), peOffset);
        bytes[peOffset] = (byte)'P';
        bytes[peOffset + 1] = (byte)'E';
        BinaryPrimitives.WriteUInt16LittleEndian(bytes.AsSpan(coffOffset), (ushort)machine);
        BinaryPrimitives.WriteUInt16LittleEndian(bytes.AsSpan(coffOffset + 16), optionalHeaderSize);
        BinaryPrimitives.WriteUInt16LittleEndian(bytes.AsSpan(coffOffset + 18), characteristics);
        BinaryPrimitives.WriteUInt16LittleEndian(bytes.AsSpan(coffOffset + 20), optionalMagic);
        return bytes;
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("relative/MinecraftServerManager-win-x64.zip")]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadUrlEmptyOrRelative_ThrowsInvalidOperationException(string? downloadUrl)
    {
        var fakeHttp = CreateHttpPort(null, null);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);

        var update = TestUpdateResults.Create(latestVersion: NewerVersion, downloadUrl: downloadUrl, sha256ChecksumUrl: null);

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumMatchesAndPackageValid_Succeeds()
    {
        byte[] package = CreateValidPackageBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(package));

        var fakeHttp = CreateHttpPort($"{expectedSha256}  {AssetName}\n", package);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);

        var update = CreateTrustedUpdate();

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.True(File.Exists(resultPath));
        Assert.True(fakeHttp.DownloadCount > 0);

        // 雜湊檔與更新檔的重新導向都僅允許 GitHub 資產主機
        foreach (var policy in new[] { fakeHttp.LastTextRedirectPolicy!, fakeHttp.LastDownloadRedirectPolicy! })
        {
            Assert.True(policy.IsAllowed(new Uri("https://release-assets.githubusercontent.com/a")));
            Assert.False(policy.IsAllowed(new Uri("https://example.com/a")));
        }
    }

    [Theory]
    [InlineData(null, null)]
    [InlineData(TrustedAssetBase + "update.zip.sha256", "not-a-hash")]
    [InlineData("https://example.com/update.zip.sha256", null)]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumIsMissingOrInvalid_RejectsDownload(
        string? checksumUrl,
        string? checksumResponse)
    {
        var fakeHttp = CreateHttpPort(checksumResponse, CreateValidPackageBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + AssetName,
            sha256ChecksumUrl: checksumUrl);

        await Assert.ThrowsAsync<InvalidDataException>(() => service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.DownloadCount);
        Assert.False(File.Exists(TargetZip));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumRequestFails_RejectsDownload()
    {
        var fakeHttp = CreateHttpPort(null, CreateValidPackageBytes(), new IOException("checksum unavailable"));
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = CreateTrustedUpdate();

        await Assert.ThrowsAsync<IOException>(() => service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumMismatch_DeletesFileAndThrows()
    {
        byte[] package = CreateValidPackageBytes();
        string fakeSha256 = new('a', 64);

        var fakeHttp = CreateHttpPort(fakeSha256, package);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);

        var update = CreateTrustedUpdate();

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        string targetFile = TargetZip;
        Assert.False(File.Exists(targetFile));
    }

    [Theory]
    [InlineData("not_zip")]
    [InlineData("missing_exe")]
    [InlineData("exe_in_subfolder")]
    [InlineData("reserved_staging")]
    [InlineData("reserved_backup")]
    public async Task DownloadAndVerifyUpdateAsync_WhenPackageInvalid_DeletesFileAndThrows(string kind)
    {
        byte[] invalid = kind switch
        {
            "missing_exe" => CreatePackageBytes(("lib.dll", [0x01])),
            "reserved_staging" => CreatePackageBytes((ExeName, CreateValidPeBytes()), ("update_staging/x.dll", [0x01])),
            "reserved_backup" => CreatePackageBytes((ExeName, CreateValidPeBytes()), ("Update_Backup/x.dll", [0x01])),
            "exe_in_subfolder" => CreatePackageBytes(("bin/" + ExeName, CreateValidPeBytes())),
            _ => CreateValidPeBytes(),
        };
        string sha256 = Convert.ToHexStringLower(SHA256.HashData(invalid));
        var fakeHttp = CreateHttpPort(sha256, invalid);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);

        await Assert.ThrowsAsync<InvalidDataException>(() =>
            service.DownloadAndVerifyUpdateAsync(CreateTrustedUpdate(), cancellationToken: TestContext.Current.CancellationToken));

        Assert.False(File.Exists(TargetZip));
        Assert.False(File.Exists(TargetZip + ".part"));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenCachedFileMatches_ReusesWithoutDownloading()
    {
        byte[] package = CreateValidPackageBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(package));

        string targetFile = TargetZip;
        File.WriteAllBytes(targetFile, package);

        var fakeHttp = CreateHttpPort(expectedSha256, package);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);

        var update = CreateTrustedUpdate();

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.Equal(targetFile, resultPath);
        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Theory]
    [InlineData("https://example.com/MinecraftServerManager-win-x64.zip")]
    [InlineData("https://github.com/Other/Repo/releases/download/v99.0.0/MinecraftServerManager-win-x64.zip")]
    [InlineData("https://github.com:8443/Colin955023/MinecraftServerManager/releases/download/v99.0.0/MinecraftServerManager-win-x64.zip")]
    [InlineData("https://user:pass@github.com/Colin955023/MinecraftServerManager/releases/download/v99.0.0/MinecraftServerManager-win-x64.zip")]
    [InlineData("https://github.com/Colin955023/MinecraftServerManager/releases/download/v98.0.0/MinecraftServerManager-win-x64.zip")]
    [InlineData("https://github.com/Colin955023/MinecraftServerManager/releases/download/v99.0.0/MinecraftServerManager-win-x64.zip?token=1")]
    [InlineData("https://github.com/Colin955023/MinecraftServerManager/releases/download/v99.0.0/MinecraftServerManager-win-x64.zip#frag")]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadUrlNotOfficialRelease_RejectsDownload(string downloadUrl)
    {
        var fakeHttp = CreateHttpPort(new string('a', 64), CreateValidPackageBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: downloadUrl,
            sha256ChecksumUrl: TrustedAssetBase + AssetName + ".sha256");

        await Assert.ThrowsAsync<InvalidDataException>(() => service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public void ApplyUpdateAndRestart_WhenFileDoesNotExist_ThrowsFileNotFoundException()
    {
        var fakeHttp = CreateHttpPort(null, null);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);

        Assert.Throws<FileNotFoundException>(() =>
            service.ApplyUpdateAndRestart(new VerifiedUpdate(Path.Combine(_testDir, "non_existent.zip"), new string('a', 64))));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenCachedFileHashMismatches_RedownloadsAndVerifies()
    {
        byte[] package = CreateValidPackageBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(package));

        string targetFile = TargetZip;
        File.WriteAllBytes(targetFile, [0x01, 0x02, 0x03]);

        var fakeHttp = CreateHttpPort(expectedSha256, package);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = CreateTrustedUpdate();

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.Equal(targetFile, resultPath);
        Assert.Equal(1, fakeHttp.DownloadCount);
        Assert.Equal(package, File.ReadAllBytes(targetFile));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadFails_DeletesTargetAndPartFile()
    {
        byte[] package = CreateValidPackageBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(package));
        string targetFile = TargetZip;
        string partFile = targetFile + ".part";

        var fakeHttp = new StubHttpPort
        {
            TextHandler = _ => expectedSha256,
            DownloadHandler = request =>
            {
                Directory.CreateDirectory(Path.GetDirectoryName(request.TargetPath)!);
                File.WriteAllBytes(request.TargetPath, [0x10]);
                File.WriteAllBytes(request.TargetPath + ".part", [0x20]);
                return Task.FromResult(new HttpResult(false, "network timeout"));
            },
        };

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = CreateTrustedUpdate();

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.False(File.Exists(targetFile));
        Assert.False(File.Exists(partFile));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadFileNameInvalid_FallsBackSafely()
    {
        byte[] package = CreateValidPackageBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(package));

        var fakeHttp = CreateHttpPort(expectedSha256, package);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "update.exe",
            sha256ChecksumUrl: TrustedAssetBase + AssetName + ".sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.Equal(Path.Combine(_testDir, "MinecraftServerManager-99.0.0.zip"), resultPath);
        Assert.True(File.Exists(resultPath));
    }

    [Fact]
    public void ResolveTargetFilePath_WhenVersionHasInvalidFileNameChars_FallsBackToDefaultName()
    {
        string resultPath = AppUpdateService.ResolveTargetFilePath(
            _testDir,
            new Uri(TrustedAssetBase + "update.exe"),
            "99.0:0");

        Assert.Equal(Path.Combine(_testDir, "MinecraftServerManager-update.zip"), resultPath);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("not-a-version")]
    [InlineData("1.0.0")]
    [InlineData("2.0.1")]
    [InlineData("99.0:0")]
    public async Task DownloadAndVerifyUpdateAsync_WhenVersionIsOlderOrInvalid_RejectsWithoutHttpCalls(string candidateVersion)
    {
        var fakeHttp = CreateHttpPort(new string('a', 64), CreateValidPackageBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = TestUpdateResults.Create(
            latestVersion: candidateVersion,
            downloadUrl: TrustedAssetBase + AssetName,
            sha256ChecksumUrl: TrustedAssetBase + AssetName + ".sha256");

        await Assert.ThrowsAsync<InvalidDataException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.RequestCount);
        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenVersionEqualsOrPreReleaseOfCurrent_RejectsWithoutHttpCalls()
    {
        var fakeHttp = CreateHttpPort(new string('a', 64), CreateValidPackageBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        string current = Core.AppInfo.Version;

        foreach (string version in new[] { current, $"v{current}", $"{current}-rc.1" })
        {
            var update = TestUpdateResults.Create(
                latestVersion: version,
                downloadUrl: TrustedAssetBase + AssetName,
                sha256ChecksumUrl: TrustedAssetBase + AssetName + ".sha256");

            await Assert.ThrowsAsync<InvalidDataException>(() =>
                service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));
        }

        Assert.Equal(0, fakeHttp.RequestCount);
        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenVersionHasVPrefixAndIsNewer_Succeeds()
    {
        byte[] package = CreateValidPackageBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(package));
        var fakeHttp = CreateHttpPort(expectedSha256, package);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>(), TimeProvider.System);
        var update = TestUpdateResults.Create(
            latestVersion: "v" + NewerVersion,
            downloadUrl: TrustedAssetBase + AssetName,
            sha256ChecksumUrl: TrustedAssetBase + AssetName + ".sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.True(File.Exists(resultPath));
        Assert.Equal(1, fakeHttp.DownloadCount);
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenValid_BacksUpReplacesAndLaunchesNewVersion()
    {
        string currentExe = CreateInstallDir(out byte[] oldExe);
        string installDir = Path.GetDirectoryName(currentExe)!;
        string packagePath = WritePackage(CreatePackageBytes(
            (ExeName, CreateValidPeBytes(0x7A)),
            ("lib.dll", [0x7A]),
            ("sub/res.pri", [0x7A]),
            ("sub/new_asset.bin", [0x7B])));
        var runner = new StubProcessRunner();

        CreateService(runner).ApplyUpdateAndRestartCore(currentExe, Verified(packagePath));

        string backupDir = Path.Combine(installDir, AppUpdateService.BackupDirectoryName);
        Assert.NotNull(runner.LastDetachedSpecification);
        Assert.Equal(currentExe, runner.LastDetachedSpecification.FileName);
        Assert.Equal(CreateValidPeBytes(0x7A), File.ReadAllBytes(currentExe));
        Assert.Equal([0x7A], File.ReadAllBytes(Path.Combine(installDir, "lib.dll")));
        Assert.Equal([0x7A], File.ReadAllBytes(Path.Combine(installDir, "sub", "res.pri")));
        Assert.Equal([0x7B], File.ReadAllBytes(Path.Combine(installDir, "sub", "new_asset.bin")));
        Assert.Equal([0x42], File.ReadAllBytes(Path.Combine(installDir, "user_keep.txt")));
        Assert.Equal(oldExe, File.ReadAllBytes(Path.Combine(backupDir, ExeName)));
        Assert.Equal([0xEE], File.ReadAllBytes(Path.Combine(backupDir, "sub", "res.pri")));
        Assert.False(File.Exists(Path.Combine(backupDir, "sub", "new_asset.bin")));
        Assert.False(Directory.Exists(Path.Combine(installDir, AppUpdateService.StagingDirectoryName)));
        Assert.False(File.Exists(packagePath));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenPreviousUpdateLeftovers_ReplacesThem()
    {
        string currentExe = CreateInstallDir(out _);
        string installDir = Path.GetDirectoryName(currentExe)!;
        string staleBackup = Path.Combine(installDir, AppUpdateService.BackupDirectoryName, "stale.dll");
        string staleStaging = Path.Combine(installDir, AppUpdateService.StagingDirectoryName, "stale.dll");
        foreach (string stale in new[] { staleBackup, staleStaging })
        {
            Directory.CreateDirectory(Path.GetDirectoryName(stale)!);
            File.WriteAllBytes(stale, [0x01]);
        }

        string packagePath = WritePackage(CreateValidPackageBytes(0x7A));

        CreateService().ApplyUpdateAndRestartCore(currentExe, Verified(packagePath));

        Assert.False(File.Exists(staleBackup));
        Assert.False(File.Exists(Path.Combine(installDir, "stale.dll")));
        Assert.True(File.Exists(Path.Combine(installDir, AppUpdateService.BackupDirectoryName, ExeName)));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenLaunchThrows_RestoresPreviousVersionAndRemovesAddedFiles()
    {
        string currentExe = CreateInstallDir(out byte[] oldExe);
        string installDir = Path.GetDirectoryName(currentExe)!;
        string packagePath = WritePackage(CreatePackageBytes(
            (ExeName, CreateValidPeBytes(0x55)),
            ("lib.dll", [0x55]),
            ("sub/res.pri", [0x55]),
            ("added.dll", [0x55])));

        var runner = new StubProcessRunner { OnStartDetached = static _ => throw new InvalidOperationException("啟動失敗") };

        Assert.Throws<InvalidOperationException>(() =>
            CreateService(runner).ApplyUpdateAndRestartCore(currentExe, Verified(packagePath)));

        AssertOldVersionIntact(installDir, oldExe);
        Assert.False(File.Exists(Path.Combine(installDir, "added.dll")));
        Assert.False(Directory.Exists(Path.Combine(installDir, AppUpdateService.BackupDirectoryName)));
        Assert.True(File.Exists(packagePath));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenTargetFileLocked_RestoresPreviousVersion()
    {
        string currentExe = CreateInstallDir(out byte[] oldExe);
        string installDir = Path.GetDirectoryName(currentExe)!;
        string packagePath = WritePackage(CreateValidPackageBytes(0x66));
        var runner = new StubProcessRunner();

        // 模擬主程式目錄內檔案無法移動（被其他程式獨占開啟）
        using (new FileStream(Path.Combine(installDir, "sub", "res.pri"), FileMode.Open, FileAccess.Read, FileShare.None))
        {
            Assert.Throws<InvalidOperationException>(() =>
                CreateService(runner).ApplyUpdateAndRestartCore(currentExe, Verified(packagePath)));
        }

        Assert.Null(runner.LastDetachedSpecification);
        AssertOldVersionIntact(installDir, oldExe);
        Assert.True(File.Exists(packagePath));
    }

    [Theory]
    [InlineData("x86")]
    [InlineData("dll")]
    [InlineData("missing")]
    public void ApplyUpdateAndRestartCore_WhenStagedExecutableInvalid_RejectsAndKeepsCurrent(string kind)
    {
        string currentExe = CreateInstallDir(out byte[] oldExe);
        string installDir = Path.GetDirectoryName(currentExe)!;
        byte[] package = kind switch
        {
            "x86" => CreatePackageBytes((ExeName, CreateMinimalPeBytes(Machine.I386, 0x10B))),
            "dll" => CreatePackageBytes((ExeName, CreateMinimalPeBytes(Machine.Amd64, 0x20B, characteristics: 0x2002))),
            _ => CreatePackageBytes(("lib.dll", [0x01])),
        };
        string packagePath = WritePackage(package);
        var runner = new StubProcessRunner();

        Assert.Throws<InvalidDataException>(() =>
            CreateService(runner).ApplyUpdateAndRestartCore(currentExe, Verified(packagePath)));

        Assert.Null(runner.LastDetachedSpecification);
        AssertOldVersionIntact(installDir, oldExe);
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenFileChangedAfterVerification_RejectsAndKeepsCurrent()
    {
        string currentExe = CreateInstallDir(out byte[] oldExe);
        string installDir = Path.GetDirectoryName(currentExe)!;
        string packagePath = WritePackage(CreateValidPackageBytes(0x10));
        var verified = Verified(packagePath);

        // 驗證後檔案遭替換為另一個結構合法的發布 ZIP
        File.WriteAllBytes(packagePath, CreateValidPackageBytes(0x42));
        var runner = new StubProcessRunner();

        Assert.Throws<InvalidDataException>(() =>
            CreateService(runner).ApplyUpdateAndRestartCore(currentExe, verified));

        Assert.Null(runner.LastDetachedSpecification);
        AssertOldVersionIntact(installDir, oldExe);
        Assert.False(Directory.Exists(Path.Combine(installDir, AppUpdateService.BackupDirectoryName)));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenCurrentExecutableMissing_ThrowsInvalidOperationException()
    {
        string packagePath = WritePackage(CreateValidPackageBytes());

        Assert.Throws<InvalidOperationException>(() =>
            CreateService().ApplyUpdateAndRestartCore(Path.Combine(_testDir, "missing", ExeName), Verified(packagePath)));
    }

    [Fact]
    public void CleanupStalePackages_RemovesOnlyOldZipAndPartFiles()
    {
        string oldZip = Path.Combine(_testDir, "old.zip");
        string oldPart = Path.Combine(_testDir, "old.zip.part");
        string oldOther = Path.Combine(_testDir, "notes.txt");
        string freshZip = Path.Combine(_testDir, "fresh.zip");
        foreach (string path in new[] { oldZip, oldPart, oldOther, freshZip })
        {
            File.WriteAllBytes(path, [0x01]);
        }

        DateTime old = DateTime.UtcNow.AddDays(-8);
        File.SetLastWriteTimeUtc(oldZip, old);
        File.SetLastWriteTimeUtc(oldPart, old);
        File.SetLastWriteTimeUtc(oldOther, old);

        CreateService().CleanupStalePackages();

        Assert.False(File.Exists(oldZip));
        Assert.False(File.Exists(oldPart));
        Assert.True(File.Exists(oldOther));
        Assert.True(File.Exists(freshZip));
    }

    [Fact]
    public void CleanupUpdateDirectories_RemovesBackupAndStagingOnly()
    {
        string currentExe = CreateInstallDir(out byte[] oldExe);
        string installDir = Path.GetDirectoryName(currentExe)!;
        foreach (string name in new[] { AppUpdateService.BackupDirectoryName, AppUpdateService.StagingDirectoryName })
        {
            Directory.CreateDirectory(Path.Combine(installDir, name, "sub"));
            File.WriteAllBytes(Path.Combine(installDir, name, "sub", "x.dll"), [0x01]);
        }

        AppUpdateService.CleanupUpdateDirectories(installDir);
        AppUpdateService.CleanupUpdateDirectories(installDir);

        Assert.False(Directory.Exists(Path.Combine(installDir, AppUpdateService.BackupDirectoryName)));
        Assert.False(Directory.Exists(Path.Combine(installDir, AppUpdateService.StagingDirectoryName)));
        Assert.Equal(oldExe, File.ReadAllBytes(currentExe));
        Assert.True(File.Exists(Path.Combine(installDir, "user_keep.txt")));
    }

    [Theory]
    [InlineData("HASH_A  MinecraftServerManager-win-x64.zip", "HASH_A")]
    [InlineData("HASH_B *MinecraftServerManager-win-x64.zip", "HASH_B")]
    [InlineData("HASH_B  Other.zip\nHASH_A  minecraftservermanager-win-x64.zip", "HASH_A")]
    [InlineData("HASH_A", "HASH_A")]
    [InlineData("  HASH_A  \r\n\r\n", "HASH_A")]
    [InlineData("HASH_B  Other.zip", null)]
    [InlineData("HASH_A\nHASH_B", null)]
    [InlineData("not-a-hash  MinecraftServerManager-win-x64.zip", null)]
    public void ParseExpectedSha256_ChecksumFile_MatchesFileName(string template, string? expected)
    {
        string hashA = new('a', 64);
        string hashB = new('B', 64);
        string text = template.Replace("HASH_A", hashA, StringComparison.Ordinal).Replace("HASH_B", hashB, StringComparison.Ordinal);
        string? expectedHash = expected?.Replace("HASH_A", hashA, StringComparison.Ordinal).Replace("HASH_B", hashB.ToLowerInvariant(), StringComparison.Ordinal);

        Assert.Equal(expectedHash, AppUpdateService.ParseExpectedSha256(text, AssetName));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenRollbackPartiallyFails_RetainsBackupDirectory()
    {
        string currentExe = CreateInstallDir(out _);
        string installDir = Path.GetDirectoryName(currentExe)!;
        string backupDir = Path.Combine(installDir, AppUpdateService.BackupDirectoryName);
        string packagePath = WritePackage(CreatePackageBytes(
            (ExeName, CreateValidPeBytes(0x55)),
            ("lib.dll", [0x55]),
            ("sub/res.pri", [0x55])));

        FileStream? lockStream = null;
        var runner = new StubProcessRunner
        {
            OnStartDetached = _ =>
            {
                lockStream = new FileStream(Path.Combine(installDir, "lib.dll"), FileMode.Open, FileAccess.ReadWrite, FileShare.None);
                throw new InvalidOperationException("模擬啟動失敗");
            }
        };
        try
        {
            Assert.Throws<InvalidOperationException>(() =>
                CreateService(runner).ApplyUpdateAndRestartCore(currentExe, Verified(packagePath)));
        }
        finally
        {
            lockStream?.Dispose();
        }

        Assert.True(Directory.Exists(backupDir));
        Assert.True(File.Exists(Path.Combine(backupDir, "lib.dll")));
    }
}
