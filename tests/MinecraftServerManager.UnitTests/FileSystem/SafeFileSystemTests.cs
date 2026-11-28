using System.Text;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.FileSystem;

public sealed class SafeFileSystemTests
{
    [Theory]
    [InlineData(@"Z:\outside\file.txt")]
    [InlineData(@"\\server\share\file.txt")]
    public void IsPathWithin_TargetOnDifferentRoot_ReturnsFalse(string target)
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        Assert.False(SafeFileSystem.IsPathWithin(rootTemp.FullName, target, strict: false));
    }

    [Fact]
    public void CreateTempSiblingPath_TargetFile_StaysInTargetDirectory()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string tempDir = rootTemp.FullName;
        string target = Path.Combine(tempDir, "settings.json");

        string first = AtomicFileWriter.CreateTempSiblingPath(target);
        string second = AtomicFileWriter.CreateTempSiblingPath(target);

        Assert.Equal(tempDir, Path.GetDirectoryName(first));
        Assert.StartsWith(target + ".", first, StringComparison.Ordinal);
        Assert.EndsWith(AtomicFileWriter.TempFileExtension, first, StringComparison.Ordinal);
        Assert.NotEqual(first, second);
    }

    [Fact]
    public void RecoverDeleteTombstones_StagingAndRollbackDirs_CleansStagingOnly()
    {
        using var rootTemp = new TempDirectory("msm-tombstones-");
        string root = rootTemp.FullName;
        string createStaging = Path.Combine(root, $"{ServerDefaults.InternalPrefix}create-staging-123");
        string importStaging = Path.Combine(root, $"{ServerDefaults.InternalPrefix}import-staging-456");
        string restoreStaging = Path.Combine(root, $"{ServerDefaults.InternalPrefix}restore-staging-789");
        string restoreRollback = Path.Combine(root, $"{ServerDefaults.InternalPrefix}restore-rollback-abc");
        string restorePreservedLogs = Path.Combine(root, $"{ServerDefaults.InternalPrefix}restore-preserved-logs-def");
        foreach (string dir in (string[])[createStaging, importStaging, restoreStaging, restoreRollback, restorePreservedLogs])
        {
            Directory.CreateDirectory(dir);
            File.WriteAllText(Path.Combine(dir, "marker.txt"), "data");
        }

        ServerTombstoneManager.RecoverDeleteTombstones(root, static _ => null);

        Assert.False(Directory.Exists(createStaging));
        Assert.False(Directory.Exists(importStaging));
        Assert.False(Directory.Exists(restoreStaging));
        Assert.True(Directory.Exists(restoreRollback));
        Assert.True(Directory.Exists(restorePreservedLogs));
    }

    [Fact]
    public void EnumerateBoundedTree_NestedTree_ReturnsFilesAndDirectories()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        Directory.CreateDirectory(Path.Combine(root, "nested"));
        File.WriteAllText(Path.Combine(root, "root.txt"), "root");
        File.WriteAllText(Path.Combine(root, "nested", "child.txt"), "child");

        var entries = SafeFileSystem.EnumerateBoundedTree(root).ToList();

        Assert.Contains(entries, static entry => entry.IsDirectory && entry.FullPath.EndsWith("nested", StringComparison.Ordinal));
        Assert.Contains(entries, static entry => !entry.IsDirectory && entry.FullPath.EndsWith("child.txt", StringComparison.Ordinal));
    }

    [Fact]
    public void DirectoryExists_DriveRoot_ReturnsTrue()
    {
        string driveRoot = Path.GetPathRoot(Path.GetTempPath())!;

        Assert.True(SafeFileSystem.DirectoryExists(driveRoot));
    }

    [Fact]
    public void ListBoundedDirectory_ExceedsEntryLimit_Throws()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        File.WriteAllText(Path.Combine(root, "one.txt"), "1");
        File.WriteAllText(Path.Combine(root, "two.txt"), "2");

        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.ListBoundedDirectory(root, maxEntries: 1));
    }

    [Fact]
    public void IsPathWithin_OutsidePath_ReturnsFalse()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        using var outsideTemp = new TempDirectory("msm-filesystem-");
        string outside = outsideTemp.FullName;
        Assert.True(SafeFileSystem.IsPathWithin(root, Path.Combine(root, "child.txt"), strict: false));
        Assert.False(SafeFileSystem.IsPathWithin(root, outside, strict: false));
    }

    [Fact]
    public void DeleteWithin_DirectoryWithReadOnlyFiles_Deletes()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        string targetDir = Path.Combine(root, "dirWithReadOnly");
        Directory.CreateDirectory(targetDir);
        string readOnlyFile = Path.Combine(targetDir, "readonly.txt");
        File.WriteAllText(readOnlyFile, "protected content");

        // 設為唯讀屬性
        File.SetAttributes(readOnlyFile, FileAttributes.ReadOnly);

        bool deleted = SafeFileSystem.DeleteWithin(root, targetDir);
        Assert.True(deleted);
        Assert.False(Directory.Exists(targetDir));
    }

    [Fact]
    public void DeleteWithin_NestedReadOnlyHiddenEntries_Deletes()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        string targetDir = Path.Combine(root, "outer");
        string nestedDir = Path.Combine(targetDir, "level1", "level2");
        Directory.CreateDirectory(nestedDir);
        string hiddenReadOnly = Path.Combine(nestedDir, "hidden.txt");
        string topReadOnly = Path.Combine(targetDir, "top.txt");
        File.WriteAllText(hiddenReadOnly, "hidden");
        File.WriteAllText(topReadOnly, "top");
        File.SetAttributes(hiddenReadOnly, FileAttributes.ReadOnly | FileAttributes.Hidden);
        File.SetAttributes(topReadOnly, FileAttributes.ReadOnly);
        File.SetAttributes(nestedDir, FileAttributes.Directory | FileAttributes.ReadOnly);

        bool deleted = SafeFileSystem.DeleteWithin(root, targetDir);

        Assert.True(deleted);
        Assert.False(Directory.Exists(targetDir));
    }

    [Fact]
    public void EnumerateBoundedTree_ExcludedDirectories_PrunesThem()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        string backupsDir = Path.Combine(root, "backups");
        Directory.CreateDirectory(backupsDir);
        File.WriteAllText(Path.Combine(root, "file.txt"), "normal file");
        File.WriteAllText(Path.Combine(backupsDir, "backup1.zip"), "large backup");
        File.WriteAllText(Path.Combine(backupsDir, "backup2.zip"), "large backup 2");

        var entries = SafeFileSystem.EnumerateBoundedTree(
            root,
            pruneDirectory: static (full, name) => string.Equals(name, "backups", StringComparison.OrdinalIgnoreCase))
            .ToList();

        Assert.Contains(entries, static e => !e.IsDirectory && e.FullPath.EndsWith("file.txt", StringComparison.Ordinal));
        Assert.DoesNotContain(entries, static e => e.FullPath.EndsWith("backup1.zip", StringComparison.Ordinal));
        Assert.DoesNotContain(entries, static e => e.FullPath.EndsWith("backup2.zip", StringComparison.Ordinal));
    }

    [Fact]
    public void EnumerateBoundedTree_PrunedEntries_DoNotCountTowardLimit()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        string backupsDir = Path.Combine(root, "backups");
        Directory.CreateDirectory(backupsDir);
        File.WriteAllText(Path.Combine(root, "keep1.txt"), "keep");
        File.WriteAllText(Path.Combine(root, "keep2.txt"), "keep");

        // 在 backups 目錄中塞入 10 個檔案
        for (int i = 0; i < 10; i++)
        {
            File.WriteAllText(Path.Combine(backupsDir, $"backup_{i}.zip"), "backup");
        }

        // 若剪枝 backups，只會走訪 2 個檔案 + 1 個資料夾（共 3 個項目），在 maxEntries: 4 下順利通過
        var prunedEntries = SafeFileSystem.EnumerateBoundedTree(
            root,
            maxEntries: 4,
            pruneDirectory: static (full, name) => string.Equals(name, "backups", StringComparison.OrdinalIgnoreCase))
            .ToList();

        Assert.Equal(3, prunedEntries.Count);

        // 若不剪枝，總共有 13 個項目，在 maxEntries: 4 下必定擲出 SafeFileSystemException
        Assert.Throws<SafeFileSystemException>(() =>
            SafeFileSystem.EnumerateBoundedTree(root, maxEntries: 4).ToList());
    }

    [Fact]
    public void CopyDirectoryTreeSafe_NestedTree_CopiesAll()
    {
        using var temp = new TempDirectory("msm-filesystem-");
        string source = temp.Combine("src");
        Directory.CreateDirectory(Path.Combine(source, "a", "b"));
        Directory.CreateDirectory(Path.Combine(source, "empty"));
        File.WriteAllText(Path.Combine(source, "top.txt"), "top");
        File.WriteAllText(Path.Combine(source, "a", "b", "deep.txt"), "deep");

        SafeFileSystem.CopyDirectoryTreeSafe(source, temp.Combine("dst"), TestContext.Current.CancellationToken);

        Assert.Equal("top", File.ReadAllText(temp.Combine("dst", "top.txt")));
        Assert.Equal("deep", File.ReadAllText(temp.Combine("dst", "a", "b", "deep.txt")));
        Assert.True(Directory.Exists(temp.Combine("dst", "empty")));
    }

    [Fact]
    public void CopyDirectoryTreeSafe_DestinationBehindJunction_Rejects()
    {
        using var temp = new TempDirectory("msm-filesystem-");
        string source = temp.Combine("src");
        string outside = temp.Combine("outside");
        Directory.CreateDirectory(source);
        Directory.CreateDirectory(outside);
        File.WriteAllText(Path.Combine(source, "file.txt"), "data");

        using var junction = new TestJunction(temp.Combine("link"), outside);

        Assert.Throws<SafeFileSystemException>(() =>
            SafeFileSystem.CopyDirectoryTreeSafe(source, temp.Combine("link", "dst"), TestContext.Current.CancellationToken));
        Assert.Empty(Directory.GetFileSystemEntries(outside));
    }

    [Fact]
    public void CopyDirectoryTreeSafe_JunctionInsideDestination_Rejects()
    {
        using var temp = new TempDirectory("msm-filesystem-");
        string source = temp.Combine("src");
        string destination = temp.Combine("dst");
        string outside = temp.Combine("outside");
        Directory.CreateDirectory(Path.Combine(source, "sub"));
        Directory.CreateDirectory(destination);
        Directory.CreateDirectory(outside);
        File.WriteAllText(Path.Combine(source, "sub", "file.txt"), "data");

        using var junction = new TestJunction(Path.Combine(destination, "sub"), outside);

        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.CopyDirectoryTreeSafe(source, destination, TestContext.Current.CancellationToken));
        Assert.Empty(Directory.GetFileSystemEntries(outside));
    }

    [Fact]
    public async Task ReadAllTextAsync_BomLimitAndMissingFile_HandlesEach()
    {
        using var temp = new TempDirectory("msm-filesystem-");
        string path = temp.Combine("text.txt");
        await File.WriteAllBytesAsync(path, [.. Encoding.UTF8.GetPreamble(), .. "內容"u8.ToArray()], TestContext.Current.CancellationToken);

        Assert.Equal("內容", await SafeFileSystem.ReadAllTextAsync(path, cancellationToken: TestContext.Current.CancellationToken));
        Assert.Equal("內容", SafeFileSystem.ReadAllText(path));
        Assert.Throws<IOException>(() => SafeFileSystem.ReadAllText(path, maxBytes: 2));
        Assert.Throws<FileNotFoundException>(() => SafeFileSystem.ReadAllText(temp.Combine("missing.txt")));
        await Assert.ThrowsAsync<IOException>(() => SafeFileSystem.ReadAllTextAsync(path, maxBytes: 2, cancellationToken: TestContext.Current.CancellationToken));
        await Assert.ThrowsAsync<FileNotFoundException>(() => SafeFileSystem.ReadAllTextAsync(temp.Combine("missing.txt"), cancellationToken: TestContext.Current.CancellationToken));
        await Assert.ThrowsAsync<FileNotFoundException>(() => SafeFileSystem.ReadAllTextAsync(temp.FullName, cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public void HasAnyFile_VariousDirectories_DetectsMatches()
    {
        using var rootTemp = new TempDirectory("msm-filesystem-");
        string root = rootTemp.FullName;
        string subDir = Path.Combine(root, "sub");
        Directory.CreateDirectory(subDir);
        File.WriteAllText(Path.Combine(subDir, "test.jar"), "dummy");

        Assert.False(SafeFileSystem.HasAnyFile(root, "*.jar", SearchOption.TopDirectoryOnly));
        Assert.True(SafeFileSystem.HasAnyFile(root, "*.jar", SearchOption.AllDirectories));
        Assert.False(SafeFileSystem.HasAnyFile(root, "*.zip", SearchOption.AllDirectories));
        Assert.False(SafeFileSystem.HasAnyFile(Path.Combine(root, "non_existent"), "*.jar"));
    }

    [Fact]
    public void MoveWithinAndDeleteWithin_OutsideRoot_Rejects()
    {
        using var tempDirTemp = new TempDirectory("msm-filesystem-");
        string tempDir = tempDirTemp.FullName;
        using var externalDirTemp = new TempDirectory("msm-filesystem-");
        string externalDir = externalDirTemp.FullName;
        string subFile = Path.Combine(tempDir, "inner.txt");
        File.WriteAllText(subFile, "test");

        string targetFile = Path.Combine(tempDir, "moved.txt");
        bool moveSuccess = SafeFileSystem.MoveWithin(tempDir, subFile, targetFile);
        Assert.True(moveSuccess);
        Assert.False(File.Exists(subFile));
        Assert.True(File.Exists(targetFile));

        // 嘗試移動到外部目錄應被拒絕
        string extTarget = Path.Combine(externalDir, "escaped.txt");
        bool invalidMove = SafeFileSystem.MoveWithin(tempDir, targetFile, extTarget);
        Assert.False(invalidMove);
        Assert.True(File.Exists(targetFile));

        // 嘗試刪除外部目錄檔案應被拒絕
        string extFile = Path.Combine(externalDir, "safe.txt");
        File.WriteAllText(extFile, "external");
        bool invalidDelete = SafeFileSystem.DeleteWithin(tempDir, extFile);
        Assert.False(invalidDelete);
        Assert.True(File.Exists(extFile));

        // 正常刪除內部檔案應成功
        bool deleteSuccess = SafeFileSystem.DeleteWithin(tempDir, targetFile);
        Assert.True(deleteSuccess);
        Assert.False(File.Exists(targetFile));
    }

    [Fact]
    public void OpenReadUnder_ValidOutsideAndReparse_EnforcesBoundary()
    {
        using var temp = new TempDirectory("msm-openreadunder-");
        string root = temp.Combine("root");
        string outside = temp.Combine("outside");
        Directory.CreateDirectory(root);
        Directory.CreateDirectory(outside);

        string insideFile = Path.Combine(root, "inside.txt");
        string outsideFile = Path.Combine(outside, "secret.txt");
        File.WriteAllText(insideFile, "hello-under");
        File.WriteAllText(outsideFile, "secret");

        using (var stream = SafeFileSystem.OpenReadUnder(root, "inside.txt"))
        using (var reader = new StreamReader(stream))
        {
            Assert.Equal("hello-under", reader.ReadToEnd());
        }

        // 完整路徑與上層穿越皆應拒絕
        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.OpenReadUnder(root, insideFile));
        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.OpenReadUnder(root, Path.Combine("..", "outside", "secret.txt")));

        using var junction = new TestJunction(Path.Combine(root, "linked"), outside);
        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.OpenReadUnder(root, Path.Combine("linked", "secret.txt")));
    }

    [Fact]
    public void OpenWriteUnderHandle_InsideRoot_WritesAndTruncatesCleanly()
    {
        using var temp = new TempDirectory("msm-handlewrite-");
        string root = temp.Combine("root");
        Directory.CreateDirectory(root);
        string canonicalRoot = SafeFileSystem.ResolveRealDirectoryPath(root);
        string target = Path.Combine(root, "data.txt");

        using (var first = SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, target))
        {
            first.Write("longer-initial-content"u8);
        }

        using (var second = SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, target))
        {
            second.Write("short"u8);
        }

        Assert.Equal("short", File.ReadAllText(target));
    }

    [Fact]
    public void OpenWriteUnderHandle_OutsideRootOrBehindJunction_RejectsWithoutModifyingExternalFile()
    {
        using var temp = new TempDirectory("msm-handlewrite-race-");
        string root = temp.Combine("root");
        string outside = temp.Combine("outside");
        Directory.CreateDirectory(root);
        Directory.CreateDirectory(outside);
        string canonicalRoot = SafeFileSystem.ResolveRealDirectoryPath(root);

        string externalExisting = Path.Combine(outside, "existing.txt");
        File.WriteAllText(externalExisting, "keep-me-intact");

        // 直接寫入根目錄外既有檔應被拒絕且不截斷原檔
        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, externalExisting));
        Assert.Equal("keep-me-intact", File.ReadAllText(externalExisting));

        // 經由 junction 指向外部時，不論既有檔或新檔皆應在建立／寫入前被控制代碼驗證阻擋
        using var junction = new TestJunction(Path.Combine(root, "escape"), outside);
        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, Path.Combine(root, "escape", "existing.txt")));
        Assert.Equal("keep-me-intact", File.ReadAllText(externalExisting));

        string externalNew = Path.Combine(outside, "should-not-exist.txt");
        Assert.Throws<SafeFileSystemException>(() => SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, Path.Combine(root, "escape", "should-not-exist.txt")));
        Assert.False(File.Exists(externalNew));
    }

    [Fact]
    public void OpenWriteUnderHandle_WithExpectedLength_PreallocatesAndTruncatesAccurately()
    {
        using var temp = new TempDirectory("msm-prealloc-");
        string root = temp.Combine("root");
        Directory.CreateDirectory(root);
        string canonicalRoot = SafeFileSystem.ResolveRealDirectoryPath(root);
        string target = Path.Combine(root, "sized.bin");

        using (var stream = SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, target, expectedLength: 4096))
        {
            Assert.Equal(4096, stream.Length);
            Assert.Equal(0, stream.Position);
            stream.Write("hello"u8);
            stream.SetLength(5);
        }

        Assert.Equal("hello", File.ReadAllText(target));
    }

    [Fact]
    public void ThrowWin32IoException_MapsStandardErrorsToTypedExceptions()
    {
        Assert.Throws<FileNotFoundException>(() => SafeFileSystem.ThrowWin32IoException(2, @"C:\missing.txt"));
        Assert.Throws<DirectoryNotFoundException>(() => SafeFileSystem.ThrowWin32IoException(3, @"C:\missing\dir"));
        Assert.Throws<UnauthorizedAccessException>(() => SafeFileSystem.ThrowWin32IoException(5, @"C:\denied.txt"));
        Assert.Throws<IOException>(() => SafeFileSystem.ThrowWin32IoException(32, @"C:\locked.txt"));
    }
}
