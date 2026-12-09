using System.IO.Compression;
using System.Net;
using System.Security.Cryptography;
using System.Text;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class MrpackImportWorkflowTests : IDisposable
{
    private readonly TempDirectory _rootTemp = new("msm-mrpack-root-");
    private readonly TempDirectory _packTemp = new("msm-mrpack-src-");

    public void Dispose()
    {
        _packTemp.Dispose();
        _rootTemp.Dispose();
    }

    private string BuildMrpack(string fileName, string indexJson, Dictionary<string, string>? extraEntries = null)
    {
        string path = _packTemp.Combine(fileName);
        using var zip = ZipFile.Open(path, ZipArchiveMode.Create);
        WriteEntry(zip, "modrinth.index.json", indexJson);
        if (extraEntries is not null)
        {
            foreach (var (entryName, content) in extraEntries)
            {
                WriteEntry(zip, entryName, content);
            }
        }

        return path;
    }

    private static void WriteEntry(ZipArchive zip, string entryName, string content)
    {
        var entry = zip.CreateEntry(entryName);
        using var writer = new StreamWriter(entry.Open(), new UTF8Encoding(false));
        writer.Write(content);
    }

    private static string Sha512Hex(string content) =>
        Convert.ToHexStringLower(SHA512.HashData(Encoding.UTF8.GetBytes(content)));

    [Fact]
    public async Task ImportMrpack_ValidPackWithOverridesAndOptional_CreatesServerCorrectly()
    {
        string reqBody = "required-mod-bytes";
        string optBody = "optional-mod-bytes";
        string indexJson = $$"""
        {
          "formatVersion": 1,
          "game": "minecraft",
          "versionId": "1.0.0",
          "name": "MyPack",
          "summary": "test pack",
          "dependencies": {
            "minecraft": "1.21.4",
            "fabric-loader": "0.16.10"
          },
          "files": [
            {
              "path": "mods/req.jar",
              "hashes": { "sha512": "{{Sha512Hex(reqBody)}}" },
              "env": { "client": "required", "server": "required" },
              "downloads": [ "https://cdn.modrinth.com/data/req/req.jar" ],
              "fileSize": {{Encoding.UTF8.GetByteCount(reqBody)}}
            },
            {
              "path": "mods/opt.jar",
              "hashes": { "sha512": "{{Sha512Hex(optBody)}}" },
              "env": { "client": "optional", "server": "optional" },
              "downloads": [ "https://cdn.modrinth.com/data/opt/opt.jar" ],
              "fileSize": {{Encoding.UTF8.GetByteCount(optBody)}}
            },
            {
              "path": "mods/client-only.jar",
              "hashes": { "sha512": "{{Sha512Hex("client")}}" },
              "env": { "client": "required", "server": "unsupported" },
              "downloads": [ "https://cdn.modrinth.com/data/cli/client.jar" ],
              "fileSize": 6
            }
          ]
        }
        """;

        string mrpackPath = BuildMrpack("valid.mrpack", indexJson, new Dictionary<string, string>
        {
            ["overrides/config/common.txt"] = "from-overrides",
            ["overrides/config/shared.txt"] = "overrides-version",
            ["server-overrides/config/shared.txt"] = "server-overrides-wins",
            ["client-overrides/config/client.txt"] = "must-not-extract",
        });

        using var handler = new RouteHandler(uri => uri.AbsoluteUri switch
        {
            "https://cdn.modrinth.com/data/req/req.jar" => new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(Encoding.UTF8.GetBytes(reqBody)) },
            "https://cdn.modrinth.com/data/opt/opt.jar" => new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(Encoding.UTF8.GetBytes(optBody)) },
            _ => new HttpResponseMessage(HttpStatusCode.NotFound),
        });
        using var httpClient = new HttpClient(handler);
        var http = new HttpDownloadClient(httpClient, TimeProvider.System);
        var manager = TestServerManagers.Create(_rootTemp.FullName, httpPort: http);

        // 先透過 ImportServerViewModel 確認 optional 預設不勾選
        var vm = new ImportServerViewModel(manager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance);
        await vm.LoadMrpackAsync(mrpackPath);
        Assert.True(vm.IsMrpackMode);
        Assert.Single(vm.OptionalFiles);
        Assert.False(vm.OptionalFiles[0].IsSelected);

        // 不勾選 optional 匯入
        var result = await manager.ImportMrpackAsync(mrpackPath, "PackSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed, result.Message);
        string serverDir = result.Config!.Path;
        Assert.Equal(LoaderKind.Fabric, result.Config.LoaderType);
        Assert.Equal("0.16.10", result.Config.LoaderVersion);
        Assert.True(File.Exists(Path.Combine(serverDir, "mods", "req.jar")));
        Assert.False(File.Exists(Path.Combine(serverDir, "mods", "opt.jar")));
        Assert.False(File.Exists(Path.Combine(serverDir, "mods", "client-only.jar")));
        Assert.Equal("from-overrides", await File.ReadAllTextAsync(Path.Combine(serverDir, "config", "common.txt"), TestContext.Current.CancellationToken));
        Assert.Equal("server-overrides-wins", await File.ReadAllTextAsync(Path.Combine(serverDir, "config", "shared.txt"), TestContext.Current.CancellationToken));
        Assert.False(File.Exists(Path.Combine(serverDir, "config", "client.txt")));
        Assert.Empty(Directory.EnumerateFiles(_rootTemp.FullName, ".msm-mrpack.*.tmp"));
    }

    private static string SingleFileIndex(string path, string body, long fileSize, string name = "Pack", string downloadUrl = "https://cdn.modrinth.com/data/a/a.jar") => $$"""
        {
          "formatVersion": 1,
          "game": "minecraft",
          "name": "{{name}}",
          "dependencies": { "minecraft": "1.21.4", "fabric-loader": "0.16.10" },
          "files": [
            {
              "path": "{{path}}",
              "hashes": { "sha512": "{{Sha512Hex(body)}}" },
              "downloads": [ "{{downloadUrl}}" ],
              "fileSize": {{fileSize}}
            }
          ]
        }
        """;

    private void AssertNoLeftovers(string serverName)
    {
        Assert.False(Directory.Exists(Path.Combine(_rootTemp.FullName, serverName)));
        Assert.Empty(Directory.EnumerateDirectories(_rootTemp.FullName, ".msm-mrpack-staging-*"));
        Assert.Empty(Directory.EnumerateFiles(_rootTemp.FullName, ".msm-mrpack.*.tmp"));
    }

    [Fact]
    public async Task ImportMrpack_SelectedOptionalWithFallbackUrl_DownloadsFromSecondSource()
    {
        const string body = "optional-fallback-bytes";
        string indexJson = $$"""
        {
          "formatVersion": 1,
          "game": "minecraft",
          "name": "FallbackPack",
          "dependencies": { "minecraft": "1.21.4", "fabric-loader": "0.16.10" },
          "files": [
            {
              "path": "mods/opt.jar",
              "hashes": { "sha512": "{{Sha512Hex(body)}}" },
              "env": { "client": "optional", "server": "optional" },
              "downloads": [ "https://cdn.modrinth.com/data/opt/missing.jar", "https://github.com/org/repo/releases/download/v1/opt.jar" ],
              "fileSize": {{Encoding.UTF8.GetByteCount(body)}}
            }
          ]
        }
        """;
        string mrpackPath = BuildMrpack("fallback.mrpack", indexJson);
        var requested = new List<string>();
        using var handler = new RouteHandler(uri =>
        {
            lock (requested)
            {
                requested.Add(uri.AbsoluteUri);
            }

            return uri.Host == "github.com"
                ? new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(Encoding.UTF8.GetBytes(body)) }
                : new HttpResponseMessage(HttpStatusCode.NotFound);
        });
        using var client = new HttpClient(handler);
        var manager = TestServerManagers.Create(_rootTemp.FullName, httpPort: new HttpDownloadClient(client, TimeProvider.System));
        var selected = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { Path.Combine("mods", "opt.jar") };

        var result = await manager.ImportMrpackAsync(mrpackPath, "FallbackSrv", selected, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed, result.Message);
        Assert.Equal(body, await File.ReadAllTextAsync(Path.Combine(result.Config!.Path, "mods", "opt.jar"), TestContext.Current.CancellationToken));
        Assert.Contains("https://cdn.modrinth.com/data/opt/missing.jar", requested);
        Assert.Contains("https://github.com/org/repo/releases/download/v1/opt.jar", requested);
    }

    [Theory]
    [InlineData("2")]
    [InlineData("\"1\"")]
    public async Task InspectMrpack_UnsupportedFormatVersion_Rejects(string formatVersion)
    {
        string indexJson = SingleFileIndex("mods/a.jar", "a", 1).Replace("\"formatVersion\": 1", $"\"formatVersion\": {formatVersion}", StringComparison.Ordinal);
        string mrpackPath = BuildMrpack("format.mrpack", indexJson);

        var result = await Infrastructure.Servers.MrpackImportWorkflow.InspectAsync(mrpackPath, TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("formatVersion", result.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task InspectMrpack_DuplicatePathAfterNormalization_Rejects()
    {
        string entry = $$"""{ "path": "mods/a.jar", "hashes": { "sha512": "{{Sha512Hex("a")}}" }, "downloads": [ "https://cdn.modrinth.com/data/a/a.jar" ], "fileSize": 1 }""";
        string indexJson = SingleFileIndex("mods/a.jar", "a", 1).Replace("\"files\": [", "\"files\": [ " + entry.Replace("mods/a.jar\"", "mods\\\\a.jar\"", StringComparison.Ordinal) + ",", StringComparison.Ordinal);
        string mrpackPath = BuildMrpack("dup.mrpack", indexJson);

        var result = await Infrastructure.Servers.MrpackImportWorkflow.InspectAsync(mrpackPath, TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("重複", result.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task InspectMrpack_VanillaOnlyWithoutModLoader_Rejects()
    {
        string indexJson = """{ "formatVersion": 1, "game": "minecraft", "name": "VanillaPack", "dependencies": { "minecraft": "1.21.4" }, "files": [] }""";
        string mrpackPath = BuildMrpack("vanilla-only.mrpack", indexJson);

        var result = await Infrastructure.Servers.MrpackImportWorkflow.InspectAsync(mrpackPath, TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("未指定受支援的模組載入器", result.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task ImportMrpack_FileSizeMismatch_FailsAndCleansStaging()
    {
        const string body = "sized-bytes";
        string mrpackPath = BuildMrpack("size.mrpack", SingleFileIndex("mods/a.jar", body, 999));
        using var handler = new RouteHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(Encoding.UTF8.GetBytes(body)) });
        using var client = new HttpClient(handler);
        var manager = TestServerManagers.Create(_rootTemp.FullName, httpPort: new HttpDownloadClient(client, TimeProvider.System));

        var result = await manager.ImportMrpackAsync(mrpackPath, "SizeSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.Contains("檔案大小不符", result.Message, StringComparison.Ordinal);
        AssertNoLeftovers("SizeSrv");
    }

    [Theory]
    [InlineData("start_server.bat", null)]
    [InlineData("libraries/net/evil.jar", null)]
    [InlineData(null, "overrides/start_server.bat")]
    [InlineData(null, "server-overrides/libraries/evil.jar")]
    [InlineData(null, "overrides/user_jvm_args.txt")]
    [InlineData("fabric-server-launch.jar", null)]
    [InlineData(null, "overrides/fabric-server-launch.jar")]
    [InlineData(null, "server-overrides/quilt-server-launch.jar")]
    [InlineData(null, "overrides/minecraft_server.1.21.4.jar")]
    public async Task ImportMrpack_TargetsManagedLaunchFiles_Rejects(string? filePath, string? overrideEntry)
    {
        string index = filePath is null
            ? """{ "formatVersion": 1, "game": "minecraft", "name": "P", "dependencies": { "minecraft": "1.21.4", "fabric-loader": "0.16.10" }, "files": [] }"""
            : SingleFileIndex(filePath, "x", 1);
        string mrpackPath = BuildMrpack("managed.mrpack", index, overrideEntry is null ? null : new Dictionary<string, string> { [overrideEntry] = "@echo off" });
        var manager = TestServerManagers.Create(_rootTemp.FullName);

        var inspect = await manager.InspectMrpackAsync(mrpackPath, TestContext.Current.CancellationToken);
        var result = await manager.ImportMrpackAsync(mrpackPath, "ManagedSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(inspect.Success);
        Assert.Contains("受管啟動檔案", inspect.Message, StringComparison.Ordinal);
        Assert.False(result.Completed);
        AssertNoLeftovers("ManagedSrv");
    }

    [Fact]
    public async Task ImportMrpack_OverrideZipSlip_FailsWithoutWritingOutside()
    {
        string index = """{ "formatVersion": 1, "game": "minecraft", "name": "P", "dependencies": { "minecraft": "1.21.4", "fabric-loader": "0.16.10" }, "files": [] }""";
        string mrpackPath = BuildMrpack("slip.mrpack", index, new Dictionary<string, string> { ["overrides/../../slip-evil.txt"] = "evil" });
        var manager = TestServerManagers.Create(_rootTemp.FullName);

        var result = await manager.ImportMrpackAsync(mrpackPath, "SlipSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.False(File.Exists(Path.Combine(_rootTemp.FullName, "slip-evil.txt")));
        Assert.False(File.Exists(Path.Combine(Path.GetDirectoryName(_rootTemp.FullName)!, "slip-evil.txt")));
        AssertNoLeftovers("SlipSrv");
    }

    [Fact]
    public async Task ImportMrpack_CancelledDuringDownload_ThrowsAndCleansStaging()
    {
        const string body = "cancel-bytes";
        string mrpackPath = BuildMrpack("cancel.mrpack", SingleFileIndex("mods/a.jar", body, Encoding.UTF8.GetByteCount(body)));
        using var cts = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);
        using var handler = new RouteHandler(_ =>
        {
            cts.Cancel();
            throw new OperationCanceledException(cts.Token);
        });
        using var client = new HttpClient(handler);
        var manager = TestServerManagers.Create(_rootTemp.FullName, httpPort: new HttpDownloadClient(client, TimeProvider.System));

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => manager.ImportMrpackAsync(mrpackPath, "CancelSrv", cancellationToken: cts.Token));

        AssertNoLeftovers("CancelSrv");
    }

    [Fact]
    public async Task ImportMrpack_PathTraversal_Rejects()
    {
        string indexJson = SingleFileIndex("../escape.jar", "x", 1, "EvilPath", "https://cdn.modrinth.com/data/x/x.jar");
        string mrpackPath = BuildMrpack("traversal.mrpack", indexJson);
        var manager = TestServerManagers.Create(_rootTemp.FullName);

        var result = await manager.ImportMrpackAsync(mrpackPath, "EvilSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.Contains("不安全的檔案路徑", result.Message, StringComparison.Ordinal);
        Assert.False(Directory.Exists(Path.Combine(_rootTemp.FullName, "EvilSrv")));
    }

    [Fact]
    public async Task ImportMrpack_DisallowedHostOrUnsupportedLoader_Rejects()
    {
        string badHostJson = SingleFileIndex("mods/x.jar", "x", 1, "BadHost", "https://untrusted.example.com/x.jar");
        string badLoaderJson = """
        {
          "formatVersion": 1,
          "game": "minecraft",
          "name": "BadLoader",
          "dependencies": { "minecraft": "1.21.4", "custom-loader": "1.0" },
          "files": []
        }
        """;

        var manager = TestServerManagers.Create(_rootTemp.FullName);
        var hostRes = await manager.ImportMrpackAsync(BuildMrpack("badhost.mrpack", badHostJson), "BadHostSrv", cancellationToken: TestContext.Current.CancellationToken);
        var loaderRes = await manager.ImportMrpackAsync(BuildMrpack("badloader.mrpack", badLoaderJson), "BadLoaderSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(hostRes.Completed);
        Assert.Contains("白名單", hostRes.Message, StringComparison.Ordinal);
        Assert.False(loaderRes.Completed);
        Assert.Contains("不支援", loaderRes.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task ImportMrpack_RedirectToDisallowedHostOrHashMismatch_FailsAndCleansStaging()
    {
        string expectedBody = "expected-bytes";
        string indexJson = SingleFileIndex("mods/a.jar", expectedBody, Encoding.UTF8.GetByteCount(expectedBody), "SecPack", "https://github.com/org/repo/releases/download/v1/a.jar");
        string mrpackPath = BuildMrpack("sec.mrpack", indexJson);

        // 1. 重新導向到非白名單主機
        using var badRedirectHandler = new RouteHandler(_ =>
        {
            var resp = new HttpResponseMessage(HttpStatusCode.Found);
            resp.Headers.Location = new Uri("https://evil.example.org/a.jar");
            return resp;
        });
        using var badRedirectClient = new HttpClient(badRedirectHandler);
        var manager1 = TestServerManagers.Create(_rootTemp.FullName, httpPort: new HttpDownloadClient(badRedirectClient, TimeProvider.System));
        var r1 = await manager1.ImportMrpackAsync(mrpackPath, "BadRedirSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(r1.Completed);
        Assert.Contains("白名單", r1.Message, StringComparison.Ordinal);
        Assert.False(Directory.Exists(Path.Combine(_rootTemp.FullName, "BadRedirSrv")));
        Assert.Empty(Directory.EnumerateDirectories(_rootTemp.FullName, ".msm-mrpack-staging-*"));

        // 2. 雜湊不符
        using var badHashHandler = new RouteHandler(_ => new HttpResponseMessage(HttpStatusCode.OK)
        {
            Content = new ByteArrayContent("tampered-bytes"u8.ToArray()),
        });
        using var badHashClient = new HttpClient(badHashHandler);
        var manager2 = TestServerManagers.Create(_rootTemp.FullName, httpPort: new HttpDownloadClient(badHashClient, TimeProvider.System));
        var r2 = await manager2.ImportMrpackAsync(mrpackPath, "BadHashSrv", cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(r2.Completed);
        Assert.Contains("雜湊", r2.Message, StringComparison.Ordinal);
        Assert.False(Directory.Exists(Path.Combine(_rootTemp.FullName, "BadHashSrv")));
        Assert.Empty(Directory.EnumerateDirectories(_rootTemp.FullName, ".msm-mrpack-staging-*"));
    }

    private sealed class RouteHandler(Func<Uri, HttpResponseMessage> responder) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(responder(request.RequestUri!));
    }
}
