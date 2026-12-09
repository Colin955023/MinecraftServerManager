using System.Collections.Frozen;
using System.Diagnostics.CodeAnalysis;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>載入器策略登錄表（零反射顯式註冊五大載入器）</summary>
public sealed class LoaderDriverRegistry
{
    private readonly FrozenDictionary<LoaderKind, ILoaderDriver> _drivers;

    /// <summary>預設無狀態共用實例</summary>
    public static LoaderDriverRegistry Default { get; } = new();

    public LoaderDriverRegistry()
    {
        ILoaderDriver[] drivers =
        [
            new PaperLoaderDriver(),
            new FabricLoaderDriver(),
            new QuiltLoaderDriver(),
            new ForgeLoaderDriver(),
            new NeoForgeLoaderDriver(),
        ];
        _drivers = drivers.ToFrozenDictionary(static d => d.Kind);
    }

    internal IReadOnlyCollection<ILoaderDriver> All => _drivers.Values;

    internal bool TryGet(LoaderKind loader, [NotNullWhen(true)] out ILoaderDriver? driver) =>
        _drivers.TryGetValue(loader, out driver);

    internal ILoaderDriver GetRequired(LoaderKind loader) =>
        _drivers.TryGetValue(loader, out var driver)
            ? driver
            : throw new NotSupportedException(loader == LoaderKind.Vanilla
                ? "原版伺服器不支援獨立安裝，僅供 Fabric／Quilt 載入器準備原版 server.jar 使用"
                : $"不支援的載入器類型：{loader}");
}
