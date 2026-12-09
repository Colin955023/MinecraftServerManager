using System.Globalization;
using System.Text;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>待安裝模組佇列項目</summary>
public sealed class ModInstallQueueItem
{
    public string ProjectId { get; set; } = string.Empty;

    public string Title { get; set; } = string.Empty;

    public string VersionNumber { get; set; } = string.Empty;

    public string? CurrentVersion { get; set; }

    public string FileName { get; set; } = string.Empty;

    public string? OldFileName { get; set; }

    public string DownloadUrl { get; set; } = string.Empty;

    public string? ExpectedHash { get; set; }

    public string HashAlgorithm { get; set; } = HashAlgorithmNames.Sha512;

    public IReadOnlyList<string> Dependencies { get; set; } = (string[])[];

    public ModInstallAction Action { get; set; } = ModInstallAction.Install;

    public string ActionText => Action == ModInstallAction.Update ? "更新" : "安裝";

    public string VersionDisplay => Action == ModInstallAction.Update && !string.IsNullOrWhiteSpace(CurrentVersion)
        ? $"{CurrentVersion} ➔ {VersionNumber}"
        : VersionNumber;

    public string Reason { get; set; } = "全新安裝";

    public bool PreserveDisabledState { get; set; }
}

/// <summary>模組頁：版本挑選、安裝佇列、相依解析與批次安裝</summary>
public sealed partial class ModInstallQueueViewModel : ModQueueWorkflowViewModelBase, IDisposable
{
    private const string EmptyQueueHint = "安裝清單為空";

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ModInstallQueueViewModel));
    private readonly IDialogService _dialogs;
    private readonly IModDependencyPlanner _dependencyPlanner;
    private readonly IModrinthClient _modrinthClient;
    private bool _disposed;

    public ModInstallQueueViewModel(
        ModsContext context,
        IModDependencyPlanner dependencyPlanner,
        IModFileService modFileService,
        IDialogService dialogs,
        INotificationService notifications,
        IProgressService progress,
        IModManager modManager,
        IModrinthClient modrinthClient,
        IServerRuntimeHost runtimeHost)
        : base(context, modFileService, notifications, progress, modManager, runtimeHost)
    {
        ArgumentNullException.ThrowIfNull(dependencyPlanner);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(modrinthClient);
        _dependencyPlanner = dependencyPlanner;
        _dialogs = dialogs;
        _modrinthClient = modrinthClient;
        _context.ServerChanged += OnServerChanged;
    }

    [ObservableProperty]
    public partial string InstallQueueHint { get; set; } = EmptyQueueHint;

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(InstallQueuedModsCommand), nameof(ClearInstallQueueCommand), nameof(ViewInstallQueueCommand))]
    public partial bool IsInstalling { get; private set; }

    /// <summary>待安裝模組佇列（切換伺服器時清空）</summary>
    public BulkObservableCollection<ModInstallQueueItem> InstallQueue { get; } = [];

    private bool CanModifyQueue => !IsInstalling;

    /// <summary>開啟版本選擇對話方塊，將選定版本與必要相依模組加入安裝清單</summary>
    public async Task PickVersionAndQueueAsync(OnlineModRowItem? mod)
    {
        if (mod is null)
        {
            return;
        }

        // 偵測伺服器端環境相容性，防範純用戶端模組造成伺服器當機
        string term = _context.ContentTerm;
        if (string.Equals(mod.ServerSide, "unsupported", StringComparison.OrdinalIgnoreCase)
            && !await _dialogs.ConfirmAsync(
                $"{term}「{mod.Title}」在 Modrinth 標記為純用戶端專案（server_side: unsupported），在伺服器端執行可能引發當機！\n\n是否仍要強行挑選版本並加入安裝清單？",
                "伺服器端環境不相容警告",
                UiMessageLevel.Warning))
        {
            return;
        }

        ServerConfig? server = _context.Server;
        using var pickerVm = new ModVersionPickerViewModel(
            _modrinthClient,
            mod.Id,
            mod.Title,
            _context.LoaderType,
            _context.MinecraftVersion);

        if (await _dialogs.ShowModVersionPickerAsync(pickerVm) != true || pickerVm.QueuedVersion is not { } chosen)
        {
            return;
        }

        // 挑選期間伺服器已切換（清單已清空）：選到的版本屬於原伺服器，不加入佇列
        if (!string.Equals(_context.Server?.Name.Value, server?.Name.Value, StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        if (!ContainsFile(chosen.FileName))
        {
            InstallQueue.Add(new ModInstallQueueItem
            {
                ProjectId = mod.Id,
                Title = mod.Title,
                VersionNumber = chosen.VersionNumber,
                FileName = chosen.FileName,
                DownloadUrl = chosen.DownloadUrl,
                ExpectedHash = chosen.ExpectedHash,
                HashAlgorithm = chosen.HashAlgorithm,
                Dependencies = chosen.Dependencies
            });
        }

        if (server is not null && chosen.Dependencies.Count > 0)
        {
            await QueueMissingDependenciesAsync(mod.Title, mod.Id, chosen.Dependencies, server);
        }

        UpdateInstallQueueHint();

        if (pickerVm.InstallImmediately)
        {
            await InstallQueuedModsAsync();
        }
    }

    private bool ContainsFile(string? fileName) =>
        InstallQueue.Any(q => string.Equals(q.FileName, fileName, StringComparison.OrdinalIgnoreCase));

    private async Task QueueMissingDependenciesAsync(string modTitle, string rootProjectId, IReadOnlyList<string> dependencyIds, ServerConfig server)
    {
        string term = LoaderKinds.ContentTerm(server.LoaderType);
        try
        {
            var installed = await _modManager.GetModsAsync(server.Path, loader: server.LoaderType);
            InstalledModSnapshot installedSnapshot = _dependencyPlanner.CreateInstalledSnapshot(installed);
            var rawDeps = dependencyIds
                .Select(static d => new OnlineModDependency(d, ModDependencyType.Required))
                .ToList();

            var plans = await _dependencyPlanner.ResolveDependenciesRecursivelyAsync(
                rawDeps,
                server.MinecraftVersion.Value,
                server.LoaderType,
                installedSnapshot,
                rootProjectId);

            var toAdd = plans
                .Where(plan => plan.TargetVersion.PrimaryFile is { } pf && !ContainsFile(pf.FileName))
                .ToList();

            if (toAdd.Count == 0)
            {
                return;
            }

            if (!await _dialogs.ConfirmAsync(BuildDependencyPrompt(modTitle, toAdd, term), $"發現必要相依{term}"))
            {
                return;
            }

            if (!string.Equals(_context.Server?.Name.Value, server.Name.Value, StringComparison.OrdinalIgnoreCase))
            {
                Logger.Information("伺服器已切換，放棄將「{Mod}」的相依項目加入清單", modTitle);
                return;
            }

            foreach (var plan in toAdd)
            {
                var depVer = plan.TargetVersion;
                var pf = depVer.PrimaryFile!;
                InstallQueue.Add(new ModInstallQueueItem
                {
                    ProjectId = !string.IsNullOrWhiteSpace(depVer.ProjectId) ? depVer.ProjectId : depVer.VersionId,
                    Title = depVer.DisplayName,
                    VersionNumber = depVer.VersionNumber,
                    CurrentVersion = plan.ExistingLocalMod?.Version,
                    FileName = pf.FileName,
                    OldFileName = plan.ExistingLocalMod?.FileName,
                    DownloadUrl = pf.Url,
                    ExpectedHash = ModHelpers.ResolveHash(pf, out string algo),
                    HashAlgorithm = algo,
                    Dependencies = ModBatchOperations.GetRequiredDependencyIds(depVer),
                    Action = plan.Action,
                    Reason = plan.Reason,
                    PreserveDisabledState = plan.ExistingLocalMod is { Status: ModStatus.Disabled }
                });
            }

            _notifications.Notify($"已將 {toAdd.Count} 個相依{term}加入安裝清單", NotificationType.Success);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "檢查相依{Term}時發生例外", term);
        }
    }

    /// <summary>組合相依模組／外掛規劃確認訊息（依全新安裝與更新升級分段）</summary>
    public static string BuildDependencyPrompt(string modTitle, IReadOnlyList<ModDependencyPlanItem> plans, string subject = "模組")
    {
        ArgumentNullException.ThrowIfNull(plans);
        var sb = new StringBuilder();
        sb.AppendLine(CultureInfo.InvariantCulture, $"{subject}「{modTitle}」偵測到 {plans.Count} 個必要相依{subject}規劃：");

        AppendPlanSection(sb, "【全新安裝】", plans.Where(static p => p.Action == ModInstallAction.Install),
            static p => $"• {p.TargetVersion.DisplayName} ({p.TargetVersion.PrimaryFile?.FileName})");
        AppendPlanSection(sb, "【更新升級】", plans.Where(static p => p.Action == ModInstallAction.Update),
            static p => $"• {p.TargetVersion.DisplayName} ({p.ExistingLocalMod?.Version} ➔ {p.TargetVersion.VersionNumber})");

        sb.AppendLine(CultureInfo.InvariantCulture, $"\n是否將這些相依{subject}一併加入安裝清單？");
        return sb.ToString();
    }

    private static void AppendPlanSection(
        StringBuilder sb,
        string header,
        IEnumerable<ModDependencyPlanItem> items,
        Func<ModDependencyPlanItem, string> format)
    {
        bool first = true;
        foreach (var item in items)
        {
            if (first)
            {
                sb.AppendLine().AppendLine(header);
                first = false;
            }

            sb.AppendLine(format(item));
        }
    }

    [RelayCommand(CanExecute = nameof(CanModifyQueue))]
    public async Task InstallQueuedModsAsync(CancellationToken cancellationToken = default)
    {
        if (IsInstalling)
        {
            return;
        }

        if (InstallQueue.Count == 0)
        {
            _notifications.Notify("安裝清單目前沒有項目", NotificationType.Warning);
            return;
        }

        if (!_context.TryRequireServer(_notifications, out var server))
        {
            return;
        }

        if (!EnsureServerStopped(server, "安裝"))
        {
            return;
        }

        string term = LoaderKinds.ContentTerm(server.LoaderType);
        var pending = ModBatchOperations.ExcludeUnofficialSources(_notifications, _modFileService, InstallQueue, static u => u.Title, static u => u.DownloadUrl, $"待安裝{term}");
        if (pending.Count == 0)
        {
            return;
        }

        IsInstalling = true;
        try
        {
            var (succeededItems, failures) = await ExecuteStagedDownloadsAsync(
                server.Path,
                server.LoaderType,
                pending,
                static item => new ModDownloadTask
                {
                    DisplayName = item.Title,
                    DownloadUrl = item.DownloadUrl,
                    FileName = item.FileName,
                    ExpectedHash = item.ExpectedHash,
                    HashAlgorithm = item.HashAlgorithm,
                    OldFileName = item.Action == ModInstallAction.Update ? item.OldFileName : null,
                    PreserveDisabledState = item.PreserveDisabledState || (item.OldFileName is { } oldFileName && ModHelpers.IsDisabledModFileName(oldFileName))
                },
                $"正在安裝{term}",
                "安裝",
                Logger,
                cancellationToken);

            InstallQueue.RemoveRange(succeededItems);

            Logger.Information("批次安裝完成，成功 {Success} / {Total}", succeededItems.Count, pending.Count);
            await _context.NotifyModsChangedAsync();
            ModBatchOperations.NotifySummary(_notifications, "安裝", succeededItems.Count, failures, term);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "批次安裝{Term}發生例外", term);
            _notifications.Notify($"安裝{term}失敗：{ex.Message}", NotificationType.Error);
        }
        finally
        {
            IsInstalling = false;

            // 安裝期間切換伺服器時 OnServerChanged 不會清空；殘留項目屬於原伺服器，於此清除
            if (!string.Equals(_context.Server?.Name.Value, server.Name.Value, StringComparison.OrdinalIgnoreCase))
            {
                InstallQueue.Clear();
            }

            UpdateInstallQueueHint();
        }
    }

    /// <summary>檢視待安裝佇列清單視窗；安裝中不可開啟</summary>
    [RelayCommand(CanExecute = nameof(CanModifyQueue))]
    public async Task ViewInstallQueueAsync()
    {
        using var reviewVm = new ModInstallQueueReviewViewModel(InstallQueue, _context.ContentTerm);
        bool? confirmed = await _dialogs.ShowModInstallQueueAsync(reviewVm);
        UpdateInstallQueueHint();

        if (confirmed == true && InstallQueue.Count > 0 && !IsInstalling)
        {
            _ = RunSafeAsync(() => InstallQueuedModsAsync(), "安裝佇列模組", Logger);
        }
    }

    /// <summary>清空安裝清單</summary>
    [RelayCommand(CanExecute = nameof(CanModifyQueue))]
    public void ClearInstallQueue()
    {
        InstallQueue.Clear();
        UpdateInstallQueueHint();
    }

    /// <summary>依佇列內容更新提示文字</summary>
    public void UpdateInstallQueueHint()
    {
        if (InstallQueue.Count == 0)
        {
            InstallQueueHint = EmptyQueueHint;
            return;
        }

        int installs = InstallQueue.Count(static i => i.Action == ModInstallAction.Install);
        int updates = InstallQueue.Count(static i => i.Action == ModInstallAction.Update);

        InstallQueueHint = updates > 0
            ? $"安裝清單：{installs} 個新增，{updates} 個更新"
            : $"安裝清單：{installs} 個項目待安裝";
    }

    private void OnServerChanged()
    {
        if (IsInstalling)
        {
            return;
        }

        ClearInstallQueue();
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _context.ServerChanged -= OnServerChanged;
    }
}
