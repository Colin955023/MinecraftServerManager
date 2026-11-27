using System.Buffers.Binary;
using System.Reflection.PortableExecutable;
using System.Security.Cryptography;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Services;

namespace MinecraftServerManager.UnitTests.Services;

public sealed class AppUpdateServiceTests : IDisposable
{
    private const string NewerVersion = "99.0.0";
    private const string TrustedAssetBase = Core.AppInfo.RepositoryUrl + "/releases/download/v" + NewerVersion + "/";

    private readonly TempDirectory _testDirTemp = new("msm_update_test_");
    private readonly string _testDir;

    public AppUpdateServiceTests()
    {
        _testDir = _testDirTemp.FullName;
    }

    public void Dispose() => _testDirTemp.Dispose();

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

    private static byte[] CreateValidPeBytes(int length = 256) =>
        CreateMinimalPeBytes(Machine.Amd64, 0x20B, characteristics: 0x0002, minLength: Math.Max(length, 512));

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
    [InlineData("relative/MinecraftServerManager.exe")]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadUrlEmptyOrRelative_ThrowsInvalidOperationException(string? downloadUrl)
    {
        var fakeHttp = CreateHttpPort(null, null);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());

        var update = TestUpdateResults.Create(latestVersion: NewerVersion, downloadUrl: downloadUrl, sha256ChecksumUrl: null);

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumMatchesAndPeHeaderValid_Succeeds()
    {
        byte[] validPe = CreateValidPeBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(validPe));

        var fakeHttp = CreateHttpPort($"{expectedSha256}  MinecraftServerManager-99.0.0.exe\n", validPe);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());

        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.True(File.Exists(resultPath));
        Assert.True(fakeHttp.DownloadCount > 0);
    }

    [Theory]
    [InlineData(null, null)]
    [InlineData(TrustedAssetBase + "update.exe.sha256", "not-a-hash")]
    [InlineData("https://example.com/update.exe.sha256", null)]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumIsMissingOrInvalid_RejectsDownload(
        string? checksumUrl,
        string? checksumResponse)
    {
        var fakeHttp = CreateHttpPort(checksumResponse, CreateValidPeBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: checksumUrl);

        await Assert.ThrowsAsync<InvalidDataException>(() => service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.DownloadCount);
        Assert.False(File.Exists(Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe")));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumRequestFails_RejectsDownload()
    {
        var fakeHttp = CreateHttpPort(null, CreateValidPeBytes(), new IOException("checksum unavailable"));
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        await Assert.ThrowsAsync<IOException>(() => service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenChecksumMismatch_DeletesFileAndThrows()
    {
        byte[] validPe = CreateValidPeBytes();
        string fakeSha256 = new('a', 64);

        var fakeHttp = CreateHttpPort(fakeSha256, validPe);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());

        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        string targetFile = Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe");
        Assert.False(File.Exists(targetFile));
    }

    [Theory]
    [InlineData("not_pe")]
    [InlineData("dos_only")]
    public async Task DownloadAndVerifyUpdateAsync_WhenPeHeaderInvalid_DeletesFileAndThrows(string kind)
    {
        byte[] invalidPe = kind switch
        {
            "dos_only" => [0x4D, 0x5A, .. new byte[254]],
            _ => new byte[128],
        };
        string sha256 = Convert.ToHexStringLower(SHA256.HashData(invalidPe));

        var fakeHttp = CreateHttpPort(sha256, invalidPe);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());

        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        await Assert.ThrowsAsync<InvalidDataException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        string targetFile = Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe");
        Assert.False(File.Exists(targetFile));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenCachedFileMatches_ReusesWithoutDownloading()
    {
        byte[] validPe = CreateValidPeBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(validPe));

        string targetFile = Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe");
        File.WriteAllBytes(targetFile, validPe);

        var fakeHttp = CreateHttpPort(expectedSha256, validPe);

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());

        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.Equal(targetFile, resultPath);
        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Theory]
    [InlineData("https://example.com/MinecraftServerManager-99.0.0.exe")]
    [InlineData("https://github.com/Other/Repo/releases/download/v99.0.0/MinecraftServerManager-99.0.0.exe")]
    [InlineData("https://github.com:8443/Colin955023/MinecraftServerManager/releases/download/v99.0.0/MinecraftServerManager-99.0.0.exe")]
    [InlineData("https://user:pass@github.com/Colin955023/MinecraftServerManager/releases/download/v99.0.0/MinecraftServerManager-99.0.0.exe")]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadUrlNotOfficialRelease_RejectsDownload(string downloadUrl)
    {
        var fakeHttp = CreateHttpPort(new string('a', 64), CreateValidPeBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: downloadUrl,
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        await Assert.ThrowsAsync<InvalidDataException>(() => service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public void ApplyUpdateAndRestart_WhenFileDoesNotExist_ThrowsFileNotFoundException()
    {
        var fakeHttp = CreateHttpPort(null, null);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());

        Assert.Throws<FileNotFoundException>(() =>
            service.ApplyUpdateAndRestart(new VerifiedUpdate(Path.Combine(_testDir, "non_existent.exe"), new string('a', 64)), static launch => launch()));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenCachedFileHashMismatches_RedownloadsAndVerifies()
    {
        byte[] validPe = CreateValidPeBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(validPe));

        string targetFile = Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe");
        File.WriteAllBytes(targetFile, [0x01, 0x02, 0x03]);

        var fakeHttp = CreateHttpPort(expectedSha256, validPe);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.Equal(targetFile, resultPath);
        Assert.Equal(1, fakeHttp.DownloadCount);
        Assert.Equal(validPe, File.ReadAllBytes(targetFile));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadFails_DeletesTargetAndPartFile()
    {
        byte[] validPe = CreateValidPeBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(validPe));
        string targetFile = Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe");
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

        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.False(File.Exists(targetFile));
        Assert.False(File.Exists(partFile));
    }

    [Theory]
    [InlineData(Machine.I386, 0x10B, 0x0002)]
    [InlineData(Machine.Amd64, 0x20B, 0x2002)]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadedPeIsX86OrDll_DeletesArtifactsAndThrows(
        Machine machine,
        ushort optionalMagic,
        ushort characteristics)
    {
        byte[] rejectedPe = CreateMinimalPeBytes(machine, optionalMagic, characteristics);
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(rejectedPe));

        var fakeHttp = CreateHttpPort(expectedSha256, rejectedPe);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        await Assert.ThrowsAsync<InvalidDataException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        string targetFile = Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe");
        Assert.False(File.Exists(targetFile));
        Assert.False(File.Exists(targetFile + ".part"));
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenDownloadFileNameInvalid_FallsBackSafely()
    {
        byte[] validPe = CreateValidPeBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(validPe));

        var fakeHttp = CreateHttpPort(expectedSha256, validPe);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: NewerVersion,
            downloadUrl: TrustedAssetBase + "update.zip",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.Equal(Path.Combine(_testDir, "MinecraftServerManager-99.0.0.exe"), resultPath);
        Assert.True(File.Exists(resultPath));
    }

    [Fact]
    public void ResolveTargetFilePath_WhenVersionHasInvalidFileNameChars_FallsBackToDefaultName()
    {
        string resultPath = AppUpdateService.ResolveTargetFilePath(
            _testDir,
            new Uri(TrustedAssetBase + "update.zip"),
            "99.0:0");

        Assert.Equal(Path.Combine(_testDir, "MinecraftServerManager-update.exe"), resultPath);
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
        var fakeHttp = CreateHttpPort(new string('a', 64), CreateValidPeBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: candidateVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager.exe.sha256");

        await Assert.ThrowsAsync<InvalidDataException>(() =>
            service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(0, fakeHttp.RequestCount);
        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenVersionEqualsOrPreReleaseOfCurrent_RejectsWithoutHttpCalls()
    {
        var fakeHttp = CreateHttpPort(new string('a', 64), CreateValidPeBytes());
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        string current = Core.AppInfo.Version;

        foreach (string version in new[] { current, $"v{current}", $"{current}-rc.1" })
        {
            var update = TestUpdateResults.Create(
                latestVersion: version,
                downloadUrl: TrustedAssetBase + "MinecraftServerManager.exe",
                sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager.exe.sha256");

            await Assert.ThrowsAsync<InvalidDataException>(() =>
                service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken));
        }

        Assert.Equal(0, fakeHttp.RequestCount);
        Assert.Equal(0, fakeHttp.DownloadCount);
    }

    [Fact]
    public async Task DownloadAndVerifyUpdateAsync_WhenVersionHasVPrefixAndIsNewer_Succeeds()
    {
        byte[] validPe = CreateValidPeBytes();
        string expectedSha256 = Convert.ToHexStringLower(SHA256.HashData(validPe));
        var fakeHttp = CreateHttpPort(expectedSha256, validPe);
        var service = new AppUpdateService(fakeHttp, _testDir, NoOp.Create<IProcessRunner>());
        var update = TestUpdateResults.Create(
            latestVersion: "v" + NewerVersion,
            downloadUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe",
            sha256ChecksumUrl: TrustedAssetBase + "MinecraftServerManager-99.0.0.exe.sha256");

        string resultPath = (await service.DownloadAndVerifyUpdateAsync(update, cancellationToken: TestContext.Current.CancellationToken)).FilePath;

        Assert.True(File.Exists(resultPath));
        Assert.Equal(1, fakeHttp.DownloadCount);
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenInstallerNotX64Executable_ThrowsInvalidDataException()
    {
        string currentExe = Path.Combine(_testDir, "current.exe");
        string installerExe = Path.Combine(_testDir, "bad_installer.exe");
        File.WriteAllBytes(currentExe, CreateValidPeBytes());
        File.WriteAllBytes(installerExe, CreateMinimalPeBytes(Machine.I386, 0x10B));

        var service = new AppUpdateService(CreateHttpPort(null, null), _testDir, NoOp.Create<IProcessRunner>());

        Assert.Throws<InvalidDataException>(() =>
            service.ApplyUpdateAndRestartCore(currentExe, Verified(installerExe), static launch => launch()));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenValid_SwapsExecutableAndCleansStagedFiles()
    {
        byte[] oldExeBytes = CreateValidPeBytes(512);
        byte[] newExeBytes = CreateValidPeBytes(640);
        newExeBytes[^1] = 0x7A;

        string currentExe = Path.Combine(_testDir, "app.exe");
        string installerExe = Path.Combine(_testDir, "installer.exe");
        File.WriteAllBytes(currentExe, oldExeBytes);
        File.WriteAllBytes(installerExe, newExeBytes);

        bool launched = false;
        var service = new AppUpdateService(CreateHttpPort(null, null), _testDir, NoOp.Create<IProcessRunner>());

        service.ApplyUpdateAndRestartCore(currentExe, Verified(installerExe), launch =>
        {
            launched = true;
            launch();
        });

        Assert.True(launched);
        Assert.Equal(newExeBytes, File.ReadAllBytes(currentExe));
        Assert.Equal(oldExeBytes, File.ReadAllBytes(currentExe + ".old"));
        Assert.False(File.Exists(currentExe + ".new"));
        Assert.False(File.Exists(installerExe));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenLaunchThrows_RestoresPreviousExecutableAndCleansNew()
    {
        byte[] oldExeBytes = CreateValidPeBytes(512);
        byte[] newExeBytes = CreateValidPeBytes(640);
        newExeBytes[^1] = 0x55;

        string currentExe = Path.Combine(_testDir, "app.exe");
        string installerExe = Path.Combine(_testDir, "installer.exe");
        File.WriteAllBytes(currentExe, oldExeBytes);
        File.WriteAllBytes(installerExe, newExeBytes);

        var service = new AppUpdateService(CreateHttpPort(null, null), _testDir, NoOp.Create<IProcessRunner>());

        Assert.Throws<InvalidOperationException>(() =>
            service.ApplyUpdateAndRestartCore(currentExe, Verified(installerExe), static _ => throw new InvalidOperationException("啟動失敗")));

        Assert.Equal(oldExeBytes, File.ReadAllBytes(currentExe));
        Assert.False(File.Exists(currentExe + ".old"));
        Assert.False(File.Exists(currentExe + ".new"));
        Assert.True(File.Exists(installerExe));
    }

    [Fact]
    public void ApplyUpdateAndRestartCore_WhenFileChangedAfterVerification_RejectsAndKeepsCurrent()
    {
        byte[] oldExeBytes = CreateValidPeBytes(512);
        string currentExe = Path.Combine(_testDir, "app.exe");
        string installerExe = Path.Combine(_testDir, "installer.exe");
        File.WriteAllBytes(currentExe, oldExeBytes);
        File.WriteAllBytes(installerExe, CreateValidPeBytes(640));
        var verified = Verified(installerExe);

        // 驗證後檔案遭替換為另一個結構合法的執行檔
        byte[] tampered = CreateValidPeBytes(640);
        tampered[^1] = 0x42;
        File.WriteAllBytes(installerExe, tampered);

        bool launched = false;
        var service = new AppUpdateService(CreateHttpPort(null, null), _testDir, NoOp.Create<IProcessRunner>());

        Assert.Throws<InvalidDataException>(() =>
            service.ApplyUpdateAndRestartCore(currentExe, verified, _ => launched = true));

        Assert.False(launched);
        Assert.Equal(oldExeBytes, File.ReadAllBytes(currentExe));
        Assert.False(File.Exists(currentExe + ".old"));
        Assert.False(File.Exists(currentExe + ".new"));
    }

    [Theory]
    [InlineData("HASH_A  MinecraftServerManager.exe", "HASH_A")]
    [InlineData("HASH_B *MinecraftServerManager.exe", "HASH_B")]
    [InlineData("HASH_B  Other.exe\nHASH_A  minecraftservermanager.exe", "HASH_A")]
    [InlineData("HASH_A", "HASH_A")]
    [InlineData("  HASH_A  \r\n\r\n", "HASH_A")]
    [InlineData("HASH_B  Other.exe", null)]
    [InlineData("HASH_A\nHASH_B", null)]
    [InlineData("not-a-hash  MinecraftServerManager.exe", null)]
    public void ParseExpectedSha256_ChecksumFile_MatchesFileName(string template, string? expected)
    {
        string hashA = new('a', 64);
        string hashB = new('B', 64);
        string text = template.Replace("HASH_A", hashA, StringComparison.Ordinal).Replace("HASH_B", hashB, StringComparison.Ordinal);
        string? expectedHash = expected?.Replace("HASH_A", hashA, StringComparison.Ordinal).Replace("HASH_B", hashB.ToLowerInvariant(), StringComparison.Ordinal);

        Assert.Equal(expectedHash, AppUpdateService.ParseExpectedSha256(text, "MinecraftServerManager.exe"));
    }
}
