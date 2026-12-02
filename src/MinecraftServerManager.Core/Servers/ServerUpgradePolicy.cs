using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Servers;

/// <summary>核心升級的版本比較與降版檢查規則</summary>
public static class ServerUpgradePolicy
{
    /// <summary>比較兩個 Minecraft 版本號；任一方無法以數字語意解析（如快照）時回傳 null</summary>
    public static int? CompareVersions(string left, string right) =>
        VersionValue.TryParse(left, out var leftVer) && VersionValue.TryParse(right, out var rightVer)
            ? leftVer.CompareTo(rightVer)
            : null;

    /// <summary>目標 Minecraft 版本是否大於或等於目前版本（禁止降版）</summary>
    public static bool IsAllowedMinecraftTarget(string currentMinecraftVersion, string targetMinecraftVersion) =>
        !string.IsNullOrWhiteSpace(targetMinecraftVersion)
        && CompareVersions(targetMinecraftVersion, currentMinecraftVersion) is >= 0;

    /// <summary>檢查升級目標是否合法；合法回傳 null，否則回傳阻擋原因</summary>
    public static string? ValidateUpgradeTarget(
        LoaderKind loader,
        string currentMinecraftVersion,
        string currentLoaderVersion,
        string targetMinecraftVersion,
        string targetLoaderVersion)
    {
        if (loader is LoaderKind.Unknown)
        {
            return "無法辨識伺服器的載入器類型，請先重新偵測伺服器後再升級";
        }

        if (string.IsNullOrWhiteSpace(targetMinecraftVersion))
        {
            return "請選擇目標 Minecraft 版本";
        }

        if (CompareVersions(targetMinecraftVersion, currentMinecraftVersion) is not { } mcComparison)
        {
            return $"無法比較 Minecraft {currentMinecraftVersion} 與 {targetMinecraftVersion}，僅支援正式版本升級";
        }

        if (mcComparison < 0)
        {
            return $"不支援將 Minecraft 從 {currentMinecraftVersion} 降版至 {targetMinecraftVersion}";
        }

        if (loader == LoaderKind.Vanilla)
        {
            return mcComparison == 0
                ? $"伺服器已是 Minecraft {currentMinecraftVersion}，請選擇較新的版本"
                : null;
        }

        if (string.IsNullOrWhiteSpace(targetLoaderVersion))
        {
            return $"請選擇目標 {loader} 載入器版本";
        }

        if (mcComparison == 0)
        {
            if (string.Equals(targetLoaderVersion.Trim(), currentLoaderVersion?.Trim(), StringComparison.OrdinalIgnoreCase))
            {
                return $"伺服器已是 {loader} {currentLoaderVersion}，請選擇較新的版本";
            }

            if (!string.IsNullOrWhiteSpace(currentLoaderVersion)
                && !string.Equals(currentLoaderVersion, ServerDefaults.UnknownLoaderVersion, StringComparison.OrdinalIgnoreCase)
                && VersionValue.TryParse(currentLoaderVersion, out var curLoader)
                && VersionValue.TryParse(targetLoaderVersion, out var tgtLoader)
                && tgtLoader < curLoader)
            {
                return $"不支援將 {loader} 從 {currentLoaderVersion} 降版至 {targetLoaderVersion}";
            }
        }

        return null;
    }
}
