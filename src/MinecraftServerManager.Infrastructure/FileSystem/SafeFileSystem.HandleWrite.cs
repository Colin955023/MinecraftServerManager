using System.Buffers;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace MinecraftServerManager.Infrastructure.FileSystem;

public static partial class SafeFileSystem
{
    private const uint GenericRead = 0x80000000;
    private const uint GenericWrite = 0x40000000;
    private const uint FileReadAttributes = 0x00000080;
    private const uint FileShareNone = 0x00000000;
    private const uint FileShareRead = 0x00000001;
    private const uint FileShareWrite = 0x00000002;
    private const uint FileShareDelete = 0x00000004;
    private const uint FileShareReadWriteDelete = FileShareRead | FileShareWrite | FileShareDelete;
    private const uint OpenExisting = 3;
    private const uint OpenAlways = 4;
    private const uint FileAttributeReparsePoint = 0x00000400;
    private const uint FileAttributeDirectory = 0x00000010;
    private const uint FileFlagOpenReparsePoint = 0x00200000;
    private const uint FileFlagBackupSemantics = 0x02000000;
    private const uint FileFlagSequentialScan = 0x08000000;
    private const uint FileFlagRandomAccess = 0x10000000;
    private const uint FileFlagOverlapped = 0x40000000;
    private const uint FileFlagWriteThrough = 0x80000000;
    private const uint VolumeNameDos = 0x0;
    private const int MaxFinalPathRetries = 3;

    [StructLayout(LayoutKind.Sequential)]
    private struct FileTime
    {
        public uint LowDateTime;
        public uint HighDateTime;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ByHandleFileInformation
    {
        public uint FileAttributes;
        public FileTime CreationTime;
        public FileTime LastAccessTime;
        public FileTime LastWriteTime;
        public uint VolumeSerialNumber;
        public uint FileSizeHigh;
        public uint FileSizeLow;
        public uint NumberOfLinks;
        public uint FileIndexHigh;
        public uint FileIndexLow;
    }

    [LibraryImport("kernel32.dll", EntryPoint = "CreateFileW", SetLastError = true, StringMarshalling = StringMarshalling.Utf16)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static partial SafeFileHandle CreateFileW(
        string lpFileName,
        uint dwDesiredAccess,
        uint dwShareMode,
        IntPtr lpSecurityAttributes,
        uint dwCreationDisposition,
        uint dwFlagsAndAttributes,
        IntPtr hTemplateFile);

    [LibraryImport("kernel32.dll", EntryPoint = "GetFinalPathNameByHandleW", SetLastError = true, StringMarshalling = StringMarshalling.Utf16)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static partial uint GetFinalPathNameByHandleW(
        SafeFileHandle hFile,
        [Out] char[] lpszFilePath,
        uint cchFilePath,
        uint dwFlags);

    [LibraryImport("kernel32.dll", EntryPoint = "GetFileInformationByHandle", SetLastError = true)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetFileInformationByHandle(
        SafeFileHandle hFile,
        out ByHandleFileInformation lpFileInformation);

    /// <summary>透過目錄控制代碼取得核心解析後的真實實體根路徑並驗證非 reparse point，供控制代碼讀寫比對邊界</summary>
    internal static string ResolveRealDirectoryPath(string directoryPath)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directoryPath);
        string full = GetFullPath(directoryPath);

        using SafeFileHandle handle = CreateFileW(
            full,
            FileReadAttributes,
            FileShareReadWriteDelete,
            IntPtr.Zero,
            OpenExisting,
            FileFlagBackupSemantics | FileFlagOpenReparsePoint,
            IntPtr.Zero);
        if (handle.IsInvalid)
        {
            ThrowWin32IoException(Marshal.GetLastPInvokeError(), full);
        }

        if (!GetFileInformationByHandle(handle, out ByHandleFileInformation info))
        {
            ThrowWin32IoException(Marshal.GetLastPInvokeError(), full);
        }

        if ((info.FileAttributes & FileAttributeReparsePoint) != 0)
        {
            throw new SafeFileSystemException($"目錄不可為 reparse point： {full}");
        }

        if ((info.FileAttributes & FileAttributeDirectory) == 0)
        {
            throw new SafeFileSystemException($"目標並非目錄： {full}");
        }

        return Path.TrimEndingDirectorySeparator(GetFinalPathName(handle, full));
    }

    /// <summary>
    /// 以控制代碼安全開啟唯讀串流：以 <c>OPEN_EXISTING | FILE_FLAG_OPEN_REPARSE_POINT</c> 開啟而不跟隨符號連結，
    /// 驗證控制代碼非 reparse point／目錄且核心最終路徑嚴格落於 <paramref name="validatedRoot"/> 內，消除讀取路徑 TOCTOU
    /// </summary>
    internal static FileStream OpenReadUnderHandle(
        string validatedRoot,
        string canonicalRoot,
        string relativePath,
        FileShare share,
        FileOptions options,
        int bufferSize)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(validatedRoot);
        ArgumentException.ThrowIfNullOrWhiteSpace(canonicalRoot);
        ArgumentException.ThrowIfNullOrWhiteSpace(relativePath);
        if (Path.IsPathFullyQualified(relativePath))
        {
            throw new SafeFileSystemException($"相對路徑不可為完整路徑： {relativePath}");
        }

        string root = Path.TrimEndingDirectorySeparator(GetFullPath(validatedRoot));
        string candidate = GetFullPath(Path.Combine(root, relativePath));
        if (!IsSameOrDescendant(root, candidate) || string.Equals(root, candidate, StringComparison.OrdinalIgnoreCase))
        {
            throw new SafeFileSystemException($"目標路徑超出已驗證根目錄： {relativePath}");
        }

        uint winShare = MapFileShare(share);
        uint winFlags = MapReadFlags(options);
        bool isAsync = (options & FileOptions.Asynchronous) != 0;

#pragma warning disable CA2000 // 所有權於成功建立 FileStream 後轉移給回傳的串流，其餘例外路徑皆於 catch 中釋放
        SafeFileHandle handle = CreateFileW(
            candidate,
            GenericRead | FileReadAttributes,
            winShare,
            IntPtr.Zero,
            OpenExisting,
            winFlags,
            IntPtr.Zero);
#pragma warning restore CA2000
        try
        {
            if (handle.IsInvalid)
            {
                ThrowWin32IoException(Marshal.GetLastPInvokeError(), candidate);
            }

            ValidateFileHandleWithinRoot(handle, canonicalRoot, candidate, "讀取");
            return new FileStream(handle, FileAccess.Read, bufferSize, isAsync);
        }
        catch (Exception)
        {
            handle.Dispose();
            throw;
        }
    }

    /// <summary>
    /// 以控制代碼安全開啟寫入串流：以 <c>OPEN_ALWAYS | FILE_FLAG_OPEN_REPARSE_POINT</c> 開啟而不跟隨符號連結亦不提前截斷，
    /// 確認控制代碼非 reparse point 且核心最終路徑嚴格位於 <paramref name="canonicalRoot"/> 內後才設定長度（可預先配置）並回傳寫入串流
    /// </summary>
    internal static FileStream OpenWriteUnderHandle(string canonicalRoot, string targetPath, long expectedLength = 0)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(canonicalRoot);
        ArgumentException.ThrowIfNullOrWhiteSpace(targetPath);

        string normalizedRoot = Path.TrimEndingDirectorySeparator(canonicalRoot);
        string fullTarget = GetFullPath(targetPath);

        // 先以目錄控制代碼驗證父目錄（不建立任何檔案），攔截經由 junction 指向外部的情況
        string? parentDir = Path.GetDirectoryName(fullTarget);
        if (string.IsNullOrEmpty(parentDir))
        {
            throw new SafeFileSystemException($"寫入目標缺少有效的父目錄： {fullTarget}");
        }

        EnsureWriteParentWithinRoot(normalizedRoot, parentDir);
        return OpenWriteUnderValidatedParent(normalizedRoot, fullTarget, expectedLength);
    }

    /// <summary>以目錄控制代碼確認父目錄真實路徑位於 <paramref name="canonicalRoot"/> 內；批次寫入可每個目錄只驗證一次</summary>
    internal static void EnsureWriteParentWithinRoot(string canonicalRoot, string parentDir)
    {
        string realParent = ResolveRealDirectoryPath(parentDir);
        if (!IsSameOrDescendant(Path.TrimEndingDirectorySeparator(canonicalRoot), realParent))
        {
            throw new SafeFileSystemException($"寫入目標父目錄超出目標根目錄： {realParent}");
        }
    }

    /// <summary>父目錄已由 <see cref="EnsureWriteParentWithinRoot"/> 驗證時開啟寫入串流；仍以控制代碼最終路徑核對邊界</summary>
    internal static FileStream OpenWriteUnderValidatedParent(string canonicalRoot, string fullTarget, long expectedLength)
    {
        string normalizedRoot = Path.TrimEndingDirectorySeparator(canonicalRoot);
#pragma warning disable CA2000 // 所有權於成功建立 FileStream 後轉移給回傳的串流，其餘例外路徑皆於 catch 中釋放
        SafeFileHandle handle = CreateFileW(
            fullTarget,
            GenericWrite | FileReadAttributes,
            FileShareNone,
            IntPtr.Zero,
            OpenAlways,
            FileFlagOpenReparsePoint | FileFlagSequentialScan,
            IntPtr.Zero);
#pragma warning restore CA2000
        FileStream? stream = null;
        try
        {
            if (handle.IsInvalid)
            {
                ThrowWin32IoException(Marshal.GetLastPInvokeError(), fullTarget);
            }

            ValidateFileHandleWithinRoot(handle, normalizedRoot, fullTarget, "寫入");

            stream = new FileStream(handle, FileAccess.Write, bufferSize: 0);
            // 驗證控制代碼落於根目錄內後才截斷或預先配置空間，避免在競態拒絕前破壞外部檔案
            stream.SetLength(expectedLength > 0 ? expectedLength : 0);
            stream.Position = 0;
            return stream;
        }
        catch (Exception)
        {
            if (stream is not null)
            {
                stream.Dispose();
            }
            else
            {
                handle.Dispose();
            }

            throw;
        }
    }

    private static void ValidateFileHandleWithinRoot(SafeFileHandle handle, string normalizedRoot, string displayPath, string verb)
    {
        if (!GetFileInformationByHandle(handle, out ByHandleFileInformation info))
        {
            ThrowWin32IoException(Marshal.GetLastPInvokeError(), displayPath);
        }

        if ((info.FileAttributes & FileAttributeReparsePoint) != 0)
        {
            throw new SafeFileSystemException($"{verb}目標不可為 reparse point： {displayPath}");
        }

        if ((info.FileAttributes & FileAttributeDirectory) != 0)
        {
            throw new SafeFileSystemException($"{verb}目標不可為目錄： {displayPath}");
        }

        string finalPath = GetFinalPathName(handle, displayPath);
        if (!IsSameOrDescendant(normalizedRoot, finalPath) ||
            string.Equals(normalizedRoot, finalPath, StringComparison.OrdinalIgnoreCase))
        {
            throw new SafeFileSystemException($"{verb}控制代碼實際路徑超出目標根目錄： {finalPath}");
        }
    }

    private static uint MapFileShare(FileShare share)
    {
        uint mask = FileShareNone;
        if ((share & FileShare.Read) != 0)
        {
            mask |= FileShareRead;
        }

        if ((share & FileShare.Write) != 0)
        {
            mask |= FileShareWrite;
        }

        if ((share & FileShare.Delete) != 0)
        {
            mask |= FileShareDelete;
        }

        return mask;
    }

    private static uint MapReadFlags(FileOptions options)
    {
        uint flags = FileFlagOpenReparsePoint;
        if ((options & FileOptions.SequentialScan) != 0)
        {
            flags |= FileFlagSequentialScan;
        }

        if ((options & FileOptions.RandomAccess) != 0)
        {
            flags |= FileFlagRandomAccess;
        }

        if ((options & FileOptions.Asynchronous) != 0)
        {
            flags |= FileFlagOverlapped;
        }

        if ((options & FileOptions.WriteThrough) != 0)
        {
            flags |= FileFlagWriteThrough;
        }

        return flags;
    }

    private static string GetFinalPathName(SafeFileHandle handle, string displayPath)
    {
        int capacity = 260;
        for (int attempt = 0; attempt < MaxFinalPathRetries; attempt++)
        {
            char[] buffer = ArrayPool<char>.Shared.Rent(capacity);
            try
            {
                uint required = GetFinalPathNameByHandleW(handle, buffer, (uint)buffer.Length, VolumeNameDos);
                if (required == 0)
                {
                    ThrowWin32IoException(Marshal.GetLastPInvokeError(), displayPath);
                }

                if (required < buffer.Length)
                {
                    return NormalizeExtendedPath(buffer.AsSpan(0, (int)required));
                }

                capacity = checked((int)required + 1);
            }
            finally
            {
                ArrayPool<char>.Shared.Return(buffer);
            }
        }

        throw new IOException($"無法穩定取得路徑「{displayPath}」的核心最終路徑（路徑長度於重試期間持續變動）");
    }

    private static string NormalizeExtendedPath(ReadOnlySpan<char> path)
    {
        if (path.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase))
        {
            return string.Concat(@"\\", path[8..]);
        }

        if (path.StartsWith(@"\\?\", StringComparison.Ordinal))
        {
            return path[4..].ToString();
        }

        return path.ToString();
    }

    internal static void ThrowWin32IoException(int win32Error, string path)
    {
        var win32 = new Win32Exception(win32Error);
        int hresult = unchecked((int)(0x80070000u | ((uint)win32Error & 0xFFFFu)));
        throw win32Error switch
        {
            2 => new FileNotFoundException($"找不到檔案「{path}」：{win32.Message}", path, win32),
            3 => new DirectoryNotFoundException($"找不到路徑「{path}」：{win32.Message}", win32),
            5 => new UnauthorizedAccessException($"無法存取路徑「{path}」：{win32.Message}", win32),
            _ => new IOException($"無法開啟路徑「{path}」：{win32.Message}", win32) { HResult = hresult },
        };
    }
}
