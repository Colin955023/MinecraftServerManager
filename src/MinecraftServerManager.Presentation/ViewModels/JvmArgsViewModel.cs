using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>單一建議 JVM 參數項目模型</summary>
public sealed partial class JvmArgOptionItem(string option, string description, bool isChecked = true) : ObservableObject
{
    public string Option { get; } = option;

    public string Description { get; } = description;

    [ObservableProperty]
    public partial bool IsChecked { get; set; } = isChecked;
}

/// <summary>JVM 參數設定對話方塊 ViewModel</summary>
public sealed partial class JvmArgsViewModel : ObservableObject
{
    private readonly int? _javaMajor;
    private readonly int _memoryMaxMb;
    private readonly LoaderKind _loaderType;
    private readonly HashSet<string> _recommendedSet = new(StringComparer.OrdinalIgnoreCase);

    public JvmArgsViewModel(
        int? javaMajor,
        int memoryMaxMb,
        LoaderKind loaderType = LoaderKind.Unknown,
        IEnumerable<string>? existingArgs = null)
    {
        _javaMajor = javaMajor;
        _memoryMaxMb = memoryMaxMb;
        _loaderType = loaderType;

        DescriptionText = CreateDescriptionText(javaMajor);
        LoadArgs(existingArgs);
    }

    public string DescriptionText { get; }

    [ObservableProperty]
    public partial bool HasCustomArgs { get; set; }

    [ObservableProperty]
    public partial string CustomArgsText { get; set; } = string.Empty;

    public ObservableCollection<JvmArgOptionItem> RecommendedArgs { get; } = [];

    /// <summary>上次 <see cref="GetFinalJvmArgs"/> 排除的自訂參數</summary>
    public IReadOnlyList<string> RejectedArgs { get; private set; } = [];

    private static string CreateDescriptionText(int? javaMajor)
    {
        if (javaMajor.HasValue && javaMajor.Value >= 21)
        {
            return $"目前偵測為 Java {javaMajor.Value}，已自動套用 ZGC 低延遲最佳化設定。滑鼠游標移至項目可檢視說明。";
        }

        if (javaMajor.HasValue)
        {
            return $"目前偵測為 Java {javaMajor.Value}，已自動套用 G1GC（Aikar's Flags）最佳化設定。滑鼠游標移至項目可檢視說明。";
        }

        return "Java 21+ 建議使用 ZGC；Java 8/16/17 建議使用 G1GC。滑鼠游標移至項目可檢視說明。";
    }

    private void LoadArgs(IEnumerable<string>? existingArgs)
    {
        var details = JvmOptionPolicy.GetRecommendedJvmArgsDetails(_javaMajor, _memoryMaxMb, _loaderType);
        foreach (var (opt, _) in details)
        {
            _recommendedSet.Add(opt);
        }

        var existingList = existingArgs?.ToList() ?? [];
        bool isFirstTime = existingArgs is null;

        RecommendedArgs.Clear();
        foreach (var (opt, desc) in details)
        {
            bool isChecked = isFirstTime || existingList.Contains(opt, StringComparer.OrdinalIgnoreCase);
            RecommendedArgs.Add(new JvmArgOptionItem(opt, desc, isChecked));
        }

        var customList = existingList.Where(arg => !_recommendedSet.Contains(arg)).ToList();
        if (customList.Count > 0)
        {
            HasCustomArgs = true;
            CustomArgsText = string.Join(" ", customList);
        }
        else
        {
            HasCustomArgs = false;
            CustomArgsText = string.Empty;
        }
    }

    [RelayCommand]
    public void ResetToDefault()
    {
        foreach (var item in RecommendedArgs)
        {
            item.IsChecked = true;
        }
        HasCustomArgs = false;
        CustomArgsText = string.Empty;
    }

    /// <summary>取得使用者勾選與自訂的最終 JVM 參數清單（排除可執行外部命令的選項）</summary>
    public IReadOnlyList<string> GetFinalJvmArgs()
    {
        var result = new List<string>();
        var rejected = new List<string>();
        foreach (var item in RecommendedArgs)
        {
            if (item.IsChecked)
            {
                result.Add(item.Option);
            }
        }

        if (HasCustomArgs && !string.IsNullOrWhiteSpace(CustomArgsText))
        {
            var customTokens = JvmOptionPolicy.NormalizeJvmArgs(CustomArgsText);
            foreach (string token in customTokens)
            {
                if (JvmOptionPolicy.IsRejectedCustomArgument(token))
                {
                    rejected.Add(token);
                }
                else if (!result.Contains(token, StringComparer.OrdinalIgnoreCase))
                {
                    result.Add(token);
                }
            }
        }

        RejectedArgs = rejected;
        return result;
    }
}
