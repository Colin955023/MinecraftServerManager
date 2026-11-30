using System.IO.Compression;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerScanAndImportTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-scan-import-");
    private readonly ServerManager _manager;

    public ServerScanAndImportTests() => _manager = TestServerManagers.Create(_temp.FullName);

    public void Dispose() => _temp.Dispose();

    private static string CreateServerFolder(string parent, string name)
    {
        string dir = Path.Combine(parent, name);
        Directory.CreateDirectory(dir);
        File.WriteAllText(Path.Combine(dir, "server.jar"), "jar");
        File.WriteAllText(Path.Combine(dir, "eula.txt"), "eula=true\n");
        File.WriteAllText(Path.Combine(dir, "server.properties"), "server-port=25565\n");
        File.WriteAllText(Path.Combine(dir, "version.json"), "{\"id\":\"1.20.4\"}");
        return dir;
    }

    [Fact]
    public async Task ScanAndImport_UnknownMinecraftVersion_SkipsOrRejects()
    {
        string source = CreateServerFolder(Path.Combine(_temp.FullName, "src"), "noversion");
        File.Delete(Path.Combine(source, "version.json"));

        var result = await _manager.ImportServerAsync(source, "NoVersion", cancellationToken: TestContext.Current.CancellationToken);
        Assert.False(result.Completed);
        Assert.Contains("無法辨識", result.Message, StringComparison.Ordinal);
        Assert.Null(await _manager.GetServerAsync("NoVersion", TestContext.Current.CancellationToken));

        File.Delete(Path.Combine(CreateServerFolder(_temp.FullName, "Unversioned"), "version.json"));
        var report = await _manager.ScanAndRegisterAsync(TestContext.Current.CancellationToken);
        Assert.Equal(0, report.NewlyAdded);
        Assert.Null(await _manager.GetServerAsync("Unversioned", TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task ScanAndRegister_MixedCandidates_AddsOnlyNew()
    {
        CreateServerFolder(_temp.FullName, "Fresh");
        Directory.CreateDirectory(Path.Combine(_temp.FullName, "EmptyFolder"));
        CreateServerFolder(_temp.FullName, ".hidden-server");
        CreateServerFolder(_temp.FullName, "con");

        var report = await _manager.ScanAndRegisterAsync(TestContext.Current.CancellationToken);

        Assert.Equal(1, report.NewlyAdded);
        Assert.Equal(2, report.Skipped);
        Assert.Equal(0, report.AlreadyManaged);
        var registered = Assert.Single(await _manager.GetAllServersAsync(TestContext.Current.CancellationToken));
        Assert.Equal("Fresh", registered.Name.Value);
        Assert.Equal(Path.Combine(_temp.FullName, "Fresh"), registered.Path);
    }

    [Fact]
    public async Task ScanAndRegister_SecondRun_AddsNothing()
    {
        CreateServerFolder(_temp.FullName, "Fresh");
        await _manager.ScanAndRegisterAsync(TestContext.Current.CancellationToken);

        var report = await _manager.ScanAndRegisterAsync(TestContext.Current.CancellationToken);

        Assert.Equal(new ServerScanReport(AlreadyManaged: 1, NewlyAdded: 0, Skipped: 0), report);
    }

    [Fact]
    public async Task Import_FromZipWithSingleWrapperFolder_FlattensAndRegisters()
    {
        string staging = Path.Combine(_temp.FullName, "zip-src");
        CreateServerFolder(staging, "wrapper");
        string zipPath = Path.Combine(_temp.FullName, "server.zip");
        ZipFile.CreateFromDirectory(staging, zipPath);

        var result = await _manager.ImportServerAsync(
            zipPath,
            "FromZip",
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed);
        Assert.True(File.Exists(Path.Combine(_temp.FullName, "FromZip", "server.jar")));
        Assert.False(Directory.Exists(Path.Combine(_temp.FullName, "FromZip", "wrapper")));
        Assert.NotNull(await _manager.GetServerAsync("FromZip", TestContext.Current.CancellationToken));
        Assert.True(File.Exists(zipPath));
    }

    [Fact]
    public async Task Import_NoServerCore_RejectsWithoutTarget()
    {
        string source = Path.Combine(_temp.FullName, "not-a-server");
        Directory.CreateDirectory(source);
        File.WriteAllText(Path.Combine(source, "readme.txt"), "x");

        var result = await _manager.ImportServerAsync(source, "Broken", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.False(Directory.Exists(Path.Combine(_temp.FullName, "Broken")));
        Assert.Null(await _manager.GetServerAsync("Broken", TestContext.Current.CancellationToken));
        Assert.Empty(Directory.EnumerateDirectories(_temp.FullName, ".import-staging-*"));
    }

    [Fact]
    public async Task Import_InvalidOrDuplicateName_Rejects()
    {
        string source = CreateServerFolder(Path.Combine(_temp.FullName, "src"), "one");

        var invalid = await _manager.ImportServerAsync(source, "bad/name", cancellationToken: TestContext.Current.CancellationToken);
        Assert.False(invalid.Completed);

        var first = await _manager.ImportServerAsync(source, "Dup", cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(first.Completed);
        var second = await _manager.ImportServerAsync(source, "Dup", cancellationToken: TestContext.Current.CancellationToken);
        Assert.False(second.Completed);
        Assert.Contains("Dup", second.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task Import_NonEmptyUnregisteredTarget_RejectsAndKeepsContent()
    {
        string source = CreateServerFolder(Path.Combine(_temp.FullName, "src"), "one");
        string existing = _temp.CreateSubdirectory("Occupied");
        string keepsake = Path.Combine(existing, "world.dat");
        File.WriteAllText(keepsake, "precious");

        var result = await _manager.ImportServerAsync(source, "Occupied", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.Equal("precious", File.ReadAllText(keepsake));
        Assert.False(File.Exists(Path.Combine(existing, "server.jar")));
        Assert.Null(await _manager.GetServerAsync("Occupied", TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task Import_ExistingEmptyTarget_Succeeds()
    {
        string source = CreateServerFolder(Path.Combine(_temp.FullName, "src"), "one");
        Directory.CreateDirectory(Path.Combine(_temp.FullName, "Vacant"));

        var result = await _manager.ImportServerAsync(source, "Vacant", cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed);
        Assert.True(File.Exists(Path.Combine(_temp.FullName, "Vacant", "server.jar")));
    }

    [Fact]
    public async Task Import_ValidServer_WritesStartScriptAndEula()
    {
        string source = CreateServerFolder(Path.Combine(_temp.FullName, "src"), "one");
        File.Delete(Path.Combine(source, "eula.txt"));

        var result = await _manager.ImportServerAsync(source, "Scripted", cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed);
        string target = Path.Combine(_temp.FullName, "Scripted");
        Assert.Contains("eula=true", File.ReadAllText(Path.Combine(target, "eula.txt")), StringComparison.Ordinal);
        Assert.True(File.Exists(Path.Combine(target, ServerDefaults.StartServerBatFileName)));
    }

    [Fact]
    public async Task Import_Folder_ReportsIntermediateCopyProgress()
    {
        string source = CreateServerFolder(Path.Combine(_temp.FullName, "src"), "one");
        File.WriteAllBytes(Path.Combine(source, "world.dat"), new byte[9 * 1024 * 1024]);
        var progress = new RecordingProgress();

        var result = await _manager.ImportServerAsync(source, "Progress", progress: progress, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed);
        int[] percentages = progress.Percentages;
        Assert.Contains(percentages, static p => p is > 20 and < 60);
        Assert.Equal(percentages.Order(), percentages);
        Assert.Equal(100, percentages[^1]);
    }

    /// <summary>同步記錄進度，避免 <see cref="Progress{T}"/> 非同步回呼造成順序與時序不確定</summary>
    private sealed class RecordingProgress : IProgress<ServerImportProgressReport>
    {
        private readonly Lock _lock = new();
        private readonly List<int> _values = [];

        public int[] Percentages
        {
            get
            {
                lock (_lock)
                {
                    return [.. _values];
                }
            }
        }

        public void Report(ServerImportProgressReport value)
        {
            lock (_lock)
            {
                _values.Add(value.Percentage);
            }
        }
    }
}
