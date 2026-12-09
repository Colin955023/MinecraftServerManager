using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class JavaResolutionHelperTests
{
    [Fact]
    public async Task GetRequiredMajorWithCacheFallbackAsync_OnlineSucceeds_ReturnsOnlineValue()
    {
        var service = new FakeJavaRequirementService(onlineResult: 21, cachedResult: 17);

        int? major = await JavaResolutionHelper.GetRequiredMajorWithCacheFallbackAsync(service, "1.21.4", TestContext.Current.CancellationToken);

        Assert.Equal(21, major);
    }

    [Fact]
    public async Task GetRequiredMajorWithCacheFallbackAsync_OnlineFails_FallsBackToCache()
    {
        var service = new FakeJavaRequirementService(onlineException: new HttpRequestException("offline"), cachedResult: 17);

        int? major = await JavaResolutionHelper.GetRequiredMajorWithCacheFallbackAsync(service, "1.20.4", TestContext.Current.CancellationToken);

        Assert.Equal(17, major);
    }

    [Fact]
    public async Task GetRequiredMajorWithCacheFallbackAsync_NonPositiveResult_ReturnsNull()
    {
        var service = new FakeJavaRequirementService(onlineResult: 0, cachedResult: null);

        int? major = await JavaResolutionHelper.GetRequiredMajorWithCacheFallbackAsync(service, "1.20.4", TestContext.Current.CancellationToken);

        Assert.Null(major);
    }

    [Fact]
    public async Task FindMatchingJavaAsync_ExactMajorMatch_ReturnsRuntime()
    {
        var expected = new JavaRuntimeInfo(@"C:\Java\21\bin\java.exe", 21);
        var detector = new FakeJavaDetector([expected], bestMatch: expected);

        var matched = await JavaResolutionHelper.FindMatchingJavaAsync(detector, 21, TestContext.Current.CancellationToken);

        Assert.Equal(expected, matched);
    }

    [Fact]
    public async Task FindMatchingJavaAsync_MajorMismatchOrException_ReturnsNull()
    {
        var mismatchDetector = new FakeJavaDetector([], bestMatch: new JavaRuntimeInfo(@"C:\Java\17\bin\java.exe", 17));
        Assert.Null(await JavaResolutionHelper.FindMatchingJavaAsync(mismatchDetector, 21, TestContext.Current.CancellationToken));

        var throwingDetector = new FakeJavaDetector([], detectException: new InvalidOperationException("boom"));
        Assert.Null(await JavaResolutionHelper.FindMatchingJavaAsync(throwingDetector, 21, TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task FormatInstalledJavaVersionsAsync_DeduplicatesAndOrdersVersions()
    {
        var detector = new FakeJavaDetector([
            new(@"C:\Java\21b\bin\java.exe", 21),
            new(@"C:\Java\8\bin\java.exe", 8),
            new(@"C:\Java\21a\bin\java.exe", 21),
            new(@"C:\Java\17\bin\java.exe", 17),
        ]);

        string formatted = await JavaResolutionHelper.FormatInstalledJavaVersionsAsync(detector, TestContext.Current.CancellationToken);

        Assert.Equal("Java 8、Java 17、Java 21", formatted);
    }

    [Fact]
    public async Task FormatInstalledJavaVersionsAsync_EmptyOrException_ReturnsNoneText()
    {
        var emptyDetector = new FakeJavaDetector([]);
        Assert.Equal("無", await JavaResolutionHelper.FormatInstalledJavaVersionsAsync(emptyDetector, TestContext.Current.CancellationToken));

        var throwingDetector = new FakeJavaDetector([], detectException: new IOException("failed"));
        Assert.Equal("無", await JavaResolutionHelper.FormatInstalledJavaVersionsAsync(throwingDetector, TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task FindByExecutablePathAsync_TrimsAndMatchesCaseInsensitively()
    {
        var j21 = new JavaRuntimeInfo(@"C:\Java\JDK-21\bin\java.exe", 21);
        var detector = new FakeJavaDetector([j21]);

        Assert.Null(await JavaResolutionHelper.FindByExecutablePathAsync(detector, "   ", TestContext.Current.CancellationToken));
        Assert.Equal(j21, await JavaResolutionHelper.FindByExecutablePathAsync(detector, @"  c:\java\jdk-21\bin\java.exe  ", TestContext.Current.CancellationToken));
        Assert.Null(await JavaResolutionHelper.FindByExecutablePathAsync(detector, @"C:\Java\JDK-17\bin\java.exe", TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task FindRuntimeByPathAsync_CacheMiss_RefreshesAndFindsMatch()
    {
        var j21 = new JavaRuntimeInfo(@"C:\Java\JDK-21\bin\java.exe", 21);
        var detector = new RefreshableJavaDetector(cached: [], refreshed: [j21]);

        var found = await JavaResolutionHelper.FindRuntimeByPathAsync(detector, @" c:\java\jdk-21\bin\java.exe ", TestContext.Current.CancellationToken);

        Assert.Equal(j21, found);
        Assert.Equal(2, detector.DetectCalls);
    }

    private sealed class FakeJavaRequirementService(
        int onlineResult = 0,
        int? cachedResult = null,
        Exception? onlineException = null) : IMinecraftJavaRequirementService
    {
        public Task<int> GetRequiredJavaMajorAsync(string minecraftVersion, CancellationToken cancellationToken = default) =>
            onlineException is not null
                ? Task.FromException<int>(onlineException)
                : Task.FromResult(onlineResult);

        public int? GetCachedJavaMajor(string minecraftVersion) => cachedResult;

        public Task<IReadOnlyDictionary<string, int>> PreloadAllJavaRequirementsAsync(bool force = false, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyDictionary<string, int>>(new Dictionary<string, int>());

        public IReadOnlyList<int> GetCachedAvailableJavaMajors() => [];

        public void ReloadCache() { }
    }

    private sealed class FakeJavaDetector(
        IReadOnlyList<JavaRuntimeInfo> detected,
        JavaRuntimeInfo? bestMatch = null,
        Exception? detectException = null) : IJavaRuntimeDetector
    {
        public Task<IReadOnlyList<JavaRuntimeInfo>> DetectAsync(bool forceRefresh = false, CancellationToken cancellationToken = default) =>
            detectException is not null
                ? Task.FromException<IReadOnlyList<JavaRuntimeInfo>>(detectException)
                : Task.FromResult(detected);

        public Task<JavaRuntimeInfo?> FindBestMatchAsync(int targetMajor, CancellationToken cancellationToken = default) =>
            detectException is not null
                ? Task.FromException<JavaRuntimeInfo?>(detectException)
                : Task.FromResult(bestMatch);
    }

    private sealed class RefreshableJavaDetector(
        IReadOnlyList<JavaRuntimeInfo> cached,
        IReadOnlyList<JavaRuntimeInfo> refreshed) : IJavaRuntimeDetector
    {
        public int DetectCalls { get; private set; }

        public Task<IReadOnlyList<JavaRuntimeInfo>> DetectAsync(bool forceRefresh = false, CancellationToken cancellationToken = default)
        {
            DetectCalls++;
            return Task.FromResult(forceRefresh ? refreshed : cached);
        }

        public Task<JavaRuntimeInfo?> FindBestMatchAsync(int targetMajor, CancellationToken cancellationToken = default) =>
            Task.FromResult<JavaRuntimeInfo?>(null);
    }
}
