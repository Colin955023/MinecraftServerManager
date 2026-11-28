using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.Core.Ports;

/// <summary>Modrinth 模組包（.mrpack）中的單一待下載檔案項目</summary>
public sealed record MrpackFileEntry(
    string RelativePath,
    string Sha512,
    long FileSize,
    IReadOnlyList<string> DownloadUrls,
    bool IsOptional);

/// <summary>解析後的 Modrinth 模組包中繼資訊</summary>
public sealed record MrpackManifest(
    string Name,
    string VersionId,
    string Summary,
    MinecraftVersion MinecraftVersion,
    LoaderKind LoaderType,
    string LoaderVersion,
    IReadOnlyList<MrpackFileEntry> Files);

/// <summary>檢視 .mrpack 檔案的結果</summary>
public sealed record MrpackInspectResult(
    bool Success,
    string Message,
    MrpackManifest? Manifest = null);
