using System.Buffers;
using System.IO.Compression;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.FileSystem;

public static partial class SafeZipArchive
{
    private const int DefaultMaxMembers = 100_000;
    private const long DefaultMaxMemberBytes = 2L * 1024 * 1024 * 1024; // 2 GB
    private const long DefaultMaxTotalBytes = 32L * 1024 * 1024 * 1024; // 32 GB
    private const long DefaultMaxArchiveBytes = DefaultMaxTotalBytes + (64L * 1024 * 1024);
    private const int DefaultMaxCompressionRatio = 200;
    private const long RatioCheckMinMemberBytes = 64L * 1024 * 1024;

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(SafeZipArchive));

    public static void WriteArchive(
        string archivePath,
        Action<BoundedZipWriter> write,
        int maxMembers = DefaultMaxMembers,
        long maxTotalBytes = DefaultMaxTotalBytes,
        long maxMemberBytes = DefaultMaxMemberBytes)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(archivePath);
        ArgumentNullException.ThrowIfNull(write);
        ArgumentOutOfRangeException.ThrowIfNegative(maxTotalBytes);
        ArgumentOutOfRangeException.ThrowIfNegative(maxMemberBytes);

        using var writer = new BoundedZipWriter(archivePath, maxMembers, maxTotalBytes, maxMemberBytes);
        write(writer);
        writer.Complete();
    }

    public static ZipArchive OpenRead(
        string archivePath,
        int maxMembers = DefaultMaxMembers,
        long maxArchiveBytes = DefaultMaxArchiveBytes) =>
        OpenReadCore(archivePath, maxMembers, maxArchiveBytes, validateNames: true, out _);

    /// <summary>僅供讀取中繼資料：檢查成員數與大小，略過成員名稱清理與碰撞檢查；不可用於解壓</summary>
    public static ZipArchive OpenReadForMetadata(string archivePath) =>
        OpenReadCore(archivePath, DefaultMaxMembers, DefaultMaxArchiveBytes, validateNames: false, out _);

    /// <summary>於已驗證目錄下開啟壓縮檔僅供讀取中繼資料（免去重複驗證上層目錄）</summary>
    public static ZipArchive OpenReadForMetadataUnder(string validatedRoot, string relativePath)
    {
        var stream = SafeFileSystem.OpenReadUnder(validatedRoot, relativePath);
        try
        {
            if (stream.Length > DefaultMaxArchiveBytes)
            {
                throw new SafeArchiveException("壓縮檔大小超過安全上限");
            }

            return ValidateOrDispose(new ZipArchive(stream, ZipArchiveMode.Read, leaveOpen: false), DefaultMaxMembers, validateNames: false, out _);
        }
        catch (InvalidDataException exception)
        {
            stream.Dispose();
            throw new SafeArchiveException("ZIP 檔案格式無效", exception);
        }
        catch (Exception)
        {
            stream.Dispose();
            throw;
        }
    }

    /// <inheritdoc cref="OpenReadForMetadata(string)"/>
    public static ZipArchive OpenReadForMetadata(Stream stream, bool leaveOpen, long maxArchiveBytes) =>
        OpenStreamCore(stream, leaveOpen, DefaultMaxMembers, maxArchiveBytes, validateNames: false);

    private static ZipArchive OpenReadCore(
        string archivePath,
        int maxMembers,
        long maxArchiveBytes,
        bool validateNames,
        out ArchiveManifest manifest)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(archivePath);
        ArgumentOutOfRangeException.ThrowIfNegative(maxMembers);
        ArgumentOutOfRangeException.ThrowIfNegative(maxArchiveBytes);

        var stream = SafeFileSystem.OpenRead(archivePath);
        try
        {
            if (stream.Length > maxArchiveBytes)
            {
                throw new SafeArchiveException("壓縮檔大小超過安全上限");
            }

            return ValidateOrDispose(new ZipArchive(stream, ZipArchiveMode.Read, leaveOpen: false), maxMembers, validateNames, out manifest);
        }
        catch (InvalidDataException exception)
        {
            stream.Dispose();
            throw new SafeArchiveException("ZIP 檔案格式無效", exception);
        }
        catch (Exception)
        {
            stream.Dispose();
            throw;
        }
    }

    public static ZipArchive OpenRead(
        Stream stream,
        bool leaveOpen = false,
        int maxMembers = DefaultMaxMembers,
        long maxArchiveBytes = DefaultMaxArchiveBytes) =>
        OpenStreamCore(stream, leaveOpen, maxMembers, maxArchiveBytes, validateNames: true);

    private static ZipArchive OpenStreamCore(Stream stream, bool leaveOpen, int maxMembers, long maxArchiveBytes, bool validateNames)
    {
        ArgumentNullException.ThrowIfNull(stream);
        ArgumentOutOfRangeException.ThrowIfNegative(maxMembers);
        ArgumentOutOfRangeException.ThrowIfNegative(maxArchiveBytes);
        if (!stream.CanRead || !stream.CanSeek || stream.Length > maxArchiveBytes)
        {
            throw new SafeArchiveException("壓縮檔串流無法讀取或超過安全大小上限");
        }

        try
        {
            return ValidateOrDispose(new ZipArchive(stream, ZipArchiveMode.Read, leaveOpen), maxMembers, validateNames, out _);
        }
        catch (InvalidDataException exception)
        {
            throw new SafeArchiveException("ZIP 檔案格式無效", exception);
        }
    }

    /// <summary>驗證已開啟之壓縮檔；驗證失敗時先釋放再重新擲出，避免洩漏檔案控制代碼</summary>
    private static ZipArchive ValidateOrDispose(ZipArchive archive, int maxMembers, bool validateNames, out ArchiveManifest manifest)
    {
        try
        {
            manifest = ValidateArchive(archive, maxMembers, DefaultMaxTotalBytes, validateNames);
            return archive;
        }
        catch (Exception)
        {
            archive.Dispose();
            throw;
        }
    }

    /// <summary>讀取壓縮檔成員；超過 <paramref name="maxBytes"/> 回傳 null</summary>
    public static byte[]? ReadEntryBytesBounded(ZipArchiveEntry entry, int maxBytes)
    {
        ArgumentNullException.ThrowIfNull(entry);
        ArgumentOutOfRangeException.ThrowIfNegative(maxBytes);

        long declaredLength = entry.Length;
        if (declaredLength < 0 || declaredLength > maxBytes)
        {
            return null;
        }

        // 依宣告長度精確讀取；實際解壓量不符一律拒絕
        int targetLength = (int)declaredLength;
        byte[] buffer = targetLength == 0 ? [] : new byte[targetLength];
        using var stream = entry.Open();
        int read = stream.ReadAtLeast(buffer, targetLength, throwOnEndOfStream: false);
        return read == targetLength && stream.ReadByte() == -1 ? buffer : null;
    }

    /// <summary>讀取壓縮檔成員為去除 UTF-8 BOM 的位元組；超過 <paramref name="maxBytes"/> 回傳 null</summary>
    public static ReadOnlyMemory<byte>? ReadEntryUtf8Bounded(ZipArchiveEntry entry, int maxBytes)
    {
        if (ReadEntryBytesBounded(entry, maxBytes) is not { } bytes)
        {
            return null;
        }

        ReadOnlyMemory<byte> memory = bytes;
        return memory.Span.StartsWith(Utf8Bom) ? memory[Utf8Bom.Length..] : memory;
    }

    private static ReadOnlySpan<byte> Utf8Bom => [0xEF, 0xBB, 0xBF];

    /// <summary>讀取壓縮檔成員為 UTF-8 文字；超過 <paramref name="maxBytes"/> 回傳 null</summary>
    public static string? ReadEntryTextBounded(ZipArchiveEntry entry, int maxBytes) =>
        ReadEntryBytesBounded(entry, maxBytes) is { } bytes ? SafeFileSystem.DecodeUtf8WithoutBom(bytes) : null;

    /// <summary>驗證結果：<paramref name="Members"/> 為清理後的成員（略過名稱驗證時為空），<paramref name="TotalBytes"/> 為宣告的解壓縮總大小</summary>
    private sealed record ArchiveManifest(List<PreparedMember> Members, long TotalBytes);

    private static ArchiveManifest ValidateArchive(ZipArchive archive, int maxMembers, long maxTotalBytes, bool validateNames)
    {
        if (archive.Entries.Count > maxMembers)
        {
            throw new SafeArchiveException("壓縮檔成員數量超過安全上限");
        }

        long totalBytes = 0;
        long totalCompressedBytes = 0;
        var collisions = validateNames ? new PathCollisionTracker() : null;
        var members = new List<PreparedMember>(validateNames ? archive.Entries.Count : 0);
        foreach (ZipArchiveEntry entry in archive.Entries)
        {
            ValidateEntry(entry);
            if (collisions is not null)
            {
                string relativePath = SanitizeMemberName(entry.FullName);
                collisions.Add(relativePath, IsDirectoryEntry(entry), entry.FullName);
                members.Add(new PreparedMember(entry, relativePath));
            }

            totalBytes = AddChecked(totalBytes, entry.Length);
            totalCompressedBytes = AddChecked(totalCompressedBytes, entry.CompressedLength);
            if (totalBytes > maxTotalBytes)
            {
                throw new SafeArchiveException("壓縮檔解壓縮後大小超過安全上限");
            }
        }

        // 全檔總壓縮比：防止大量成員各自低於門檻、合計卻極度膨脹
        if (totalBytes > RatioCheckMinMemberBytes &&
            (totalCompressedBytes <= 0 || totalBytes / (double)totalCompressedBytes > DefaultMaxCompressionRatio))
        {
            throw new SafeArchiveException("壓縮檔整體壓縮比例過高");
        }

        return new ArchiveManifest(members, totalBytes);
    }

    private static long AddChecked(long total, long value)
    {
        try
        {
            return checked(total + value);
        }
        catch (OverflowException exception)
        {
            throw new SafeArchiveException("壓縮檔大小資訊溢位", exception);
        }
    }

    /// <summary>名稱以分隔字元結尾且長度為 0 的成員才是目錄</summary>
    private static bool IsDirectoryEntry(ZipArchiveEntry entry) =>
        entry.Length == 0 && (entry.FullName.EndsWith('/') || entry.FullName.EndsWith('\\'));

    public static void Extract(
        string archivePath,
        string destinationDirectory,
        Action<long, long>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationDirectory);
        cancellationToken.ThrowIfCancellationRequested();

        string destination = SafeFileSystem.ResolveStableDirectory(destinationDirectory, create: true);
        string canonicalRoot = SafeFileSystem.ResolveRealDirectoryPath(destination);

        // 驗證階段已清理成員路徑並加總大小，直接沿用
        using var archive = OpenReadCore(archivePath, DefaultMaxMembers, DefaultMaxArchiveBytes, validateNames: true, out ArchiveManifest manifest);
        List<PreparedMember> members = manifest.Members;
        long totalBytes = manifest.TotalBytes;
        EnsureSufficientDiskSpace(destination, totalBytes);
        progress?.Invoke(0, totalBytes);
        long extractedBytes = 0;
        var progressThrottle = new ProgressThrottle(TimeSpan.FromMilliseconds(100), TimeProvider.System);
        byte[] buffer = ArrayPool<byte>.Shared.Rent(81920);

        string destinationRoot = Path.GetFullPath(destination + Path.DirectorySeparatorChar);
        var validatedDirectories = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { destination };
        try
        {
            foreach (var member in members)
            {
                cancellationToken.ThrowIfCancellationRequested();
                string target = Path.Combine(destination, member.RelativePath);
                string resolvedTarget = Path.GetFullPath(target);
                if (!resolvedTarget.StartsWith(destinationRoot, StringComparison.OrdinalIgnoreCase))
                {
                    throw new SafeArchiveException($"壓縮檔嘗試路徑穿越： {member.Entry.FullName}");
                }

                if (IsDirectoryEntry(member.Entry))
                {
                    if (validatedDirectories.Add(resolvedTarget))
                    {
                        SafeFileSystem.ResolveStableDirectory(resolvedTarget, create: true);
                    }

                    continue;
                }

                string parentDir = Path.GetDirectoryName(resolvedTarget)!;
                if (validatedDirectories.Add(parentDir))
                {
                    SafeFileSystem.ResolveStableDirectory(parentDir, create: true);
                }

                SafeFileSystem.EnsureNotReparsePoint(resolvedTarget);
                long declaredBytes = member.Entry.Length;
                long memberBytes = 0L;
                try
                {
                    using var source = member.Entry.Open();
                    using var output = SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, resolvedTarget, declaredBytes);

                    int read;
                    while ((read = source.Read(buffer, 0, buffer.Length)) > 0)
                    {
                        cancellationToken.ThrowIfCancellationRequested();
                        memberBytes += read;
                        extractedBytes += read;
                        if (memberBytes > declaredBytes || memberBytes > DefaultMaxMemberBytes || extractedBytes > DefaultMaxTotalBytes)
                        {
                            throw new SafeArchiveException($"壓縮檔實際解壓縮大小超過宣告值或安全上限： {member.Entry.FullName}");
                        }

                        output.Write(buffer, 0, read);

                        if (progress is not null && ShouldReportExtractProgress(progressThrottle, extractedBytes, totalBytes))
                        {
                            progress.Invoke(extractedBytes, totalBytes);
                        }
                    }

                    if (memberBytes != declaredBytes)
                    {
                        output.SetLength(memberBytes);
                    }
                }
                catch (IOException exception) when (exception is not SafeArchiveException)
                {
                    throw new SafeArchiveException($"無法解壓縮檔案： {member.Entry.FullName}", exception);
                }
            }
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(buffer);
        }

        progress?.Invoke(totalBytes > 0 ? totalBytes : extractedBytes, totalBytes);
    }

    /// <summary>僅解壓縮指定根前綴目錄（如 overrides/ 或 server-overrides/）下的項目至目標目錄，並套用成員數、路徑穿越與大小上限</summary>
    public static void ExtractSubtree(
        string archivePath,
        string directoryPrefix,
        string destinationDirectory,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directoryPrefix);
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationDirectory);
        cancellationToken.ThrowIfCancellationRequested();

        string normalizedPrefix = directoryPrefix.Replace('/', Path.DirectorySeparatorChar).Replace('\\', Path.DirectorySeparatorChar).Trim(Path.DirectorySeparatorChar);
        if (normalizedPrefix.Length == 0)
        {
            throw new ArgumentException("目錄前綴不可為空", nameof(directoryPrefix));
        }

        string prefixWithSep = normalizedPrefix + Path.DirectorySeparatorChar;
        string destination = SafeFileSystem.ResolveStableDirectory(destinationDirectory, create: true);
        string canonicalRoot = SafeFileSystem.ResolveRealDirectoryPath(destination);
        using var archive = OpenReadCore(archivePath, DefaultMaxMembers, DefaultMaxArchiveBytes, validateNames: true, out ArchiveManifest manifest);

        var matched = new List<(ZipArchiveEntry Entry, string RelativePath)>();
        long totalBytes = 0;
        foreach (var member in manifest.Members)
        {
            if (!member.RelativePath.StartsWith(prefixWithSep, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            string subRelative = member.RelativePath[prefixWithSep.Length..];
            if (subRelative.Length == 0)
            {
                continue;
            }

            matched.Add((member.Entry, subRelative));
            totalBytes = AddChecked(totalBytes, member.Entry.Length);
        }

        if (matched.Count == 0)
        {
            return;
        }

        EnsureSufficientDiskSpace(destination, totalBytes);
        byte[] buffer = ArrayPool<byte>.Shared.Rent(81920);
        string destinationRoot = Path.GetFullPath(destination + Path.DirectorySeparatorChar);
        var validatedDirectories = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { destination };
        long extractedBytes = 0;
        try
        {
            foreach (var (entry, subRelative) in matched)
            {
                cancellationToken.ThrowIfCancellationRequested();
                string resolvedTarget = Path.GetFullPath(Path.Combine(destination, subRelative));
                if (!resolvedTarget.StartsWith(destinationRoot, StringComparison.OrdinalIgnoreCase))
                {
                    throw new SafeArchiveException($"壓縮檔嘗試路徑穿越： {entry.FullName}");
                }

                if (IsDirectoryEntry(entry))
                {
                    if (validatedDirectories.Add(resolvedTarget))
                    {
                        SafeFileSystem.ResolveStableDirectory(resolvedTarget, create: true);
                    }

                    continue;
                }

                string parentDir = Path.GetDirectoryName(resolvedTarget)!;
                if (validatedDirectories.Add(parentDir))
                {
                    SafeFileSystem.ResolveStableDirectory(parentDir, create: true);
                }

                SafeFileSystem.EnsureNotReparsePoint(resolvedTarget);
                long declaredBytes = entry.Length;
                long memberBytes = 0L;
                try
                {
                    using var source = entry.Open();
                    using var output = SafeFileSystem.OpenWriteUnderHandle(canonicalRoot, resolvedTarget, declaredBytes);

                    int read;
                    while ((read = source.Read(buffer, 0, buffer.Length)) > 0)
                    {
                        cancellationToken.ThrowIfCancellationRequested();
                        memberBytes += read;
                        extractedBytes += read;
                        if (memberBytes > declaredBytes || memberBytes > DefaultMaxMemberBytes || extractedBytes > DefaultMaxTotalBytes)
                        {
                            throw new SafeArchiveException($"壓縮檔實際解壓縮大小超過宣告值或安全上限： {entry.FullName}");
                        }

                        output.Write(buffer, 0, read);
                    }

                    if (memberBytes != declaredBytes)
                    {
                        output.SetLength(memberBytes);
                    }
                }
                catch (IOException exception) when (exception is not SafeArchiveException)
                {
                    throw new SafeArchiveException($"無法解壓縮檔案： {entry.FullName}", exception);
                }
            }
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(buffer);
        }
    }

    private static bool ShouldReportExtractProgress(ProgressThrottle progressThrottle, long extractedBytes, long totalBytes)
    {
        if (totalBytes <= 0)
        {
            return progressThrottle.ShouldReport();
        }

        int percent = ProgressMapping.Map(extractedBytes, totalBytes, 0, 100);
        return progressThrottle.ShouldReport(percent);
    }

    /// <summary>檢查剩餘空間（保留 5% 或 512 MB）</summary>
    private static void EnsureSufficientDiskSpace(string destination, long requiredBytes)
    {
        if (requiredBytes <= 0)
        {
            return;
        }

        try
        {
            string? root = Path.GetPathRoot(Path.GetFullPath(destination));
            if (string.IsNullOrWhiteSpace(root))
            {
                return;
            }

            long? availableFreeSpace = SafeFileSystem.GetAvailableFreeSpace(destination);
            if (!availableFreeSpace.HasValue)
            {
                return;
            }

            long headroom = Math.Min(512L * 1024 * 1024, requiredBytes / 20);
            if (availableFreeSpace.Value < requiredBytes + headroom)
            {
                throw new SafeArchiveException(
                    $"目標磁碟 {root} 剩餘空間不足：需要約 {UnitFormatter.FormatBytes(requiredBytes)}，實際可用 {UnitFormatter.FormatBytes(availableFreeSpace.Value)}");
            }
        }
        catch (Exception exception) when (exception is (ArgumentException or IOException or UnauthorizedAccessException) and not SafeArchiveException)
        {
            Logger.Warning(exception, "預估解壓縮磁碟剩餘空間失敗，降級由寫入階段處理: {Path}", destination);
        }
    }
}
