using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace MinecraftServerManager.Infrastructure.FileSystem;

public static partial class SafeFileSystem
{
    private const uint GenericWrite = 0x40000000;
    private const uint FileReadAttributes = 0x00000080;
    private const uint FileShareNone = 0x00000000;
    private const uint FileShareReadWriteDelete = 0x00000007;
    private const uint OpenExisting = 3;
    private const uint OpenAlways = 4;
    private const uint FileAttributeReparsePoint = 0x00000400;
    private const uint FileAttributeDirectory = 0x00000010;
    private const uint FileFlagOpenReparsePoint = 0x00200000;
    private const uint FileFlagBackupSemantics = 0x02000000;
    private const uint FileFlagSequentialScan = 0x08000000;
    private const uint VolumeNameDos = 0x0;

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

    /// <summary>透過目錄控制代碼取得核心解析後的真實實體根路徑並驗證非 reparse point，供 <see cref="OpenWriteUnderHandle"/> 比對邊界</summary>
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
    /// 以控制代碼安全開啟寫入串流：以 <c>OPEN_ALWAYS | FILE_FLAG_OPEN_REPARSE_POINT</c> 開啟而不跟隨符號連結亦不提前截斷，
    /// 確認控制代碼非 reparse point 且核心最終路徑嚴格位於 <paramref name="canonicalRoot"/> 內後才清空內容並回傳寫入串流
    /// </summary>
    internal static FileStream OpenWriteUnderHandle(string canonicalRoot, string targetPath)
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

        string realParent = ResolveRealDirectoryPath(parentDir);
        if (!IsSameOrDescendant(normalizedRoot, realParent))
        {
            throw new SafeFileSystemException($"寫入目標父目錄超出目標根目錄： {realParent}");
        }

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

            if (!GetFileInformationByHandle(handle, out ByHandleFileInformation info))
            {
                ThrowWin32IoException(Marshal.GetLastPInvokeError(), fullTarget);
            }

            if ((info.FileAttributes & FileAttributeReparsePoint) != 0)
            {
                throw new SafeFileSystemException($"寫入目標不可為 reparse point： {fullTarget}");
            }

            if ((info.FileAttributes & FileAttributeDirectory) != 0)
            {
                throw new SafeFileSystemException($"寫入目標不可為目錄： {fullTarget}");
            }

            string finalPath = GetFinalPathName(handle, fullTarget);
            if (!IsSameOrDescendant(normalizedRoot, finalPath) ||
                string.Equals(normalizedRoot, finalPath, StringComparison.OrdinalIgnoreCase))
            {
                throw new SafeFileSystemException($"寫入控制代碼實際路徑超出目標根目錄： {finalPath}");
            }

            stream = new FileStream(handle, FileAccess.Write, bufferSize: 0);
            // 驗證控制代碼落於根目錄內後才截斷舊內容，避免在競態拒絕前破壞外部檔案
            stream.SetLength(0);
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

    private static string GetFinalPathName(SafeFileHandle handle, string displayPath)
    {
        char[] buffer = new char[260];
        uint required = GetFinalPathNameByHandleW(handle, buffer, (uint)buffer.Length, VolumeNameDos);
        if (required == 0)
        {
            ThrowWin32IoException(Marshal.GetLastPInvokeError(), displayPath);
        }

        if (required >= buffer.Length)
        {
            buffer = new char[required + 1];
            required = GetFinalPathNameByHandleW(handle, buffer, (uint)buffer.Length, VolumeNameDos);
            if (required == 0 || required >= buffer.Length)
            {
                ThrowWin32IoException(Marshal.GetLastPInvokeError(), displayPath);
            }
        }

        return NormalizeExtendedPath(buffer.AsSpan(0, (int)required));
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

    private static void ThrowWin32IoException(int win32Error, string path)
    {
        var win32 = new Win32Exception(win32Error);
        if (win32Error == 5)
        {
            throw new UnauthorizedAccessException($"無法存取路徑「{path}」：{win32.Message}", win32);
        }

        throw new IOException($"無法開啟路徑「{path}」：{win32.Message}", win32);
    }
}
