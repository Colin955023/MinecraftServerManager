using System.IO.Compression;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerBackupServiceTests : IDisposable
{
    private readonly TempDirectory _root = new("msm-backup-tests-");
    private readonly TempDirectory _external = new("msm-backup-ext-");
    private readonly string _testRoot;
    private readonly string _serverDir;
    private readonly string _externalBackupsDir;
    private readonly ServerBackupService _backupService;

    public ServerBackupServiceTests()
    {
        _testRoot = _root.FullName;
        _serverDir = Path.Combine(_testRoot, "TestServer");
        _externalBackupsDir = _external.FullName;
        Directory.CreateDirectory(_serverDir);

        File.WriteAllText(Path.Combine(_serverDir, "server.properties"), "motd=Initial Server");
        File.WriteAllText(Path.Combine(_serverDir, "world.txt"), "world-data");

        _backupService = new ServerBackupService(_testRoot, static () => 10, TimeProvider.System);
    }

    public void Dispose()
    {
        _root.Dispose();
        _external.Dispose();
    }

    [Fact]
    public async Task CreateBackupAsync_NoDestinationPath_Rejects()
    {
        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: null, cancellationToken: TestContext.Current.CancellationToken));

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: "   ", cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task CreateBackupAsync_ValidServer_IsListed()
    {
        var backup = (await _backupService.CreateBackupAsync(
            "TestServer", BackupMode.Offline,
            destinationPath: _externalBackupsDir,
            comment: "Test Backup 1",
            cancellationToken: TestContext.Current.CancellationToken)).Backup;

        Assert.NotNull(backup);
        Assert.True(File.Exists(backup.FullPath));
        Assert.True(backup.SizeBytes > 0);

        var list = await _backupService.ListBackupsAsync("TestServer", _externalBackupsDir, TestContext.Current.CancellationToken);
        var item = Assert.Single(list);
        Assert.Equal(backup.FileName, item.FileName);
    }

    [Fact]
    public async Task RestoreBackupAsync_ExistingFiles_Overwrites()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;

        // 修改原始檔案
        File.WriteAllText(Path.Combine(_serverDir, "server.properties"), "motd=Modified Content");
        File.Delete(Path.Combine(_serverDir, "world.txt"));

        bool restored = await _backupService.RestoreBackupAsync(
            "TestServer",
            backup.FileName,
            _externalBackupsDir,
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(restored);

        Assert.True(File.Exists(Path.Combine(_serverDir, "world.txt")));
        Assert.Equal("motd=Initial Server", File.ReadAllText(Path.Combine(_serverDir, "server.properties")));
    }

    [Fact]
    public async Task RestoreBackupAsync_ServerDirectoryMissingAndBackupCorrupt_RemovesCreatedDirectory()
    {
        Directory.CreateDirectory(_externalBackupsDir);
        string corruptName = "backup-TestServer-20260101-000000.zip";
        await File.WriteAllBytesAsync(Path.Combine(_externalBackupsDir, corruptName), [1, 2, 3, 4], TestContext.Current.CancellationToken);
        Directory.Delete(_serverDir, recursive: true);

        Assert.False(await _backupService.RestoreBackupAsync("TestServer", corruptName, _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.False(Directory.Exists(_serverDir));
    }

    [Fact]
    public async Task RestoreBackupAsync_ServerDirectoryMissing_RecreatesFromBackup()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        Directory.Delete(_serverDir, recursive: true);

        Assert.True(await _backupService.RestoreBackupAsync("TestServer", backup.FileName, _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("world-data", File.ReadAllText(Path.Combine(_serverDir, "world.txt")));
        Assert.Equal("motd=Initial Server", File.ReadAllText(Path.Combine(_serverDir, "server.properties")));
    }

    [Fact]
    public async Task RestoreBackupAsync_MissingBackupFile_DoesNotCreateServerDirectory()
    {
        Directory.Delete(_serverDir, recursive: true);

        Assert.False(await _backupService.RestoreBackupAsync("TestServer", "backup-TestServer-20260101-000000.zip", _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.False(Directory.Exists(_serverDir));
    }

    [Fact]
    public async Task RestoreBackupAsync_ForeignOrPathQualifiedName_Rejects()
    {
        string foreignFileName = "backup-OtherServer-20260101-120000.zip";
        string foreignPath = Path.Combine(_externalBackupsDir, foreignFileName);
        TestZip.Create(foreignPath, ("server.properties", "motd=Foreign Server"));
        string originalProperties = File.ReadAllText(Path.Combine(_serverDir, "server.properties"));

        Assert.False(await _backupService.RestoreBackupAsync(
            "TestServer",
            foreignFileName,
            _externalBackupsDir,
            cancellationToken: TestContext.Current.CancellationToken));
        Assert.False(await _backupService.RestoreBackupAsync(
            "TestServer",
            Path.Combine(_externalBackupsDir, foreignFileName),
            _externalBackupsDir,
            cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(originalProperties, File.ReadAllText(Path.Combine(_serverDir, "server.properties")));
    }

    [Fact]
    public async Task DeleteBackupAsync_ExistingBackup_Removes()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        Assert.True(File.Exists(backup.FullPath));

        bool deleted = await _backupService.DeleteBackupAsync("TestServer", backup.FileName, _externalBackupsDir, TestContext.Current.CancellationToken);
        Assert.True(deleted);
        Assert.False(File.Exists(backup.FullPath));

        var list = await _backupService.ListBackupsAsync("TestServer", _externalBackupsDir, TestContext.Current.CancellationToken);
        Assert.Empty(list);
    }

    [Fact]
    public async Task BackupOperations_ExternalDirectory_ListRestoreAndDelete()
    {
        using var extra = new TempDirectory("msm-extra-backups-");
        string extraDir = Path.Combine(extra.FullName, "backups");
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: extraDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        Assert.True(File.Exists(backup.FullPath));
        Assert.StartsWith(Path.GetFullPath(extraDir), backup.FullPath, StringComparison.OrdinalIgnoreCase);

        var listed = await _backupService.ListBackupsAsync("TestServer", extraDir, TestContext.Current.CancellationToken);
        var item = Assert.Single(listed);
        Assert.Equal(backup.FileName, item.FileName);

        File.WriteAllText(Path.Combine(_serverDir, "server.properties"), "motd=Modified Content");
        bool restored = await _backupService.RestoreBackupAsync("TestServer", backup.FileName, extraDir, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(restored);
        Assert.Equal("motd=Initial Server", File.ReadAllText(Path.Combine(_serverDir, "server.properties")));

        bool deleted = await _backupService.DeleteBackupAsync("TestServer", backup.FileName, extraDir, TestContext.Current.CancellationToken);
        Assert.True(deleted);
        Assert.False(File.Exists(backup.FullPath));
    }

    [Fact]
    public async Task CreateBackupAsync_DirectoryInsideServersRoot_Rejects()
    {
        string invalidDir = Path.Combine(_testRoot, "InvalidInsideBackupDir");
        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: invalidDir, cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task RestoreBackupAsync_LiveDiagnostics_Preserves()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;

        // 模擬伺服器運作後產生了當機報告與現場最新記錄檔
        string logsDir = Path.Combine(_serverDir, "logs");
        string crashDir = Path.Combine(_serverDir, "crash-reports");
        Directory.CreateDirectory(logsDir);
        Directory.CreateDirectory(crashDir);

        File.WriteAllText(Path.Combine(logsDir, "latest.log"), "Live latest log before disaster");
        File.WriteAllText(Path.Combine(crashDir, "crash-2026-09-24.txt"), "Live crash traceback");

        bool restored = await _backupService.RestoreBackupAsync(
            "TestServer",
            backup.FileName,
            _externalBackupsDir,
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(restored);

        // 驗證當機報告被妥善保留移回
        Assert.True(File.Exists(Path.Combine(crashDir, "crash-2026-09-24.txt")));
        Assert.Equal("Live crash traceback", File.ReadAllText(Path.Combine(crashDir, "crash-2026-09-24.txt")));

        // 備份建立於無 logs 時，現場記錄檔應原位保留（不產生 .pre-restore）
        Assert.Equal("Live latest log before disaster", File.ReadAllText(Path.Combine(logsDir, "latest.log")));
        Assert.False(File.Exists(Path.Combine(logsDir, "latest.log.pre-restore")));
        Assert.Equal("world-data", File.ReadAllText(Path.Combine(_serverDir, "world.txt")));
    }

    [Fact]
    public async Task RestoresBackup_WhenBackupContainsLatestLog_KeepsBothAsPreRestore()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;

        // 備份本身預設不含 logs；手動加入 logs/latest.log 模擬舊版備份，使其與現場記錄檔衝突
        string backupPath = Path.Combine(_externalBackupsDir, backup.FileName);
        using (var zipStream = new FileStream(backupPath, FileMode.Open, FileAccess.ReadWrite))
        using (var archive = new ZipArchive(zipStream, ZipArchiveMode.Update))
        using (var writer = new StreamWriter(archive.CreateEntry("logs/latest.log").Open()))
        {
            writer.Write("Log inside backup");
        }

        string logsDir = Path.Combine(_serverDir, "logs");
        Directory.CreateDirectory(logsDir);
        File.WriteAllText(Path.Combine(logsDir, "latest.log"), "Live latest log before disaster");

        Assert.True(await _backupService.RestoreBackupAsync("TestServer", backup.FileName, _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("Log inside backup", File.ReadAllText(Path.Combine(logsDir, "latest.log")));
        Assert.Equal("Live latest log before disaster", File.ReadAllText(Path.Combine(logsDir, "latest.log.pre-restore")));
    }

    [Fact]
    public async Task RestoresBackup_ClearsReadOnlyAttribute_SuccessfullyRestores()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;

        // 將既有檔案設為 ReadOnly 唯讀屬性，模擬鎖定情況
        string propsPath = Path.Combine(_serverDir, "server.properties");
        File.SetAttributes(propsPath, FileAttributes.ReadOnly);

        bool restored = await _backupService.RestoreBackupAsync(
            "TestServer",
            backup.FileName,
            _externalBackupsDir,
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(restored);

        // 還原後唯讀屬性應被清除且內容成功復原
        var attrs = File.GetAttributes(propsPath);
        Assert.False(attrs.HasFlag(FileAttributes.ReadOnly));
        Assert.Equal("motd=Initial Server", File.ReadAllText(propsPath));
    }

    [Fact]
    public async Task RestoreBackup_WhenMoveFailsMidway_RemovesMovedNewFilesAndRestoresOriginal()
    {
        // 備份內含 backups 資料夾，與伺服器保留的 backups 衝突，使搬入階段在 a-new.txt 之後失敗
        string zipPath = Path.Combine(_externalBackupsDir, "broken.zip");
        TestZip.Create(zipPath, ("a-new.txt", "new-data"), ("backups/new.txt", "new-nested"));

        string keptDir = Path.Combine(_serverDir, "backups");
        Directory.CreateDirectory(keptDir);
        File.WriteAllText(Path.Combine(keptDir, "old.txt"), "old-backup");

        bool restored = await _backupService.RestoreBackupAsync(
            "TestServer",
            "broken.zip",
            _externalBackupsDir,
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(restored);
        Assert.Equal("motd=Initial Server", File.ReadAllText(Path.Combine(_serverDir, "server.properties")));
        Assert.Equal("world-data", File.ReadAllText(Path.Combine(_serverDir, "world.txt")));
        Assert.False(File.Exists(Path.Combine(_serverDir, "a-new.txt")));
        Assert.Equal("old-backup", File.ReadAllText(Path.Combine(keptDir, "old.txt")));
        Assert.False(File.Exists(Path.Combine(keptDir, "new.txt")));
        Assert.Equal([_serverDir], Directory.GetDirectories(_testRoot));
    }

    [Fact]
    public async Task CreateBackupAsync_DiagnosticDirectories_Excludes()
    {
        // 建立伺服器診斷與記錄資料夾
        string logsDir = Path.Combine(_serverDir, "logs");
        string crashDir = Path.Combine(_serverDir, "crash-reports");
        string legacyBackupsDir = Path.Combine(_serverDir, "backups");
        Directory.CreateDirectory(logsDir);
        Directory.CreateDirectory(crashDir);
        Directory.CreateDirectory(legacyBackupsDir);

        File.WriteAllText(Path.Combine(logsDir, "latest.log"), "diagnostic log");
        File.WriteAllText(Path.Combine(crashDir, "crash.txt"), "crash report");
        File.WriteAllText(Path.Combine(legacyBackupsDir, "old-backup.zip"), "old zip");

        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        string backupFile = Path.Combine(_externalBackupsDir, backup.FileName);

        Assert.True(File.Exists(backupFile));

        using var archive = Infrastructure.FileSystem.SafeZipArchive.OpenRead(backupFile);
        var entryNames = archive.Entries.Select(static e => e.FullName).ToList();

        // 必須包含正常伺服器設定
        Assert.Contains(entryNames, static n => n.Equals("server.properties", StringComparison.OrdinalIgnoreCase));
        Assert.Contains(entryNames, static n => n.Equals("world.txt", StringComparison.OrdinalIgnoreCase));

        // 必須排除 logs、crash-reports 與舊版 backups
        Assert.DoesNotContain(entryNames, static n => n.StartsWith("logs/", StringComparison.OrdinalIgnoreCase) || n.StartsWith("logs\\", StringComparison.OrdinalIgnoreCase));
        Assert.DoesNotContain(entryNames, static n => n.StartsWith("crash-reports/", StringComparison.OrdinalIgnoreCase) || n.StartsWith("crash-reports\\", StringComparison.OrdinalIgnoreCase));
        Assert.DoesNotContain(entryNames, static n => n.StartsWith("backups/", StringComparison.OrdinalIgnoreCase) || n.StartsWith("backups\\", StringComparison.OrdinalIgnoreCase));
    }

    [Fact]
    public async Task CreateBackupAsync_LiveMode_SkipsLockedFilesAndSessionLock()
    {
        string worldDir = Path.Combine(_serverDir, "world");
        Directory.CreateDirectory(worldDir);
        File.WriteAllText(Path.Combine(worldDir, "session.lock"), "lock");
        File.WriteAllText(Path.Combine(worldDir, "level.dat"), "level");
        string lockedPath = Path.Combine(_serverDir, "plugin.db");
        File.WriteAllText(lockedPath, "db");

        ServerBackupResult result;
        using (new FileStream(lockedPath, FileMode.Open, FileAccess.ReadWrite, FileShare.None))
        using (new FileStream(Path.Combine(worldDir, "level.dat"), FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite))
        {
            result = await _backupService.CreateBackupAsync("TestServer", BackupMode.Live, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken);
        }

        Assert.Equal(["plugin.db"], result.SkippedFiles);
        using var archive = ZipFile.OpenRead(result.Backup.FullPath);
        var names = archive.Entries.Select(static e => e.FullName).ToList();
        Assert.Contains("world/level.dat", names);
        Assert.DoesNotContain("world/session.lock", names);
        Assert.DoesNotContain("plugin.db", names);
    }

    [Fact]
    public async Task CreateBackupAsync_NestedFoldersNamedLikeExcluded_Keeps()
    {
        string pluginBackups = Path.Combine(_serverDir, "plugins", "CoreProtect", "backups");
        string configLogs = Path.Combine(_serverDir, "config", "mod", "logs");
        Directory.CreateDirectory(pluginBackups);
        Directory.CreateDirectory(configLogs);
        File.WriteAllText(Path.Combine(pluginBackups, "data.db"), "plugin data");
        File.WriteAllText(Path.Combine(configLogs, "settings.json"), "{}");

        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;

        using var archive = Infrastructure.FileSystem.SafeZipArchive.OpenRead(Path.Combine(_externalBackupsDir, backup.FileName));
        var entryNames = archive.Entries.Select(static e => e.FullName.Replace('\\', '/')).ToList();
        Assert.Contains("plugins/CoreProtect/backups/data.db", entryNames, StringComparer.OrdinalIgnoreCase);
        Assert.Contains("config/mod/logs/settings.json", entryNames, StringComparer.OrdinalIgnoreCase);
    }

    [Theory]
    [InlineData("a", "backup-a-20260101-120000.zip", true)]
    [InlineData("a", "backup-a-20260101-120000-1a2b3c.zip", true)]
    [InlineData("a", "a-20260101-120000.zip", true)]
    [InlineData("a", "backup-a.zip", true)]
    [InlineData("a", "a.zip", true)]
    [InlineData("A", "backup-a-20260101-120000.zip", true)]
    [InlineData("a", "backup-a-b-20260101-120000.zip", false)]
    [InlineData("a", "a-b-20260101-120000.zip", false)]
    [InlineData("a", "backup-ab.zip", false)]
    [InlineData("a", "backup-a-20260101-120000.txt", false)]
    [InlineData("a", "backup-a-20260101-120000", false)]
    public void IsBackupFileFor_VariousNames_MatchesOnlyOwnTimestamped(string serverName, string fileName, bool expected) => Assert.Equal(expected, ServerBackupService.IsBackupFileFor(serverName, fileName));

    [Fact]
    public async Task RestoreBackupAsync_NestedDiagnostics_MergesAndStampsSnapshot()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        string backupPath = Path.Combine(_externalBackupsDir, backup.FileName);
        using (var zipStream = new FileStream(backupPath, FileMode.Open, FileAccess.ReadWrite))
        using (var archive = new ZipArchive(zipStream, ZipArchiveMode.Update))
        {
            using (var writer = new StreamWriter(archive.CreateEntry("logs/latest.log").Open()))
            {
                writer.Write("Log inside backup");
            }

            using var preRestore = new StreamWriter(archive.CreateEntry("logs/latest.log.pre-restore").Open());
            preRestore.Write("Old pre-restore");
        }

        string logsDir = Path.Combine(_serverDir, "logs");
        string nestedCrash = Path.Combine(_serverDir, "crash-reports", "mods");
        Directory.CreateDirectory(logsDir);
        Directory.CreateDirectory(nestedCrash);
        File.WriteAllText(Path.Combine(logsDir, "latest.log"), "Live log");
        File.WriteAllText(Path.Combine(nestedCrash, "nested.txt"), "Nested crash");

        Assert.True(await _backupService.RestoreBackupAsync("TestServer", backup.FileName, _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("Nested crash", File.ReadAllText(Path.Combine(nestedCrash, "nested.txt")));
        Assert.Equal("Old pre-restore", File.ReadAllText(Path.Combine(logsDir, "latest.log.pre-restore")));
        string stamped = Assert.Single(Directory.GetFiles(logsDir, "latest.log.pre-restore-*"));
        Assert.Equal("Live log", File.ReadAllText(stamped));
    }

    [Fact]
    public async Task DeleteBackupAsync_ForeignOrPathQualifiedName_Rejects()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        string foreign = Path.Combine(_externalBackupsDir, "backup-Other-20260101-120000.zip");
        File.WriteAllText(foreign, "other");

        Assert.False(await _backupService.DeleteBackupAsync("TestServer", "backup-Other-20260101-120000.zip", _externalBackupsDir, TestContext.Current.CancellationToken));
        Assert.False(await _backupService.DeleteBackupAsync("TestServer", $"..\\{backup.FileName}", _externalBackupsDir, TestContext.Current.CancellationToken));
        Assert.True(File.Exists(foreign));
        Assert.True(File.Exists(backup.FullPath));
    }

    [Theory]
    [InlineData("..")]
    [InlineData("TestServer\\..\\..")]
    [InlineData("a/b")]
    public async Task CreateBackupAsync_ServerOutsideRoot_Rejects(string serverName) =>
        await Assert.ThrowsAsync<ArgumentException>(() =>
            _backupService.CreateBackupAsync(serverName, BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

    [Fact]
    public async Task CreateBackupAsync_RetentionChanged_ReadsCurrentValue()
    {
        int retention = 3;
        var service = new ServerBackupService(_testRoot, () => retention, TimeProvider.System);

        for (int i = 0; i < 4; i++)
        {
            await service.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken);
        }

        Assert.Equal(3, (await service.ListBackupsAsync("TestServer", _externalBackupsDir, TestContext.Current.CancellationToken)).Count);

        retention = 1;
        await service.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Single(await service.ListBackupsAsync("TestServer", _externalBackupsDir, TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task CreateAndRestoreBackup_FullModdedStructureWithLibraries_PreservesAllImportantFiles()
    {
        string quiltLib = Path.Combine(_serverDir, "libraries", "org", "quiltmc", "quilt-loader", "0.29.2");
        string modsDir = Path.Combine(_serverDir, "mods");
        string worldDir = Path.Combine(_serverDir, "world");
        Directory.CreateDirectory(quiltLib);
        Directory.CreateDirectory(modsDir);
        Directory.CreateDirectory(worldDir);

        File.WriteAllText(Path.Combine(_serverDir, "quilt-server-launch.jar"), "launch-jar");
        File.WriteAllText(Path.Combine(_serverDir, "server.jar"), "vanilla-jar");
        File.WriteAllText(Path.Combine(_serverDir, "eula.txt"), "eula=true");
        File.WriteAllText(Path.Combine(_serverDir, "start_server.bat"), "@echo off");
        File.WriteAllText(Path.Combine(quiltLib, "quilt-loader-0.29.2.jar"), "loader-jar");
        File.WriteAllText(Path.Combine(modsDir, "qsl.jar"), "mod-jar");
        File.WriteAllText(Path.Combine(worldDir, "level.dat"), "world-data");

        var integrity = new ServerIntegrityService();
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;

        var archiveCheck = await integrity.CheckArchiveImportantFilesAsync(backup.FullPath, LoaderKind.Quilt, TestContext.Current.CancellationToken);
        Assert.False(archiveCheck.HasMissing);

        // 破壞伺服器目錄重要檔案（移除 libraries 與啟動 JAR）後還原
        Directory.Delete(Path.Combine(_serverDir, "libraries"), recursive: true);
        File.Delete(Path.Combine(_serverDir, "quilt-server-launch.jar"));
        File.Delete(Path.Combine(_serverDir, "eula.txt"));

        Assert.True(await _backupService.RestoreBackupAsync("TestServer", backup.FileName, _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken));

        var diskCheck = await integrity.CheckImportantFilesAsync(_serverDir, LoaderKind.Quilt, TestContext.Current.CancellationToken);
        Assert.False(diskCheck.HasMissing);
        Assert.Equal("loader-jar", File.ReadAllText(Path.Combine(quiltLib, "quilt-loader-0.29.2.jar")));
        Assert.Equal("mod-jar", File.ReadAllText(Path.Combine(modsDir, "qsl.jar")));
        Assert.Equal("world-data", File.ReadAllText(Path.Combine(worldDir, "level.dat")));
        Assert.Equal("@echo off", File.ReadAllText(Path.Combine(_serverDir, "start_server.bat")));
    }

    [Fact]
    public async Task RestoreBackupAsync_ArchiveContainingLegacyBackupsDir_SkipsAndPreservesExistingBackups()
    {
        var backup = (await _backupService.CreateBackupAsync("TestServer", BackupMode.Offline, destinationPath: _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken)).Backup;
        string backupPath = Path.Combine(_externalBackupsDir, backup.FileName);
        using (var zipStream = new FileStream(backupPath, FileMode.Open, FileAccess.ReadWrite))
        using (var archive = new ZipArchive(zipStream, ZipArchiveMode.Update))
        {
            using var writer = new StreamWriter(archive.CreateEntry("backups/old-from-archive.zip").Open());
            writer.Write("archived-backup");
        }

        string existingBackupsDir = Path.Combine(_serverDir, "backups");
        Directory.CreateDirectory(existingBackupsDir);
        File.WriteAllText(Path.Combine(existingBackupsDir, "keep-me.zip"), "live-backup");

        bool restored = await _backupService.RestoreBackupAsync("TestServer", backup.FileName, _externalBackupsDir, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(restored);
        Assert.Equal("live-backup", File.ReadAllText(Path.Combine(existingBackupsDir, "keep-me.zip")));
        Assert.False(File.Exists(Path.Combine(existingBackupsDir, "old-from-archive.zip")));
    }
}
