using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.Presentation.Sorting;

/// <summary>各表格的排序鍵（欄位名稱須與 XAML SortPropertyName 一致）</summary>
public static class TableSortKeys
{
    public static readonly SortKeyMap<ServerRowItem> Servers = SortKeyMap.Create<ServerRowItem>()
        .AddString("Name", static r => r.Name)
        .AddString("Version", static r => r.Version)
        .AddString("Loader", static r => r.Loader)
        .AddString("Status", static r => r.Status)
        .Add("Size", static r => r.RawSizeBytes)
        .Add("LastModified", static r => r.RawLastModifiedTicks)
        .AddString("BackupStatus", static r => r.BackupStatus)
        .AddString("RelativePath", static r => r.RelativePath)
        .Build()
        .WithDisplay(
            ("Size", static r => r.Size),
            ("LastModified", static r => r.LastModified));

    public static readonly SortKeyMap<LocalModRowItem> LocalMods = SortKeyMap.Create<LocalModRowItem>()
        .Add("IsEnabled", static r => r.IsEnabled)
        .AddString("Name", static r => r.Name)
        .AddString("Version", static r => r.Version)
        .AddString("Author", static r => r.Author)
        .AddString("LoaderType", static r => r.LoaderType)
        .AddString("SourcePlatform", static r => r.SourcePlatform)
        .Add("FileSize", static r => r.RawFileSize)
        .AddString("ModifiedTime", static r => r.ModifiedTime)
        .AddString("Description", static r => r.Description)
        .Build()
        .WithDisplay(("FileSize", static r => r.FileSize));

    public static readonly SortKeyMap<OnlineModRowItem> OnlineMods = SortKeyMap.Create<OnlineModRowItem>()
        .AddString("Title", static r => r.Title)
        .AddString("Author", static r => r.Author)
        .Add("Downloads", static r => r.DownloadCountRaw)
        .AddString("LatestVersion", static r => r.LatestVersion)
        .AddString("Description", static r => r.Description)
        .Build()
        .WithDisplay(("Downloads", static r => r.Downloads));

    public static readonly SortKeyMap<ModInstallQueueItem> InstallQueue = SortKeyMap.Create<ModInstallQueueItem>()
        .AddString("ActionText", static r => r.ActionText)
        .AddString("Title", static r => r.Title)
        .AddString("VersionDisplay", static r => r.VersionDisplay)
        .AddString("FileName", static r => r.FileName)
        .AddString("Reason", static r => r.Reason)
        .Build();

    public static readonly SortKeyMap<ModUpdateCandidateItem> UpdateCandidates = SortKeyMap.Create<ModUpdateCandidateItem>()
        .Add("IsSelected", static r => r.IsSelected)
        .AddString("ModName", static r => r.ModName)
        .AddString("CurrentVersion", static r => r.CurrentVersion)
        .AddString("NewVersion", static r => r.NewVersion)
        .AddString("FileName", static r => r.FileName)
        .AddString("SourcePlatform", static r => r.SourcePlatform)
        .Build();

    public static readonly SortKeyMap<ModVersionDisplayItem> ModVersions = SortKeyMap.Create<ModVersionDisplayItem>()
        .AddString("VersionNumber", static r => r.VersionNumber)
        .AddString("GameVersions", static r => r.GameVersions)
        .AddString("Loaders", static r => r.Loaders)
        .AddString("DatePublished", static r => r.DatePublished)
        .AddString("FileName", static r => r.FileName)
        .Build();

    public static readonly SortKeyMap<JavaItemViewModel> Javas = SortKeyMap.Create<JavaItemViewModel>()
        .Add("MajorVersion", static r => r.MajorVersion)
        .AddString("DetailedVersion", static r => r.DetailedVersion)
        .AddString("Vendor", static r => r.Vendor)
        .AddString("StatusText", static r => r.StatusText)
        .AddString("UpdateStatusText", static r => r.UpdateStatusText)
        .AddString("ExecutablePath", static r => r.ExecutablePath)
        .Build()
        .WithDisplay(("MajorVersion", static r => r.DisplayName));

    public static readonly SortKeyMap<BackupDisplayItem> Backups = SortKeyMap.Create<BackupDisplayItem>()
        .AddString("FileName", static r => r.FileName)
        .Add("SizeFormatted", static r => r.SizeBytes)
        .Add("CreatedAtFormatted", static r => r.CreatedAtTicks)
        .Build()
        .WithDisplay(("SizeFormatted", static r => r.SizeFormatted), ("CreatedAtFormatted", static r => r.CreatedAtFormatted));

    public static readonly SortKeyMap<OperatorRowItem> Operators = SortKeyMap.Create<OperatorRowItem>()
        .Add("IsOp", static r => r.IsOp)
        .AddString("Name", static r => r.Name)
        .Add("Level", static r => r.Level)
        .Add("BypassesPlayerLimit", static r => r.BypassesPlayerLimit)
        .AddString("Uuid", static r => r.Uuid)
        .Build();

    public static readonly SortKeyMap<ServerWhitelistEntry> Whitelist = SortKeyMap.Create<ServerWhitelistEntry>()
        .AddString("Name", static r => r.Name)
        .AddString("Uuid", static r => r.Uuid)
        .Build();

    public static readonly SortKeyMap<ServerBannedPlayerEntry> BannedPlayers = SortKeyMap.Create<ServerBannedPlayerEntry>()
        .AddString("Name", static r => r.Name)
        .AddString("Reason", static r => r.Reason)
        .AddString("Created", static r => PlayerTimeFormatter.Format(r.Created))
        .AddString("Uuid", static r => r.Uuid)
        .Build();

    public static readonly SortKeyMap<ServerBannedIpEntry> BannedIps = SortKeyMap.Create<ServerBannedIpEntry>()
        .AddString("Ip", static r => r.Ip)
        .AddString("Reason", static r => r.Reason)
        .AddString("Created", static r => PlayerTimeFormatter.Format(r.Created))
        .Build();
}
