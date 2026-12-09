using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.Domain.Servers;

/// <summary>伺服器核心組態（不可變且經建構驗證）</summary>
public sealed record ServerConfig
{
    public ServerName Name { get; }
    public MinecraftVersion MinecraftVersion { get; }
    public LoaderKind LoaderType { get; }
    public string LoaderVersion { get; }
    public int MemoryMaxMb { get; }
    public int? MemoryMinMb { get; }
    public string Path { get; }
    public IReadOnlyList<string> JvmArgs { get; }
    public string BackupPath { get; }
    /// <summary>自訂 Java 執行檔路徑（空字串代表依官方需求自動偵測）</summary>
    public string JavaPath { get; }
    /// <summary>排程備份間隔（小時，0 代表關閉）</summary>
    public int BackupIntervalHours { get; }

    /// <summary>實際生效之最小記憶體（MB）：未指定時取預設值與最大記憶體之較小者</summary>
    public int EffectiveMinMemoryMb => MemoryMinMb ?? Math.Min(ServerDefaults.DefaultMemoryMinMb, MemoryMaxMb);

    /// <summary>是否已設定自訂 Java 執行檔路徑</summary>
    public bool HasCustomJava => !string.IsNullOrWhiteSpace(JavaPath);

    /// <summary>是否已設定備份存放目錄</summary>
    public bool HasBackupPath => !string.IsNullOrWhiteSpace(BackupPath);

    /// <summary>是否已啟用排程自動備份</summary>
    public bool IsScheduledBackupEnabled => BackupIntervalHours > 0;

    /// <summary>模組／外掛存放子目錄名稱</summary>
    public string ContentDirectoryName => LoaderDescriptor.For(LoaderType).ContentDirectoryName;

    /// <summary>此伺服器載入器是否支援核心升級</summary>
    public bool SupportsCoreUpgrade => LoaderDescriptor.For(LoaderType).SupportsUpgrade;

    /// <summary>允許的排程備份間隔（小時）</summary>
    public static IReadOnlyList<int> AllowedBackupIntervals { get; } = [0, 1, 3, 6, 12, 24];

    public ServerConfig(
        ServerName name,
        MinecraftVersion minecraftVersion,
        LoaderKind loaderType,
        string loaderVersion,
        int memoryMaxMb,
        int? memoryMinMb = null,
        string path = "",
        IEnumerable<string>? jvmArgs = null,
        string backupPath = "",
        string javaPath = "",
        int backupIntervalHours = 0)
    {
        if (!name.IsValid)
        {
            throw new ArgumentException("伺服器名稱未初始化", nameof(name));
        }

        if (!minecraftVersion.IsValid)
        {
            throw new ArgumentException("Minecraft 版本未初始化", nameof(minecraftVersion));
        }

        if (!Enum.IsDefined(loaderType))
        {
            throw new ArgumentOutOfRangeException(nameof(loaderType), loaderType, "未定義的載入器類型");
        }

        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(memoryMaxMb);

        if (memoryMinMb is <= 0)
        {
            ArgumentOutOfRangeException.ThrowIfNegativeOrZero(memoryMinMb.Value, nameof(memoryMinMb));
        }

        if (memoryMinMb > memoryMaxMb)
        {
            throw new ArgumentException("最小記憶體不可大於最大記憶體", nameof(memoryMinMb));
        }

        if (!AllowedBackupIntervals.Contains(backupIntervalHours))
        {
            throw new ArgumentOutOfRangeException(nameof(backupIntervalHours), backupIntervalHours, "不支援的排程備份間隔");
        }

        Name = name;
        MinecraftVersion = minecraftVersion;
        LoaderType = loaderType;
        LoaderVersion = loaderVersion ?? string.Empty;
        MemoryMaxMb = memoryMaxMb;
        MemoryMinMb = memoryMinMb;
        Path = path ?? string.Empty;
        JvmArgs = jvmArgs is null ? [] : [.. jvmArgs.Where(static arg => arg is not null)];
        BackupPath = backupPath ?? string.Empty;
        JavaPath = javaPath?.Trim() ?? string.Empty;
        BackupIntervalHours = backupIntervalHours;
    }

    /// <summary>比較所有欄位，JvmArgs 依內容比對</summary>
    public bool Equals(ServerConfig? other) =>
        other is not null
        && (ReferenceEquals(this, other)
            || (Name == other.Name
                && MinecraftVersion == other.MinecraftVersion
                && LoaderType == other.LoaderType
                && string.Equals(LoaderVersion, other.LoaderVersion, StringComparison.Ordinal)
                && MemoryMaxMb == other.MemoryMaxMb
                && MemoryMinMb == other.MemoryMinMb
                && string.Equals(Path, other.Path, StringComparison.Ordinal)
                && string.Equals(BackupPath, other.BackupPath, StringComparison.Ordinal)
                && string.Equals(JavaPath, other.JavaPath, StringComparison.Ordinal)
                && BackupIntervalHours == other.BackupIntervalHours
                && JvmArgs.SequenceEqual(other.JvmArgs, StringComparer.Ordinal)));

    public override int GetHashCode()
    {
        var hash = new HashCode();
        hash.Add(Name);
        hash.Add(MinecraftVersion);
        hash.Add(LoaderType);
        hash.Add(LoaderVersion, StringComparer.Ordinal);
        hash.Add(MemoryMaxMb);
        hash.Add(MemoryMinMb);
        hash.Add(Path, StringComparer.Ordinal);
        hash.Add(BackupPath, StringComparer.Ordinal);
        hash.Add(JavaPath, StringComparer.Ordinal);
        hash.Add(BackupIntervalHours);
        foreach (string arg in JvmArgs)
        {
            hash.Add(arg, StringComparer.Ordinal);
        }

        return hash.ToHashCode();
    }

    /// <summary>複製並替換伺服器路徑（經建構子重新驗證）</summary>
    public ServerConfig WithPath(string path) => CopyWith(path: path);

    /// <summary>複製並替換記憶體設定（經建構子重新驗證）</summary>
    public ServerConfig WithMemory(int memoryMaxMb, int? memoryMinMb) =>
        CopyWith(memoryMaxMb: memoryMaxMb, memoryMinMb: memoryMinMb, clearMemoryMin: memoryMinMb is null);

    /// <summary>複製並替換備份路徑</summary>
    public ServerConfig WithBackupPath(string backupPath) => CopyWith(backupPath: backupPath);

    /// <summary>複製並替換排程備份間隔（經建構子驗證）</summary>
    public ServerConfig WithBackupInterval(int backupIntervalHours) => CopyWith(backupIntervalHours: backupIntervalHours);

    /// <summary>複製並替換 Minecraft 版本與載入器資訊</summary>
    public ServerConfig WithLoader(MinecraftVersion minecraftVersion, LoaderKind loaderType, string loaderVersion) =>
        CopyWith(minecraftVersion: minecraftVersion, loaderType: loaderType, loaderVersion: loaderVersion);

    /// <summary>複製並替換 Minecraft 版本</summary>
    public ServerConfig WithMinecraftVersion(MinecraftVersion minecraftVersion) => CopyWith(minecraftVersion: minecraftVersion);

    /// <summary>複製並替換載入器版本</summary>
    public ServerConfig WithLoaderVersion(string loaderVersion) => CopyWith(loaderVersion: loaderVersion);

    /// <summary>複製並替換自訂 Java 執行檔路徑（空字串代表自動偵測）</summary>
    public ServerConfig WithJavaPath(string javaPath) => CopyWith(javaPath: javaPath);

    /// <summary>複製並替換自訂 JVM 參數清單（經建構子重新驗證）</summary>
    public ServerConfig WithJvmArgs(IEnumerable<string>? jvmArgs) =>
        new(
            Name,
            MinecraftVersion,
            LoaderType,
            LoaderVersion,
            MemoryMaxMb,
            MemoryMinMb,
            Path,
            jvmArgs,
            BackupPath,
            JavaPath,
            BackupIntervalHours);

    private ServerConfig CopyWith(
        MinecraftVersion? minecraftVersion = null,
        LoaderKind? loaderType = null,
        string? loaderVersion = null,
        int? memoryMaxMb = null,
        int? memoryMinMb = null,
        bool clearMemoryMin = false,
        string? path = null,
        string? backupPath = null,
        string? javaPath = null,
        int? backupIntervalHours = null) =>
        new(
            Name,
            minecraftVersion ?? MinecraftVersion,
            loaderType ?? LoaderType,
            loaderVersion ?? LoaderVersion,
            memoryMaxMb ?? MemoryMaxMb,
            clearMemoryMin ? null : (memoryMinMb ?? MemoryMinMb),
            path ?? Path,
            JvmArgs,
            backupPath ?? BackupPath,
            javaPath ?? JavaPath,
            backupIntervalHours ?? BackupIntervalHours);
}
