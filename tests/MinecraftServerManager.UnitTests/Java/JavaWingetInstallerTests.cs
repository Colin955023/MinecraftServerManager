using MinecraftServerManager.Core.Errors;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Java;

namespace MinecraftServerManager.UnitTests.Java;

public sealed class JavaWingetInstallerTests
{
    [Theory]
    [InlineData(8, "Oracle.JavaRuntimeEnvironment")]
    [InlineData(11, "Microsoft.OpenJDK.11")]
    [InlineData(16, "Microsoft.OpenJDK.16")]
    [InlineData(17, "Microsoft.OpenJDK.17")]
    [InlineData(21, "Microsoft.OpenJDK.21")]
    [InlineData(25, "Microsoft.OpenJDK.25")]
    [InlineData(26, "Microsoft.OpenJDK.26")]
    [InlineData(27, "Microsoft.OpenJDK.27")]
    public void ResolvePackageId_SupportedMajor_ReturnsPackageId(int majorVersion, string expectedPackage) =>
        Assert.Equal(expectedPackage, JavaWingetPackageCatalog.ResolveInstallPackageId(majorVersion));

    [Theory]
    [InlineData(7)]
    [InlineData(0)]
    [InlineData(-1)]
    public void ResolvePackageId_UnsupportedMajor_Throws(int unsupportedMajor)
    {
        var ex = Assert.Throws<JavaInstallException>(() =>
            JavaWingetPackageCatalog.ResolveInstallPackageId(unsupportedMajor));

        Assert.Contains(unsupportedMajor.ToString(System.Globalization.CultureInfo.InvariantCulture), ex.Message);
    }

    [Fact]
    public async Task InstallAsync_WingetUnavailable_Throws()
    {
        var runner = new StubProcessRunner(shouldFailStart: true);
        var installer = new JavaWingetInstaller(runner);

        var ex = await Assert.ThrowsAsync<JavaInstallException>(() =>
            installer.InstallWithWingetAsync(21, TestContext.Current.CancellationToken));

        Assert.Contains("無法呼叫 winget 工具", ex.Message);
    }

    [Fact]
    public async Task InstallWithWingetAsync_Success_UsesExactIdAndOfficialSource()
    {
        var specs = new List<ProcessStartSpec>();
        var runner = new StubProcessRunner(spec =>
        {
            specs.Add(spec);
            return new StubManagedProcess(0);
        });
        var installer = new JavaWingetInstaller(runner);

        await installer.InstallWithWingetAsync(21, TestContext.Current.CancellationToken);

        var install = Assert.Single(specs, static s => s.Arguments.Contains("install"));
        Assert.Equal("winget", install.FileName);
        Assert.Equal(
            ["install", "--id", JavaWingetPackageCatalog.ResolveInstallPackageId(21), "--exact", "--source", "winget", "--accept-package-agreements", "--accept-source-agreements"],
            install.Arguments);
    }

    [Fact]
    public async Task InstallWithWingetAsync_Canceled_ThrowsOperationCanceledWithoutWrapping()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner());

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
            installer.InstallWithWingetAsync(21, new CancellationToken(canceled: true)));
    }

    [Theory]
    [InlineData(1602, "使用者取消安裝", "0x00000642")]
    [InlineData(unchecked((int)0x8A150010), "套件雜湊值不相符", "0x8A150010")]
    [InlineData(unchecked((int)0x8A150014), "找不到相符套件", "0x8A150014")]
    [InlineData(unchecked((int)0x8A15002B), "沒有可套用的更新", "0x8A15002B")]
    [InlineData(unchecked((int)0x8A150039), "授權條款未接受", "0x8A150039")]
    [InlineData(unchecked((int)0x8A150061), "系統已安裝此版本套件", "0x8A150061")]
    public async Task InstallWithWingetAsync_KnownErrorCodes_ThrowsMappedMessage(
        int exitCode,
        string expectedReasonSubstring,
        string expectedHexCode)
    {
        var runner = new StubProcessRunner(spec =>
            new StubManagedProcess(spec.Arguments.Contains("--version") ? 0 : exitCode));
        var installer = new JavaWingetInstaller(runner);

        var ex = await Assert.ThrowsAsync<JavaInstallException>(() =>
            installer.InstallWithWingetAsync(21, TestContext.Current.CancellationToken));

        Assert.Contains(expectedReasonSubstring, ex.Message);
        Assert.Contains(expectedHexCode, ex.Message);
    }

    [Fact]
    public async Task CheckUpdatesWithWingetAsync_WingetUnavailable_ThrowsJavaInstallException()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner(shouldFailStart: true));

        var ex = await Assert.ThrowsAsync<JavaInstallException>(() =>
            installer.CheckUpdatesWithWingetAsync(
                [new JavaRuntimeInfo(@"C:\Java\21\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.4")],
                TestContext.Current.CancellationToken));

        Assert.Contains("無法呼叫 winget 工具", ex.Message);
    }

    [Fact]
    public async Task CheckUpdatesWithWingetAsync_EmptyRuntimes_ReturnsEmpty()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner(0));

        var results = await installer.CheckUpdatesWithWingetAsync([], TestContext.Current.CancellationToken);

        Assert.Empty(results);
    }

    [Fact]
    public async Task CheckUpdatesWithWingetAsync_MixedStatesAndDeduplication_ReturnsExpectedResults()
    {
        var listSpecs = new List<ProcessStartSpec>();
        var runner = new StubProcessRunner(spec =>
        {
            if (spec.Arguments.Contains("--version"))
            {
                return new StubManagedProcess(0);
            }

            listSpecs.Add(spec);
            string id = spec.Arguments[2];
            return id switch
            {
                "Microsoft.OpenJDK.21" => new StubManagedProcess(
                    0,
                    initialOutputs:
                    [
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "名稱  識別碼  版本  可用  來源"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "------------------------------------------------------------------"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Microsoft Build of OpenJDK 21  Microsoft.OpenJDK.21  21.0.4.7  21.0.5.11  winget")
                    ]),
                "EclipseAdoptium.Temurin.17.JDK" => new StubManagedProcess(unchecked((int)0x8A150014)),
                "EclipseAdoptium.Temurin.17.JRE" => new StubManagedProcess(
                    0,
                    initialOutputs:
                    [
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Name  Id  Version  Source"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "--------------------------------------------------------------"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Eclipse Temurin JRE 17  EclipseAdoptium.Temurin.17.JRE  17.0.13.11  winget")
                    ]),
                "Amazon.Corretto.17.JDK" => new StubManagedProcess(unchecked((int)0x8A150008)),
                _ => new StubManagedProcess(unchecked((int)0x8A150014)),
            };
        });

        var installer = new JavaWingetInstaller(runner);
        var runtimes = new[]
        {
            new JavaRuntimeInfo(@"C:\Program Files\Microsoft\jdk-21\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.4"),
            new JavaRuntimeInfo(@"C:\Program Files\Eclipse\jre-17\bin\java.exe", 17, Vendor: "Eclipse Adoptium", DetailedVersion: "17.0.13"),
            new JavaRuntimeInfo(@"C:\Java\corretto-17\bin\java.exe", 17, Vendor: "Amazon Corretto", DetailedVersion: "17.0.12"),
            new JavaRuntimeInfo(@"C:\Java\graalvm-21\bin\java.exe", 21, Vendor: "GraalVM", DetailedVersion: "21.0.2"),
            // 同廠商同主版第二筆（不同版本，應視為手動安裝不重複呼叫 winget）
            new JavaRuntimeInfo(@"C:\Users\demo\.jdks\ms-21.0.1\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.1"),
        };

        var results = await installer.CheckUpdatesWithWingetAsync(runtimes, TestContext.Current.CancellationToken);

        Assert.Equal(5, results.Count);

        // 0: Microsoft 21.0.4 匹配 21.0.4.7 -> UpdateAvailable
        Assert.Equal(JavaWingetUpdateState.UpdateAvailable, results[0].State);
        Assert.Equal("Microsoft.OpenJDK.21", results[0].WingetPackageId);
        Assert.Equal("21.0.4.7", results[0].InstalledWingetVersion);
        Assert.Equal("21.0.5.11", results[0].AvailableVersion);

        // 1: Eclipse Adoptium 17 命中 .JRE -> UpToDate
        Assert.Equal(JavaWingetUpdateState.UpToDate, results[1].State);
        Assert.Equal("EclipseAdoptium.Temurin.17.JRE", results[1].WingetPackageId);
        Assert.Equal("17.0.13.11", results[1].InstalledWingetVersion);
        Assert.Null(results[1].AvailableVersion);

        // 2: Amazon Corretto 17 查詢回傳 0x8A150008 -> CheckFailed
        Assert.Equal(JavaWingetUpdateState.CheckFailed, results[2].State);
        Assert.Contains("下載套件失敗", results[2].ErrorMessage);

        // 3: GraalVM 不在目錄中 -> NotManagedByWinget
        Assert.Equal(JavaWingetUpdateState.NotManagedByWinget, results[3].State);

        // 4: 第二筆 Microsoft 21.0.1 版本前綴不匹配 21.0.4.7 -> NotManagedByWinget
        Assert.Equal(JavaWingetUpdateState.NotManagedByWinget, results[4].State);
        Assert.Null(results[4].WingetPackageId);

        // Microsoft.OpenJDK.21 只查詢一次且帶入非互動背景執行參數
        Assert.Single(listSpecs, static s => s.Arguments[2] == "Microsoft.OpenJDK.21");
        Assert.All(listSpecs, static s =>
        {
            Assert.True(s.CreateNoWindow);
            Assert.False(s.UseShellExecute);
            Assert.Contains("--disable-interactivity", s.Arguments);
            Assert.Contains("--accept-source-agreements", s.Arguments);
            Assert.Contains("--exact", s.Arguments);
        });
    }

    [Fact]
    public async Task CheckUpdatesWithWingetAsync_DuplicateInstallations_PrefersDetailedVersionPrefixMatch()
    {
        var runner = new StubProcessRunner(spec =>
        {
            if (spec.Arguments.Contains("--version"))
            {
                return new StubManagedProcess(0);
            }

            string id = spec.Arguments[2];
            if (id == "Microsoft.OpenJDK.21")
            {
                return new StubManagedProcess(
                    0,
                    initialOutputs:
                    [
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Name  Id  Version  Available  Source"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "------------------------------------------------------------------"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Microsoft Build of OpenJDK 21  Microsoft.OpenJDK.21  21.0.5.11  21.0.6.7  winget")
                    ]);
            }

            if (id == "Oracle.JavaRuntimeEnvironment")
            {
                return new StubManagedProcess(
                    0,
                    initialOutputs:
                    [
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Name  Id  Version  Source"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "--------------------------------------------------------------"),
                        new ProcessOutput(ProcessOutputKind.StandardOutput, "Java 8 Update 351  Oracle.JavaRuntimeEnvironment  8.0.3510.10  winget")
                    ]);
            }

            return new StubManagedProcess(unchecked((int)0x8A150014));
        });

        var installer = new JavaWingetInstaller(runner);
        var runtimes = new[]
        {
            // 手動安裝較舊版排在前面
            new JavaRuntimeInfo(@"C:\Users\demo\.jdks\jdk-21.0.4\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.4"),
            // winget 安裝版排在後面
            new JavaRuntimeInfo(@"C:\Program Files\Microsoft\jdk-21.0.5\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.5"),
            // Java 8 Oracle 手動舊版排在前面
            new JavaRuntimeInfo(@"C:\Java\jre1.8.0_202\bin\java.exe", 8, Vendor: "Oracle", DetailedVersion: "1.8.0_202"),
            // Java 8 Oracle winget 版排在後面
            new JavaRuntimeInfo(@"C:\Program Files\Java\jre1.8.0_351\bin\java.exe", 8, Vendor: "Oracle", DetailedVersion: "1.8.0_351"),
        };

        var results = await installer.CheckUpdatesWithWingetAsync(runtimes, TestContext.Current.CancellationToken);

        Assert.Equal(JavaWingetUpdateState.NotManagedByWinget, results[0].State);
        Assert.Equal(JavaWingetUpdateState.UpdateAvailable, results[1].State);
        Assert.Equal("Microsoft.OpenJDK.21", results[1].WingetPackageId);

        Assert.Equal(JavaWingetUpdateState.NotManagedByWinget, results[2].State);
        Assert.Equal(JavaWingetUpdateState.UpToDate, results[3].State);
        Assert.Equal("Oracle.JavaRuntimeEnvironment", results[3].WingetPackageId);
    }

    [Fact]
    public async Task CheckUpdatesWithWingetAsync_InternalQueryTimeout_MarksItemAsCheckFailed()
    {
        var runner = new TimeoutInjectingProcessRunner();
        var installer = new JavaWingetInstaller(runner);

        var results = await installer.CheckUpdatesWithWingetAsync(
            [new JavaRuntimeInfo(@"C:\Java\21\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.4")],
            TestContext.Current.CancellationToken);

        var item = Assert.Single(results);
        Assert.Equal(JavaWingetUpdateState.CheckFailed, item.State);
        Assert.Contains("逾時", item.ErrorMessage);
    }

    [Fact]
    public async Task CheckUpdatesWithWingetAsync_Canceled_ThrowsOperationCanceledException()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner());

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
            installer.CheckUpdatesWithWingetAsync(
                [new JavaRuntimeInfo(@"C:\Java\21\bin\java.exe", 21, Vendor: "Microsoft", DetailedVersion: "21.0.4")],
                new CancellationToken(canceled: true)));
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("-Microsoft.OpenJDK.21")]
    [InlineData("Microsoft..OpenJDK.21")]
    [InlineData("Microsoft.OpenJDK.21;whoami")]
    public async Task UpgradeWithWingetAsync_InvalidPackageId_ThrowsWithoutStartingWinget(string invalidPackageId)
    {
        var runner = new StubProcessRunner(0);
        var installer = new JavaWingetInstaller(runner);

        await Assert.ThrowsAsync<JavaInstallException>(() =>
            installer.UpgradeWithWingetAsync(invalidPackageId, TestContext.Current.CancellationToken));

        Assert.Null(runner.LastSpecification);
    }

    [Fact]
    public async Task UpgradeWithWingetAsync_NullPackageId_ThrowsArgumentNullException()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner(0));

        await Assert.ThrowsAsync<ArgumentNullException>(() =>
            installer.UpgradeWithWingetAsync(null!, TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task UpgradeWithWingetAsync_WingetUnavailable_ThrowsJavaInstallException()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner(shouldFailStart: true));

        var ex = await Assert.ThrowsAsync<JavaInstallException>(() =>
            installer.UpgradeWithWingetAsync("Microsoft.OpenJDK.21", TestContext.Current.CancellationToken));

        Assert.Contains("無法呼叫 winget 工具", ex.Message);
    }

    [Fact]
    public async Task UpgradeWithWingetAsync_Success_UsesInteractiveUpgradeArguments()
    {
        var specs = new List<ProcessStartSpec>();
        var runner = new StubProcessRunner(spec =>
        {
            specs.Add(spec);
            return new StubManagedProcess(0);
        });
        var installer = new JavaWingetInstaller(runner);

        var result = await installer.UpgradeWithWingetAsync("Microsoft.OpenJDK.21", TestContext.Current.CancellationToken);

        Assert.Equal(0, result.ExitCode);
        var upgrade = Assert.Single(specs, static s => s.Arguments.Contains("upgrade"));
        Assert.Equal("winget", upgrade.FileName);
        Assert.False(upgrade.CreateNoWindow);
        Assert.True(upgrade.UseShellExecute);
        Assert.Equal(
            ["upgrade", "--id", "Microsoft.OpenJDK.21", "--exact", "--source", "winget", "--accept-package-agreements", "--accept-source-agreements"],
            upgrade.Arguments);
    }

    [Fact]
    public async Task UpgradeWithWingetAsync_NoUpdateApplicableExitCode_TreatsAsSuccess()
    {
        int noUpdateCode = unchecked((int)0x8A15002B);
        var runner = new StubProcessRunner(spec =>
            new StubManagedProcess(spec.Arguments.Contains("--version") ? 0 : noUpdateCode));
        var installer = new JavaWingetInstaller(runner);

        var result = await installer.UpgradeWithWingetAsync("Microsoft.OpenJDK.21", TestContext.Current.CancellationToken);

        Assert.Equal(noUpdateCode, result.ExitCode);
    }

    [Fact]
    public async Task UpgradeWithWingetAsync_FailureExitCode_ThrowsJavaInstallException()
    {
        int hashMismatchCode = unchecked((int)0x8A150010);
        var runner = new StubProcessRunner(spec =>
            new StubManagedProcess(spec.Arguments.Contains("--version") ? 0 : hashMismatchCode));
        var installer = new JavaWingetInstaller(runner);

        var ex = await Assert.ThrowsAsync<JavaInstallException>(() =>
            installer.UpgradeWithWingetAsync("Microsoft.OpenJDK.21", TestContext.Current.CancellationToken));

        Assert.Contains("套件雜湊值不相符", ex.Message);
        Assert.Contains("0x8A150010", ex.Message);
    }

    [Fact]
    public async Task UpgradeWithWingetAsync_Canceled_ThrowsOperationCanceledException()
    {
        var installer = new JavaWingetInstaller(new StubProcessRunner());

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
            installer.UpgradeWithWingetAsync("Microsoft.OpenJDK.21", new CancellationToken(canceled: true)));
    }

    private sealed class TimeoutInjectingProcessRunner : IProcessRunner
    {
        public Task<IManagedProcess> StartAsync(
            ProcessStartSpec specification,
            Action<ProcessOutput>? outputLineObserved = null,
            CancellationToken cancellationToken = default)
        {
            if (specification.Arguments.Contains("--version"))
            {
                return Task.FromResult<IManagedProcess>(new StubManagedProcess(0));
            }

            return Task.FromResult<IManagedProcess>(new TimeoutManagedProcess());
        }

        public void StartDetached(ProcessStartSpec specification) => _ = specification;
    }

    private sealed class TimeoutManagedProcess : IManagedProcess
    {
        public int Pid => 9999;
        public bool HasExited => false;
        public int? ExitCode => null;
        public event Action<ProcessOutput>? OutputLineObserved { add { } remove { } }
        public event Action<ProcessOutput>? OutputReceived { add { } remove { } }
        public long DroppedOutputLines => 0;

        public Task WriteLineAsync(string line, CancellationToken cancellationToken = default) => Task.CompletedTask;
        public Task<ProcessExitResult> WaitForExitAsync(CancellationToken cancellationToken = default) =>
            Task.FromException<ProcessExitResult>(new OperationCanceledException("查詢逾時"));
        public Task<ProcessExitResult> StopAsync(TimeSpan gracefulTimeout, CancellationToken cancellationToken = default) =>
            Task.FromResult(new ProcessExitResult(-1, true));
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
        public long? GetWorkingSet64() => null;
    }
}
