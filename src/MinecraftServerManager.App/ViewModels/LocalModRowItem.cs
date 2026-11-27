using CommunityToolkit.Mvvm.ComponentModel;

namespace MinecraftServerManager.App.ViewModels;

/// <summary>本地模組清單項目模型</summary>
public sealed partial class LocalModRowItem : ObservableObject
{
    public string Id { get; init; } = string.Empty;

    public string Name { get; init; } = string.Empty;

    public string Version { get; init; } = string.Empty;

    [ObservableProperty]
    public partial string FileName { get; set; } = string.Empty;

    public string FileSize { get; init; } = "-";

    public string Author { get; init; } = "-";

    public string LoaderType { get; init; } = "-";

    public string MinecraftVersion { get; init; } = "-";

    public long RawFileSize { get; init; }

    public string ModifiedTime { get; init; } = "-";

    public string Description { get; init; } = string.Empty;

    public string CurrentHash { get; init; } = string.Empty;

    public string HashAlgorithm { get; init; } = string.Empty;

    [ObservableProperty]
    public partial bool IsSelected { get; set; }

    [ObservableProperty]
    public partial bool IsEnabled { get; set; } = true;

    public string SourcePlatform { get; init; } = "-";
}
