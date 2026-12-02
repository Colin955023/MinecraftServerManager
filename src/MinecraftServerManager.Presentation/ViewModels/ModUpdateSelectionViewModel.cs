using System.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Presentation.Collections;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>模組或外掛更新視窗：勾選要更新的項目，未勾選任何項目時停用更新</summary>
public sealed partial class ModUpdateSelectionViewModel : DialogViewModelBase
{
    public ModUpdateSelectionViewModel(IEnumerable<ModUpdateCandidateItem> items, string term)
    {
        ArgumentNullException.ThrowIfNull(items);
        ArgumentException.ThrowIfNullOrWhiteSpace(term);
        Term = term;
        CandidateItems = new BulkObservableCollection<ModUpdateCandidateItem>(items);
        foreach (var item in CandidateItems)
        {
            item.PropertyChanged += OnItemPropertyChanged;
        }
    }

    public BulkObservableCollection<ModUpdateCandidateItem> CandidateItems { get; }

    /// <summary>「模組」或「外掛」</summary>
    public string Term { get; }

    public string WindowTitle => $"發現{Term}更新";

    public string Description => $"下列{Term}在線上平台上有相容的新版本，請勾選要更新的{Term}後點選「立即更新所選{Term}」：";

    public string EmptyText => $"沒有可更新的{Term}";

    public string NameHeader => $"{Term}名稱";

    public string ListName => $"可更新的{Term}";

    public string ConfirmText => $"立即更新所選{Term}";

    public bool HasSelection => CandidateItems.Any(static i => i.IsSelected);

    public IReadOnlyList<ModUpdateCandidateItem> GetSelectedItems() =>
        (ModUpdateCandidateItem[])[.. CandidateItems.Where(static i => i.IsSelected)];

    [RelayCommand]
    public void SelectAll() => SetAllSelected(true);

    [RelayCommand]
    public void DeselectAll() => SetAllSelected(false);

    [RelayCommand(CanExecute = nameof(HasSelection))]
    public void Confirm() => Close(true);

    [RelayCommand]
    public void Cancel() => Close(false);

    private void SetAllSelected(bool selected)
    {
        foreach (var item in CandidateItems)
        {
            item.IsSelected = selected;
        }
    }

    private void OnItemPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(ModUpdateCandidateItem.IsSelected))
        {
            ConfirmCommand.NotifyCanExecuteChanged();
        }
    }

    protected override void OnDispose()
    {
        foreach (var item in CandidateItems)
        {
            item.PropertyChanged -= OnItemPropertyChanged;
        }
    }
}
