using System.Text.Json;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.Utilities;

public sealed class JsonAndAtomicWriterTests
{
    [Fact]
    public void JsonCodecDeserialize_ValidOrInvalidBytes_ReturnsValueOrDefault()
    {
        var valid = JsonCodec.Deserialize<Infrastructure.Settings.WindowPreferences>("{\"theme_mode\":\"dark\"}"u8);
        Assert.NotNull(valid);
        Assert.Equal("dark", valid!.ThemeMode);

        Assert.Null(JsonCodec.Deserialize<Infrastructure.Settings.WindowPreferences>("not-json"u8));
    }

    [Fact]
    public void ReadRegularFile_OversizedFile_Rejects()
    {
        using var directory = new TempDirectory("msm-json-");
        string oversized = Path.Combine(directory.FullName, "oversized.json");
        File.WriteAllText(oversized, "{}xxxxx");

        Assert.Throws<IOException>(() => Infrastructure.FileSystem.SafeFileSystem.ReadRegularFile(oversized, maxBytes: 2));
    }

    [Fact]
    public void WriteJson_UnchangedContent_SkipsWrite()
    {
        using var directory = new TempDirectory("msm-atomic-");
        string file = Path.Combine(directory.FullName, "settings.json");
        var prefs = new Infrastructure.Settings.WindowPreferences { ThemeMode = "dark" };
        Assert.True(AtomicFileWriter.WriteJson(file, prefs, durable: true));
        var before = File.GetLastWriteTimeUtc(file);
        Assert.True(AtomicFileWriter.WriteJson(file, prefs, durable: true, skipIfUnchanged: true));
        Assert.Equal(before, File.GetLastWriteTimeUtc(file));
        Assert.True(JsonDocument.Parse(File.ReadAllBytes(file)).RootElement.TryGetProperty("theme_mode", out var prop) && prop.GetString() == "dark");
    }

    [Fact]
    public void WriteText_ConcurrentWrites_KeepsFilesIntact()
    {
        using var directory = new TempDirectory("msm-atomic-concurrency-");
        // 50 個不同路徑並行寫入：每個檔案內容皆須正確
        bool[] results = new bool[50];
        Parallel.For(0, results.Length, i =>
            results[i] = AtomicFileWriter.WriteText(Path.Combine(directory.FullName, $"file_{i}.txt"), $"content_{i}", durable: false));

        Assert.All(results, Assert.True);
        for (int i = 0; i < results.Length; i++)
        {
            Assert.Equal($"content_{i}", File.ReadAllText(Path.Combine(directory.FullName, $"file_{i}.txt")));
        }

        // 同一路徑並行競爭：最終內容須完整等於其中一次寫入，不得交錯或截斷
        string sharedPath = Path.Combine(directory.FullName, "shared.txt");
        string[] candidates = [.. Enumerable.Range(0, 20).Select(static i => $"val_{i}")];
        Parallel.ForEach(candidates, value => AtomicFileWriter.WriteText(sharedPath, value, durable: false));

        Assert.Contains(File.ReadAllText(sharedPath), candidates);
        Assert.Equal(results.Length + 1, Directory.GetFiles(directory.FullName).Length);
    }

    [Fact]
    public void WriteBytes_LargeSkipIfUnchanged_DetectsEqualMiddleAndTailChanges()
    {
        using var directory = new TempDirectory("msm-atomic-chunk-");
        string file = Path.Combine(directory.FullName, "large.bin");
        byte[] data = new byte[40_000];
        for (int i = 0; i < data.Length; i++)
        {
            data[i] = (byte)(i % 251);
        }

        Assert.True(AtomicFileWriter.WriteBytes(file, data, durable: false));
        DateTime fixedTime = new(2025, 1, 1, 0, 0, 0, DateTimeKind.Utc);
        File.SetLastWriteTimeUtc(file, fixedTime);

        // 內容完全相同：應略過寫入，修改時間不變
        Assert.True(AtomicFileWriter.WriteBytes(file, data, durable: false, skipIfUnchanged: true));
        Assert.Equal(fixedTime, File.GetLastWriteTimeUtc(file));

        // 中間位元組變更（跨越多個 8 KB 區塊）：應重寫
        byte[] modifiedMid = [.. data];
        modifiedMid[20_000] ^= 0xFF;
        Assert.True(AtomicFileWriter.WriteBytes(file, modifiedMid, durable: false, skipIfUnchanged: true));
        Assert.Equal(modifiedMid, File.ReadAllBytes(file));

        // 尾端位元組變更：應重寫
        byte[] modifiedTail = [.. modifiedMid];
        modifiedTail[^1] ^= 0xFF;
        Assert.True(AtomicFileWriter.WriteBytes(file, modifiedTail, durable: false, skipIfUnchanged: true));
        Assert.Equal(modifiedTail, File.ReadAllBytes(file));
    }

    [Fact]
    public void TryReadOrPreserveCorrupt_DistinguishesJsonCorruptionFromLockedIo()
    {
        using var directory = new TempDirectory("msm-json-corrupt-");
        string corruptPath = Path.Combine(directory.FullName, "corrupt.json");
        File.WriteAllText(corruptPath, "{ invalid json");

        var corruptResult = JsonCodec.TryReadOrPreserveCorrupt<Dictionary<string, string>>(corruptPath);
        Assert.Null(corruptResult);
        Assert.True(File.Exists(corruptPath + ".bad"));

        string lockedPath = Path.Combine(directory.FullName, "locked.json");
        File.WriteAllText(lockedPath, "{\"ok\":\"1\"}");
        using (new FileStream(lockedPath, FileMode.Open, FileAccess.ReadWrite, FileShare.None))
        {
            var lockedResult = JsonCodec.TryReadOrPreserveCorrupt<Dictionary<string, string>>(lockedPath);
            Assert.Null(lockedResult);
        }

        Assert.True(File.Exists(lockedPath));
        Assert.Empty(Directory.GetFiles(directory.FullName, "locked.json*.bad*"));
    }
}
