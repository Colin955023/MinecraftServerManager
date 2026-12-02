using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>同載入器核心一鍵升級工作流程：停機檢查、強制備份、舊核心暫存、安裝、腳本同步與失敗回復</summary>
public sealed class ServerUpgradeWorkflow : IServerUpgradeService
{
    private const string UpgradeBackupDirName = ".upgrade-old";
    private const string LegacyVanillaPrefix = "minecraft_server";
    private const string ScriptCopyDirName = ".scripts";

    /// <summary>升級會改寫、回復時需還原的受管腳本</summary>
    private static readonly string[] ManagedScriptNames = [ServerDefaults.StartServerBatFileName, ServerDefaults.UserJvmArgsFileName];

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerUpgradeWorkflow));

    private readonly IServerManager _serverManager;
    private readonly IServerBackupService _backupService;
    private readonly ILoaderInstallerService _loaderInstaller;
    private readonly IJavaRuntimeDetector _javaDetector;
    private readonly IMinecraftJavaRequirementService _javaRequirementService;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly IServerIntegrityService _integrityService;
    private readonly KeyedAsyncLock _upgradeLocks = new(StringComparer.OrdinalIgnoreCase);

    public ServerUpgradeWorkflow(
        IServerManager serverManager,
        IServerBackupService backupService,
        ILoaderInstallerService loaderInstaller,
        IJavaRuntimeDetector javaDetector,
        IMinecraftJavaRequirementService javaRequirementService,
        IServerRuntimeHost runtimeHost,
        IServerIntegrityService integrityService)
    {
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(loaderInstaller);
        ArgumentNullException.ThrowIfNull(javaDetector);
        ArgumentNullException.ThrowIfNull(javaRequirementService);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(integrityService);

        _serverManager = serverManager;
        _backupService = backupService;
        _loaderInstaller = loaderInstaller;
        _javaDetector = javaDetector;
        _javaRequirementService = javaRequirementService;
        _runtimeHost = runtimeHost;
        _integrityService = integrityService;
    }

    public async Task<ServerUpgradeResult> UpgradeServerAsync(
        string serverName,
        MinecraftVersion targetMinecraftVersion,
        string targetLoaderVersion,
        Func<ServerConfig, string, CancellationToken, Task<bool>> verifyStartupAsync,
        IProgress<ServerUpgradeProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentNullException.ThrowIfNull(verifyStartupAsync);
        if (!targetMinecraftVersion.IsValid)
        {
            return new ServerUpgradeResult(false, "目標 Minecraft 版本無效");
        }

        cancellationToken.ThrowIfCancellationRequested();

        // 序列化同一伺服器的核心升級作業
        using var upgradeLock = await _upgradeLocks.AcquireAsync(serverName, cancellationToken).ConfigureAwait(false);

        // 1. 確認伺服器已停止
        if (_runtimeHost.IsRunning(serverName))
        {
            return new ServerUpgradeResult(false, $"伺服器「{serverName}」正在執行中，請先停止伺服器後再升級核心");
        }

        ServerConfig? config = await _serverManager.GetServerAsync(serverName, cancellationToken).ConfigureAwait(false);
        if (config is null)
        {
            return new ServerUpgradeResult(false, $"找不到伺服器：{serverName}");
        }

        string effectiveLoaderVersion = config.LoaderType == LoaderKind.Vanilla
            ? targetMinecraftVersion.Value
            : (targetLoaderVersion ?? string.Empty).Trim();

        if (ServerUpgradePolicy.ValidateUpgradeTarget(
                config.LoaderType,
                config.MinecraftVersion.Value,
                config.LoaderVersion,
                targetMinecraftVersion.Value,
                effectiveLoaderVersion) is { } validationError)
        {
            return new ServerUpgradeResult(false, validationError);
        }

        if (string.IsNullOrWhiteSpace(config.BackupPath))
        {
            return new ServerUpgradeResult(false, "升級核心前必須先建立備份，請先為伺服器設定外部備份資料夾");
        }

        if (await _backupService.ValidateBackupDestinationAsync(config.BackupPath, cancellationToken).ConfigureAwait(false) is { } backupPathError)
        {
            return new ServerUpgradeResult(false, $"外部備份路徑無效：{backupPathError}");
        }

        if (!SafeFileSystem.DirectoryExists(config.Path))
        {
            return new ServerUpgradeResult(false, $"找不到伺服器目錄：{config.Path}");
        }

        // 上次回復失敗時 .upgrade-old 保留舊核心，不可自動覆蓋
        if (SafeFileSystem.DirectoryExists(Path.Combine(config.Path, UpgradeBackupDirName)))
        {
            return new ServerUpgradeResult(false, $"伺服器目錄內仍有上次升級留下的「{UpgradeBackupDirName}」資料夾（可能含舊核心），請確認或移走後再升級");
        }

        progress?.Report(new ServerUpgradeProgressReport(5, "正在確認目標版本所需的 Java 環境..."));

        var (resolvedJava, requiredMajor) = await ServerSetupHelpers.ResolveRequiredJavaAsync(
            _javaDetector, _javaRequirementService, config.JavaPath, targetMinecraftVersion.Value, cancellationToken).ConfigureAwait(false);
        if (resolvedJava is null)
        {
            return new ServerUpgradeResult(false, $"本機找不到符合 Minecraft {targetMinecraftVersion.Value} 所需的 Java {requiredMajor}，請先安裝後再升級");
        }

        // 2. 強制建立升級前備份；備份失敗直接中止
        progress?.Report(new ServerUpgradeProgressReport(10, "正在建立升級前安全備份..."));
        ServerBackupInfo preUpgradeBackup;
        try
        {
            string destinationPath = await _backupService.PrepareBackupFilePathAsync(serverName, config.BackupPath, cancellationToken).ConfigureAwait(false);
            var backupProgress = progress is null ? null : new SynchronousProgress<ServerBackupProgressReport>(bp =>
            {
                int pct = ProgressMapping.Map(bp.PercentCompleted, 100, 10, 38);
                progress.Report(new ServerUpgradeProgressReport(pct, $"正在建立升級前備份（{bp.PercentCompleted}%）..."));
            });
            string comment = $"核心升級前自動備份 ({config.MinecraftVersion.Value}/{config.LoaderVersion} -> {targetMinecraftVersion.Value}/{effectiveLoaderVersion})";
            ServerBackupResult backupResult = await _backupService.CreateBackupAsync(
                serverName,
                BackupMode.Offline,
                destinationPath,
                comment,
                backupProgress,
                cancellationToken).ConfigureAwait(false);
            preUpgradeBackup = backupResult.Backup;
            Logger.Information("伺服器「{Name}」升級前備份完成：{File}", serverName, preUpgradeBackup.FileName);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("使用者取消了伺服器「{Name}」的升級前備份", serverName);
            throw;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "伺服器「{Name}」升級前備份失敗，已中止核心升級", serverName);
            return new ServerUpgradeResult(false, $"升級前建立備份失敗，已中止升級：{ex.Message}");
        }

        // 備份期間伺服器可能被啟動，進入核心替換前二次確認已停止
        if (_runtimeHost.IsRunning(serverName))
        {
            Logger.Warning("伺服器「{Name}」在升級前備份期間已啟動，已中止核心升級", serverName);
            return new ServerUpgradeResult(false, $"伺服器「{serverName}」在備份期間已啟動，已中止核心升級（升級前備份已保留）", PreUpgradeBackup: preUpgradeBackup);
        }

        string stableServerDir = SafeFileSystem.ResolveStableDirectory(config.Path);
        string oldCoreDir = Path.Combine(stableServerDir, UpgradeBackupDirName);
        var originalCoreNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        try
        {
            // 3. 清除舊核心至 .upgrade-old/（world/、mods/、plugins/、設定檔完全不動）；受管腳本另存複本供回復
            progress?.Report(new ServerUpgradeProgressReport(40, "正在暫存舊核心檔案..."));
            await Task.Run(() => StageOldCoreFiles(stableServerDir, oldCoreDir, config.LoaderType, originalCoreNames), cancellationToken).ConfigureAwait(false);

            // 4. 呼叫 InstallLoaderAsync 安裝新版本
            progress?.Report(new ServerUpgradeProgressReport(45, $"正在安裝 {config.LoaderType} {effectiveLoaderVersion}..."));
            var installProgress = ServerSetupHelpers.CreateMonotonicLoaderProgress(
                progress,
                startPercent: 45,
                endPercent: 88,
                static (mapped, msg) => new ServerUpgradeProgressReport(mapped, msg));

            await _loaderInstaller.InstallLoaderAsync(
                config.LoaderType,
                targetMinecraftVersion.Value,
                effectiveLoaderVersion,
                stableServerDir,
                resolvedJava.ExecutablePath,
                installProgress,
                cancellationToken).ConfigureAwait(false);

            // 5. 更新設定並重新產生受管啟動腳本
            progress?.Report(new ServerUpgradeProgressReport(90, "正在更新伺服器設定與啟動腳本..."));
            string launchTarget = ServerLaunchTargetResolver.ResolveLaunchTarget(stableServerDir, config.LoaderType);
            if (string.IsNullOrWhiteSpace(launchTarget))
            {
                throw new InvalidOperationException("找不到新版核心的啟動 JAR 或參數檔案");
            }

            ServerConfig updatedConfig = config
                .WithMinecraftVersion(targetMinecraftVersion)
                .WithLoaderVersion(effectiveLoaderVersion);

            // 自訂 Java 不符新版需求時改用自動偵測，避免設定與腳本使用不同 Java
            if (!string.IsNullOrWhiteSpace(config.JavaPath)
                && !string.Equals(config.JavaPath, resolvedJava.ExecutablePath, StringComparison.OrdinalIgnoreCase))
            {
                Logger.Warning("伺服器「{Name}」自訂 Java {JavaPath} 不符新版需求，改為自動偵測", serverName, config.JavaPath);
                updatedConfig = updatedConfig.WithJavaPath(string.Empty);
            }

            ServerSetupHelpers.FinalizeLaunchScripts(
                stableServerDir,
                launchTarget,
                updatedConfig.MemoryMaxMb,
                updatedConfig.MemoryMinMb,
                resolvedJava.ExecutablePath,
                updatedConfig.JvmArgs,
                updatedConfig.LoaderType,
                resolvedJava.MajorVersion);

            ServerOperationResult updateResult = await _serverManager.UpdateServerAsync(updatedConfig, cancellationToken).ConfigureAwait(false);
            if (!updateResult.Success)
            {
                throw new InvalidOperationException($"寫回伺服器設定失敗：{updateResult.Message}");
            }

            // 5.5 檢查新版核心與函式庫結構完整
            progress?.Report(new ServerUpgradeProgressReport(92, "正在檢查新版核心結構完整性..."));
            ServerIntegrityResult integrity = await _integrityService.CheckImportantFilesAsync(stableServerDir, updatedConfig.LoaderType, cancellationToken).ConfigureAwait(false);
            if (integrity.HasMissing)
            {
                throw new InvalidOperationException($"新版核心結構不完整，缺少重要檔案：{string.Join("、", integrity.MissingFiles)}");
            }

            // 6. 比照初始化流程實際啟動伺服器驗證，確認就緒且正常結束才算升級完成
            progress?.Report(new ServerUpgradeProgressReport(94, "正在啟動伺服器驗證新版核心..."));
            bool startupVerified = await verifyStartupAsync(updatedConfig, resolvedJava.ExecutablePath, cancellationToken).ConfigureAwait(false);
            if (!startupVerified)
            {
                throw new InvalidOperationException("升級後伺服器啟動驗證未通過（啟動失敗或已中斷）");
            }

            // 7. 成功後刪除 .upgrade-old/
            progress?.Report(new ServerUpgradeProgressReport(97, "正在清理舊核心暫存檔案..."));
            if (!SafeFileSystem.DeleteWithin(stableServerDir, oldCoreDir))
            {
                Logger.Warning("伺服器「{Name}」升級完成，但無法移除舊核心暫存目錄 {OldCoreDir}，請手動移除", serverName, oldCoreDir);
            }

            progress?.Report(new ServerUpgradeProgressReport(100, "核心升級完成！"));
            Logger.Information("伺服器「{Name}」核心已升級至 MC {Mc} / {Loader} {LoaderVer}", serverName, targetMinecraftVersion.Value, config.LoaderType, effectiveLoaderVersion);
            return new ServerUpgradeResult(true, $"已成功將伺服器「{serverName}」升級至 {targetMinecraftVersion.Value}（{config.LoaderType} {effectiveLoaderVersion}）", updatedConfig, preUpgradeBackup);
        }
        catch (OperationCanceledException)
        {
            Logger.Warning("伺服器「{Name}」核心升級已取消，正在回復舊核心", serverName);
            await EnsureStoppedBeforeRollbackAsync(serverName).ConfigureAwait(false);
            await RollbackAsync(serverName, stableServerDir, oldCoreDir, config, originalCoreNames).ConfigureAwait(false);
            throw;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "伺服器「{Name}」核心升級失敗，正在回復舊核心", serverName);
            await EnsureStoppedBeforeRollbackAsync(serverName).ConfigureAwait(false);
            bool restored = await RollbackAsync(serverName, stableServerDir, oldCoreDir, config, originalCoreNames).ConfigureAwait(false);
            string message = restored
                ? $"核心升級失敗，已回復舊核心檔案：{ex.Message}"
                : $"核心升級失敗且無法完整回復，舊核心保留於「{UpgradeBackupDirName}」，請從升級前備份還原：{ex.Message}";
            return new ServerUpgradeResult(false, message, PreUpgradeBackup: preUpgradeBackup);
        }
    }

    /// <summary>驗證失敗或取消前確認伺服器已停止，避免執行中行程鎖定檔案影響回復</summary>
    private async Task EnsureStoppedBeforeRollbackAsync(string serverName)
    {
        if (!_runtimeHost.IsRunning(serverName))
        {
            return;
        }

        try
        {
            await _runtimeHost.GetRuntime(serverName).StopAsync(TimeSpan.FromSeconds(10), CancellationToken.None).ConfigureAwait(false);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "升級失敗回復前停止伺服器「{Name}」時發生例外", serverName);
        }
    }

    /// <summary>回復舊核心、受管腳本與原設定；回傳是否完整回復</summary>
    private async Task<bool> RollbackAsync(string serverName, string stableServerDir, string oldCoreDir, ServerConfig originalConfig, IReadOnlySet<string> originalCoreNames)
    {
        bool restored = RollbackOldCoreFiles(stableServerDir, oldCoreDir, originalConfig.LoaderType, originalCoreNames);
        try
        {
            ServerOperationResult revert = await _serverManager.UpdateServerAsync(originalConfig, CancellationToken.None).ConfigureAwait(false);
            if (!revert.Success)
            {
                Logger.Warning("伺服器「{Name}」回復原設定失敗：{Message}", serverName, revert.Message);
                restored = false;
            }
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "伺服器「{Name}」回復原設定時發生例外", serverName);
            restored = false;
        }

        return restored;
    }

    /// <summary>將舊核心檔案與 libraries/ 逐項移至 .upgrade-old/，受管腳本另存複本；不碰 world/、mods/、plugins/ 與設定檔</summary>
    private static void StageOldCoreFiles(string stableServerDir, string oldCoreDir, LoaderKind loader, HashSet<string> originalCoreNames)
    {
        var entries = SafeFileSystem.ListBoundedDirectory(stableServerDir, rejectReparse: true);
        foreach (var entry in entries)
        {
            string name = Path.GetFileName(entry.FullPath);
            if (IsCoreArtifactEntry(name, entry.IsDirectory, loader))
            {
                originalCoreNames.Add(name);
            }
        }

        SafeFileSystem.CreateDirectory(oldCoreDir);
        string scriptCopyDir = Path.Combine(oldCoreDir, ScriptCopyDirName);
        foreach (string scriptName in ManagedScriptNames)
        {
            string script = Path.Combine(stableServerDir, scriptName);
            if (SafeFileSystem.FileExists(script))
            {
                SafeFileSystem.CopyFile(script, Path.Combine(scriptCopyDir, scriptName), overwrite: true);
            }
        }

        foreach (string name in originalCoreNames)
        {
            MoveOrThrow(stableServerDir, Path.Combine(stableServerDir, name), Path.Combine(oldCoreDir, name));
        }
    }

    /// <summary>移除新版半成品核心，將 .upgrade-old/ 內已暫存項目與受管腳本移回；全部成功才刪除 .upgrade-old/</summary>
    private static bool RollbackOldCoreFiles(string stableServerDir, string oldCoreDir, LoaderKind loader, IReadOnlySet<string> originalCoreNames)
    {
        if (!SafeFileSystem.DirectoryExists(oldCoreDir))
        {
            return true;
        }

        try
        {
            var staged = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var entry in SafeFileSystem.ListBoundedDirectory(oldCoreDir, rejectReparse: true))
            {
                string name = Path.GetFileName(entry.FullPath);
                if (!string.Equals(name, ScriptCopyDirName, StringComparison.Ordinal))
                {
                    staged.Add(name);
                }
            }

            // 只刪新安裝寫出的項目與將被移回者；尚未暫存的舊項目原地保留
            bool allDeleted = true;
            foreach (var entry in SafeFileSystem.ListBoundedDirectory(stableServerDir, rejectReparse: false))
            {
                string name = Path.GetFileName(entry.FullPath);
                if (IsCoreArtifactEntry(name, entry.IsDirectory, loader) && (staged.Contains(name) || !originalCoreNames.Contains(name)))
                {
                    if (!SafeFileSystem.DeleteWithin(stableServerDir, entry.FullPath))
                    {
                        Logger.Warning("回復舊核心時無法移除新版殘留項目：{Path}", entry.FullPath);
                        allDeleted = false;
                    }
                }
            }

            foreach (string name in staged)
            {
                MoveOrThrow(stableServerDir, Path.Combine(oldCoreDir, name), Path.Combine(stableServerDir, name));
            }

            string scriptCopyDir = Path.Combine(oldCoreDir, ScriptCopyDirName);
            foreach (string scriptName in ManagedScriptNames)
            {
                string copy = Path.Combine(scriptCopyDir, scriptName);
                if (SafeFileSystem.FileExists(copy))
                {
                    SafeFileSystem.CopyFile(copy, Path.Combine(stableServerDir, scriptName), overwrite: true);
                }
            }

            if (!SafeFileSystem.DeleteWithin(stableServerDir, oldCoreDir))
            {
                Logger.Warning("回復舊核心時無法移除暫存目錄：{OldCoreDir}", oldCoreDir);
                return false;
            }

            return allDeleted;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "回復舊核心檔案時發生錯誤，舊核心保留於 {OldCoreDir}", oldCoreDir);
            return false;
        }
    }

    private static void MoveOrThrow(string stableServerDir, string source, string destination)
    {
        if (!SafeFileSystem.MoveWithin(stableServerDir, source, destination))
        {
            throw new IOException($"無法移動「{source}」至「{destination}」");
        }
    }

    private static bool IsCoreArtifactEntry(string name, bool isDirectory, LoaderKind loader)
    {
        if (isDirectory)
        {
            return string.Equals(name, ServerDefaults.LibrariesDirectoryName, StringComparison.OrdinalIgnoreCase);
        }

        if (string.Equals(name, ServerDefaults.ServerJarFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(name, ServerDefaults.RunBatFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(name, ServerDefaults.RunShFileName, StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        if (!ModHelpers.IsJarFileName(name))
        {
            return false;
        }

        return LoaderLayout.For(loader).IsLaunchJarName(name)
            || name.StartsWith(LegacyVanillaPrefix, StringComparison.OrdinalIgnoreCase);
    }
}
