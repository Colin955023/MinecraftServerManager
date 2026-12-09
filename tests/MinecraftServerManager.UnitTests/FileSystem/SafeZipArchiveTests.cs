using System.IO.Compression;
using MinecraftServerManager.Infrastructure.FileSystem;

namespace MinecraftServerManager.UnitTests.FileSystem;

public sealed class SafeZipArchiveTests
{
    /// <summary>回報比實際內容長的長度，模擬執行中伺服器在讀取期間把檔案縮短</summary>
    private sealed class ShrinkingFileStream(string path) : FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite)
    {
        public override long Length => base.Length + 100;
    }

    [Fact]
    public void WriteMember_LiveSourceShrinks_KeepsReadContent()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string source = Path.Combine(rootTemp.FullName, "level.dat");
        File.WriteAllText(source, "abc");
        string archivePath = Path.Combine(rootTemp.FullName, "live.zip");

        using (var writer = new SafeZipArchive.BoundedZipWriter(archivePath, 10, 1 << 20, 1 << 20))
        {
            using (var input = new ShrinkingFileStream(source))
            {
                Assert.Equal(3, writer.WriteMember("level.dat", input, live: true));
            }

            writer.Complete();
        }

        using var archive = ZipFile.OpenRead(archivePath);
        using var reader = new StreamReader(archive.GetEntry("level.dat")!.Open());
        Assert.Equal("abc", reader.ReadToEnd());
    }

    /// <summary>第一次讀取後即回報位元組範圍鎖定（ERROR_LOCK_VIOLATION），模擬執行中伺服器鎖住檔案後段</summary>
    private sealed class LockAfterFirstReadStream(string path) : FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite)
    {
        private int _reads;

        public override long Length => base.Length + 100;

        public override int Read(byte[] buffer, int offset, int count) =>
            ++_reads > 1 ? throw new IOException("locked", unchecked((int)0x80070021)) : base.Read(buffer, offset, count);
    }

    [Fact]
    public void WriteMember_LiveSourceLockedMidRead_KeepsReadContent()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string source = Path.Combine(rootTemp.FullName, "region.mca");
        File.WriteAllText(source, "abc");
        string archivePath = Path.Combine(rootTemp.FullName, "live.zip");

        using (var writer = new SafeZipArchive.BoundedZipWriter(archivePath, 10, 1 << 20, 1 << 20))
        {
            using (var input = new LockAfterFirstReadStream(source))
            {
                Assert.Equal(3, writer.WriteMember("region.mca", input, live: true));
            }

            writer.Complete();
        }

        using var archive = ZipFile.OpenRead(archivePath);
        using var reader = new StreamReader(archive.GetEntry("region.mca")!.Open());
        Assert.Equal("abc", reader.ReadToEnd());
    }

    [Fact]
    public void WriteMember_OfflineSourceLockedMidRead_Throws()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string source = Path.Combine(rootTemp.FullName, "region.mca");
        File.WriteAllText(source, "abc");

        using var writer = new SafeZipArchive.BoundedZipWriter(Path.Combine(rootTemp.FullName, "offline.zip"), 10, 1 << 20, 1 << 20);
        using var input = new LockAfterFirstReadStream(source);
        Assert.Throws<IOException>(() => writer.WriteMember("region.mca", input, live: false));
    }

    [Fact]
    public void Dispose_ArchiveCloseFails_DeletesTemporaryFileWithoutThrowing()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string archivePath = Path.Combine(rootTemp.FullName, "abandoned.zip");
        var writer = new SafeZipArchive.BoundedZipWriter(archivePath, 10, 1 << 20, 1 << 20);
        Assert.Single(Directory.GetFiles(rootTemp.FullName));

        // 先關掉底層串流，讓處置時寫入中央目錄失敗（模擬磁碟已滿等關閉失敗）
        var stream = (FileStream)typeof(SafeZipArchive.BoundedZipWriter)
            .GetField("_stream", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)!
            .GetValue(writer)!;
        stream.Dispose();

        writer.Dispose();

        Assert.Empty(Directory.GetFiles(rootTemp.FullName));
    }

    [Fact]
    public void WriteMember_OfflineSourceShrinks_Throws()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string source = Path.Combine(rootTemp.FullName, "level.dat");
        File.WriteAllText(source, "abc");

        using var writer = new SafeZipArchive.BoundedZipWriter(Path.Combine(rootTemp.FullName, "offline.zip"), 10, 1 << 20, 1 << 20);
        using var input = new ShrinkingFileStream(source);
        Assert.Throws<SafeArchiveException>(() => writer.WriteMember("level.dat", input, live: false));
    }

    [Fact]
    public void Extract_ValidArchive_PreservesFilesAndReportsProgress()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "sample.zip");
        string destination = Path.Combine(root, "extract");
        TestZip.Create(archivePath, ("nested/file.txt", "內容"));
        var progress = new List<(long Current, long Total)>();

        SafeZipArchive.Extract(archivePath, destination, (current, total) => progress.Add((current, total)), TestContext.Current.CancellationToken);

        Assert.Equal("內容", File.ReadAllText(Path.Combine(destination, "nested", "file.txt")));
        Assert.NotEmpty(progress);
        Assert.Equal(progress[^1].Total, progress[^1].Current);
    }

    [Fact]
    public void Extract_TraversalMember_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "unsafe.zip");
        TestZip.Create(archivePath, ("../outside.txt", "不應輸出"));

        Assert.Throws<SafeArchiveException>(() => SafeZipArchive.Extract(archivePath, Path.Combine(root, "extract"), cancellationToken: TestContext.Current.CancellationToken));
        Assert.False(File.Exists(Path.Combine(root, "outside.txt")));
    }

    [Fact]
    public void OpenRead_ExceedsMemberLimit_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "many.zip");
        TestZip.Create(archivePath, ("one.txt", "1"), ("two.txt", "2"));

        Assert.Throws<SafeArchiveException>(() => SafeZipArchive.OpenRead(archivePath, maxMembers: 1));
    }

    [Fact]
    public void WriteArchive_ValidEntries_PublishesAtomically()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "managed.zip");
        string sourcePath = Path.Combine(root, "source.txt");
        string metadataPath = Path.Combine(root, "metadata.json");
        File.WriteAllText(sourcePath, "來源");
        File.WriteAllText(metadataPath, "{}");

        SafeZipArchive.WriteArchive(
            archivePath,
            writer =>
            {
                writer.WriteFile("metadata.json", metadataPath);
                writer.WriteFile("source.txt", sourcePath);
            });

        using var archive = SafeZipArchive.OpenRead(archivePath);
        Assert.Equal("{}", ReadEntry(archive, "metadata.json"));
        Assert.Equal("來源", ReadEntry(archive, "source.txt"));
    }

    [Fact]
    public void TryWriteLiveFile_SourceOpenForWriting_CopiesSnapshot()
    {
        using var rootTemp = new TempDirectory("msm-zip-live-");
        string sourcePath = Path.Combine(rootTemp.FullName, "level.dat");
        File.WriteAllText(sourcePath, "world");
        string archivePath = Path.Combine(rootTemp.FullName, "live.zip");
        using (var writer = new FileStream(sourcePath, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite))
        {
            Assert.Throws<IOException>(() => SafeZipArchive.WriteArchive(Path.Combine(rootTemp.FullName, "offline.zip"), w => w.WriteFile("level.dat", sourcePath)));
            SafeZipArchive.WriteArchive(archivePath, w => Assert.Equal(5, w.TryWriteLiveFile("level.dat", sourcePath)));
        }

        using var archive = SafeZipArchive.OpenRead(archivePath);
        using var reader = new StreamReader(Assert.Single(archive.Entries).Open());
        Assert.Equal("world", reader.ReadToEnd());
    }

    [Fact]
    public void TryWriteLiveFile_ExclusivelyLocked_SkipsWithoutMember()
    {
        using var rootTemp = new TempDirectory("msm-zip-live-");
        string lockedPath = Path.Combine(rootTemp.FullName, "plugin.db");
        string freePath = Path.Combine(rootTemp.FullName, "free.txt");
        File.WriteAllText(lockedPath, "locked");
        File.WriteAllText(freePath, "free");
        string archivePath = Path.Combine(rootTemp.FullName, "live.zip");
        using (new FileStream(lockedPath, FileMode.Open, FileAccess.ReadWrite, FileShare.None))
        {
            SafeZipArchive.WriteArchive(archivePath, w =>
            {
                Assert.Null(w.TryWriteLiveFile("plugin.db", lockedPath));
                Assert.Equal(4, w.TryWriteLiveFile("free.txt", freePath));
            });
        }

        using var archive = SafeZipArchive.OpenRead(archivePath);
        Assert.Equal("free.txt", Assert.Single(archive.Entries).FullName);
    }

    [Fact]
    public void TryWriteLiveFile_ByteRangeLocked_SkipsWithoutMember()
    {
        using var rootTemp = new TempDirectory("msm-zip-live-");
        string lockedPath = Path.Combine(rootTemp.FullName, "region.mca");
        File.WriteAllText(lockedPath, "region-data");
        string archivePath = Path.Combine(rootTemp.FullName, "live.zip");
        using (var holder = new FileStream(lockedPath, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite))
        {
            holder.Lock(0, holder.Length);
            SafeZipArchive.WriteArchive(archivePath, w => Assert.Null(w.TryWriteLiveFile("region.mca", lockedPath)));
        }

        using var archive = SafeZipArchive.OpenRead(archivePath);
        Assert.Empty(archive.Entries);
    }

    [Fact]
    public void WriteArchive_ExceedsMemberLimit_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "limited.zip");
        string sourcePath = Path.Combine(root, "source.txt");
        File.WriteAllText(sourcePath, "1");

        Assert.Throws<SafeArchiveException>(() => SafeZipArchive.WriteArchive(
            archivePath,
            writer =>
            {
                writer.WriteFile("one.txt", sourcePath);
                writer.WriteFile("two.txt", sourcePath);
            },
            maxMembers: 1));
        Assert.False(File.Exists(archivePath));
    }

    [Fact]
    public void WriteArchive_HighlyCompressibleMember_CanBeExtracted()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "backup.zip");
        string sourcePath = Path.Combine(root, "r.0.0.mca");
        // 全零檔是壓縮比最高的情形，自己產生的備份仍須可還原
        File.WriteAllBytes(sourcePath, new byte[4 * 1024 * 1024]);

        SafeZipArchive.WriteArchive(archivePath, writer => writer.WriteFile("world/region/r.0.0.mca", sourcePath));
        SafeZipArchive.Extract(archivePath, Path.Combine(root, "extract"), cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(4 * 1024 * 1024, new FileInfo(Path.Combine(root, "extract", "world", "region", "r.0.0.mca")).Length);
    }

    [Fact]
    public void Extract_SmallHighRatioMember_Accepts()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "external.zip");
        // 其他工具以最佳壓縮率壓縮的 8 KB 全零 region 檔，壓縮比超過 300
        using (var archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            using var stream = archive.CreateEntry("world/poi/r.0.0.mca", CompressionLevel.Optimal).Open();
            stream.Write(new byte[8192]);
        }

        SafeZipArchive.Extract(archivePath, Path.Combine(root, "extract"), cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(8192, new FileInfo(Path.Combine(root, "extract", "world", "poi", "r.0.0.mca")).Length);
    }

    [Fact]
    public void OpenRead_LargeHighRatioMember_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "bomb.zip");
        using (var archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            using var stream = archive.CreateEntry("bomb.bin", CompressionLevel.Optimal).Open();
            byte[] zeros = new byte[1024 * 1024];
            for (int i = 0; i < 65; i++)
            {
                stream.Write(zeros);
            }
        }

        Assert.Throws<SafeArchiveException>(() => SafeZipArchive.OpenRead(archivePath));
    }

    [Fact]
    public void Extract_Cancelled_Throws()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string root = rootTemp.FullName;
        string archivePath = Path.Combine(root, "sample.zip");
        TestZip.Create(archivePath, ("file.txt", "內容"));
        using var cts = new CancellationTokenSource();
        cts.Cancel();

        Assert.Throws<OperationCanceledException>(() =>
            SafeZipArchive.Extract(archivePath, Path.Combine(root, "extract"), cancellationToken: cts.Token));
    }

    [Fact]
    public void ReadEntryTextBounded_Utf8Content_HonorsByteLimit()
    {
        using var temp = new TempDirectory("msm-zip-bounded-");
        string archivePath = temp.Combine("a.zip");
        TestZip.Create(archivePath, ("a.txt", "內容"), ("empty.txt", ""));
        using var archive = ZipFile.OpenRead(archivePath);

        // 「內容」UTF-8 為 6 位元組：上限以位元組而非字元計算
        Assert.Equal("內容", SafeZipArchive.ReadEntryTextBounded(archive.GetEntry("a.txt")!, 6));
        Assert.Null(SafeZipArchive.ReadEntryTextBounded(archive.GetEntry("a.txt")!, 5));
        Assert.Equal(string.Empty, SafeZipArchive.ReadEntryTextBounded(archive.GetEntry("empty.txt")!, 0));
    }

    [Fact]
    public void ReadEntryBytesBounded_OverLimit_ReturnsNull()
    {
        using var temp = new TempDirectory("msm-zip-bounded-");
        string archivePath = temp.Combine("a.zip");
        TestZip.Create(archivePath, ("a.txt", "0123456789"));
        using var archive = ZipFile.OpenRead(archivePath);
        var entry = archive.GetEntry("a.txt")!;

        Assert.Null(SafeZipArchive.ReadEntryBytesBounded(entry, 9));
        Assert.Equal(10, SafeZipArchive.ReadEntryBytesBounded(entry, 10)!.Length);
    }

    [Fact]
    public void Extract_BackslashDirectoryEntry_RecognizesAsDirectory()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string archivePath = rootTemp.Combine("backslash-dir.zip");
        string destination = rootTemp.Combine("extract");

        using (var archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            archive.CreateEntry(@"dir\");
            using var writer = new StreamWriter(archive.CreateEntry(@"dir\nested.txt").Open());
            writer.Write("OK");
        }

        SafeZipArchive.Extract(archivePath, destination, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(Directory.Exists(Path.Combine(destination, "dir")));
        Assert.Equal("OK", File.ReadAllText(Path.Combine(destination, "dir", "nested.txt")));
    }

    [Fact]
    public void OpenRead_UnixSymlinkExternalAttributes_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-");
        string archivePath = rootTemp.Combine("symlink.zip");

        using (var archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            var entry = archive.CreateEntry("link.txt");
            entry.ExternalAttributes = 0xA000 << 16;
            using var writer = new StreamWriter(entry.Open());
            writer.Write("target");
        }

        Assert.Throws<SafeArchiveException>(() => SafeZipArchive.OpenRead(archivePath));
    }

    [Theory]
    [InlineData("mods/fabric-api.jar")]
    [InlineData("bundle.zip")]
    [InlineData("logs/latest.log.gz")]
    [InlineData("pack.tgz")]
    [InlineData("server-icon.png")]
    [InlineData("banner.jpg")]
    [InlineData("banner.jpeg")]
    [InlineData("icon.webp")]
    [InlineData("sound.ogg")]
    [InlineData("music.mp3")]
    [InlineData("archive.xz")]
    [InlineData("archive.7z")]
    [InlineData("archive.zst")]
    [InlineData("archive.bz2")]
    [InlineData("archive.rar")]
    [InlineData("mods/SODIUM.JAR")]
    public void WriteArchive_AlreadyCompressedExtensions_UsesNoCompression(string memberName)
    {
        using var rootTemp = new TempDirectory("msm-zip-store-");
        string archivePath = rootTemp.Combine("store.zip");
        string sourcePath = rootTemp.Combine("payload.bin");
        byte[] payload = new byte[4096];
        Array.Fill(payload, (byte)'A');
        File.WriteAllBytes(sourcePath, payload);

        SafeZipArchive.WriteArchive(archivePath, writer => writer.WriteFile(memberName, sourcePath));

        using var archive = SafeZipArchive.OpenRead(archivePath);
        ZipArchiveEntry entry = Assert.Single(archive.Entries);
        Assert.Equal(payload.Length, entry.Length);
        Assert.Equal(payload.Length, entry.CompressedLength);
    }

    [Theory]
    [InlineData("region/r.0.0.mca")]
    [InlineData("region/r.0.0.mcr")]
    [InlineData("server.properties")]
    [InlineData("ops.json")]
    [InlineData("logs/latest.log")]
    [InlineData("notes.txt")]
    [InlineData("README")]
    public void WriteArchive_CompressibleExtensions_UsesCompression(string memberName)
    {
        using var rootTemp = new TempDirectory("msm-zip-compress-");
        string archivePath = rootTemp.Combine("compress.zip");
        string sourcePath = rootTemp.Combine("payload.txt");
        byte[] payload = new byte[4096];
        Array.Fill(payload, (byte)'A');
        File.WriteAllBytes(sourcePath, payload);

        SafeZipArchive.WriteArchive(archivePath, writer => writer.WriteFile(memberName, sourcePath));

        using var archive = SafeZipArchive.OpenRead(archivePath);
        ZipArchiveEntry entry = Assert.Single(archive.Entries);
        Assert.Equal(payload.Length, entry.Length);
        Assert.True(entry.CompressedLength < entry.Length);
    }

    [Fact]
    public void Extract_FileAndDirectoryNameCollision_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-collision-");
        string archivePath = rootTemp.Combine("collision.zip");
        using (var archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            using (var w1 = new StreamWriter(archive.CreateEntry("conflict").Open()))
            {
                w1.Write("file");
            }
            using var w2 = new StreamWriter(archive.CreateEntry("conflict/inner.txt").Open());
            w2.Write("nested");
        }

        Assert.Throws<SafeArchiveException>(() =>
            SafeZipArchive.Extract(archivePath, rootTemp.Combine("out"), cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public void Extract_CaseInsensitivePathCollision_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-case-");
        string archivePath = rootTemp.Combine("case.zip");
        TestZip.Create(archivePath, ("Mods/Mod.jar", "a"), ("mods/mod.jar", "b"));

        Assert.Throws<SafeArchiveException>(() =>
            SafeZipArchive.Extract(archivePath, rootTemp.Combine("out"), cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public void OpenRead_WindowsReparsePointExternalAttributes_Rejects()
    {
        using var rootTemp = new TempDirectory("msm-zip-reparse-");
        string archivePath = rootTemp.Combine("reparse.zip");
        using (var archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            var entry = archive.CreateEntry("junction.txt");
            entry.ExternalAttributes = (int)FileAttributes.ReparsePoint;
            using var writer = new StreamWriter(entry.Open());
            writer.Write("target");
        }

        Assert.Throws<SafeArchiveException>(() => SafeZipArchive.OpenRead(archivePath));
    }

    [Fact]
    public void ExtractSubtree_ExtractsOnlyMatchingPrefixAndRejectsTraversal()
    {
        using var rootTemp = new TempDirectory("msm-zip-subtree-");
        string archivePath = rootTemp.Combine("pack.zip");
        string dest = rootTemp.Combine("dest");
        TestZip.Create(
            archivePath,
            ("overrides/config/a.txt", "ok"),
            ("client-overrides/config/b.txt", "skip"));

        SafeZipArchive.ExtractSubtree(archivePath, "overrides", dest, TestContext.Current.CancellationToken);

        Assert.True(File.Exists(Path.Combine(dest, "config", "a.txt")));
        Assert.False(File.Exists(Path.Combine(dest, "config", "b.txt")));

        string evilArchive = rootTemp.Combine("evil.zip");
        TestZip.Create(evilArchive, ("overrides/../escape.txt", "evil"));
        Assert.Throws<SafeArchiveException>(() =>
            SafeZipArchive.ExtractSubtree(evilArchive, "overrides", rootTemp.Combine("dest2"), TestContext.Current.CancellationToken));
    }

    private static string ReadEntry(ZipArchive archive, string name)
    {
        using var reader = new StreamReader(archive.GetEntry(name)!.Open());
        return reader.ReadToEnd();
    }
}
