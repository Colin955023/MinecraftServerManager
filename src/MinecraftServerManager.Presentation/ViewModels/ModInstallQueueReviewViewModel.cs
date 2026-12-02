using System.Collections.ObjectModel;
using System.Collections.Specialized;
using CommunityToolkit.Mvvm.Input;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>待安裝模組清單視窗：佇列為空時停用清空與開始安裝</summary>
public sealed partial class ModInstallQueueReviewViewModel : DialogViewModelBase
{
    public ModInstallQueueReviewViewModel(ObservableCollection<ModInstallQueueItem> queue, string term)
    {
        ArgumentNullException.ThrowIfNull(queue);
        ArgumentException.ThrowIfNullOrWhiteSpace(term);
        Queue = queue;
        Term = term;
        Queue.CollectionChanged += OnQueueChanged;
    }

    public ObservableCollection<ModInstallQueueItem> Queue { get; }

    /// <summary>「模組」或「外掛」</summary>
    public string Term { get; }

    public string WindowTitle => $"待安裝{Term}清單";

    public string Description => $"目前已排入安裝佇列的{Term}與相依項目如下：";

    public string NameHeader => $"{Term}名稱";

    public string ListName => $"待安裝{Term}";

    public bool HasItems => Queue.Count > 0;

    [RelayCommand(CanExecute = nameof(HasItems))]
    public void ClearQueue() => Queue.Clear();

    [RelayCommand(CanExecute = nameof(HasItems))]
    public void StartInstall() => Close(true);

    [RelayCommand]
    public void Close() => Close(false);

    private void OnQueueChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        ClearQueueCommand.NotifyCanExecuteChanged();
        StartInstallCommand.NotifyCanExecuteChanged();
    }

    protected override void OnDispose() => Queue.CollectionChanged -= OnQueueChanged;
}
